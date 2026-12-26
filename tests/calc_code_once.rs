// Not compiled when written.
//
//! An error's text says its code once, at its start, and the rest of the text is unchanged. `datumesh calc '* + 1'`
//! printed "E_FORMULA_PLACEMENT: E_FORMULA_PLACEMENT: * is an argument of a read only", and `calc '1 / 0'`
//! "E_FORMULA_DIV_ZERO: E_FORMULA_DIV_ZERO". The MCP answer keeps its `error` (or `fault`) member with the code, and
//! its detail and text say the code once too.
//!
//! Through the command line (in process), through the MCP `calc` tool, and on `datumesh_local::Error::Client` itself.
//! Nothing reaches the network.

#![cfg(unix)]

mod common;

use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::{McpServer, Transport};
use datumesh_local::Error;

const M: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;

/// The formulas, with the whole text each fails with: the code once, then the rest when there is one.
const CASES: [(&str, &str); 6] = [
    ("* + 1", "E_FORMULA_PLACEMENT: * is an argument of a read only"),
    ("1 +", "E_FORMULA_SYNTAX: expected an expression, found the end at 3"),
    ("1 / 0", "E_FORMULA_DIV_ZERO"),
    ("sqrt(-1)", "E_FORMULA_DOMAIN"),
    (r#""a" + 1"#, "E_FORMULA_TYPE: string + number"),
    (
        "foo(1)",
        "E_FORMULA_UNKNOWN_FUNCTION: foo is not a built-in; a function of this machine is written local.invalid/foo, \
         a function of another host by its full name",
    ),
];

fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

fn jcs(v: &Value) -> String {
    String::from_utf8(v.to_jcs()).unwrap()
}

/// The code at the start of a text: `E_` and then capitals, digits and underscores.
fn leading_code(text: &str) -> &str {
    let end = text.find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')).unwrap_or(text.len());
    &text[..end]
}

/// The code of an expected text, and that text says it once (`exact`: the text is the expected one; else it starts
/// with it, a note may follow).
fn assert_code_once(what: &str, text: &str, want: &str, exact: bool) -> String {
    let code = leading_code(want).to_string();
    if exact {
        assert_eq!(text, want, "{what}");
    } else {
        assert!(text.starts_with(want), "{what}: {text:?} starts with {want:?}");
    }
    assert_eq!(text.matches(code.as_str()).count(), 1, "{what}: the code once: {text:?}");
    code
}

fn home(up: &Upstream) -> TempDir {
    let dir = TempDir::new("calc-code-once");
    common::in_dir_050(dir.path()).unwrap();
    let path = dir.path().join("config.json");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"peers\": {}", &format!("\"peers\": {{\"{HOST}\": \"{}\"}}", up.origin)))
        .unwrap();
    dir
}

fn run(dir: &TempDir, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), dir.path().to_string_lossy().into_owned()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn tool(srv: &McpServer, name: &str, args: &str) -> Value {
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{{M},"name":{},"arguments":{args}}}}}"#,
        q(name)
    );
    json::parse(srv.handle(&line, Transport::Stdio).expect("a response").as_bytes()).unwrap()
}

fn result(v: &Value) -> &Value {
    v.get("result").unwrap_or_else(|| panic!("a result in {}", jcs(v)))
}

fn structured(v: &Value) -> &Value {
    result(v).get("structuredContent").expect("structuredContent")
}

fn texts(v: &Value) -> Vec<String> {
    match result(v).get("content") {
        Some(Value::Array(a)) => {
            a.iter().map(|i| i.get("text").and_then(Value::as_str).expect("a text").to_string()).collect()
        }
        other => panic!("no content: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// The command line: the error line is `datumesh: <code>: <text>`.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_command_line_says_the_code_once() {
    let up = upstream();
    let dir = home(&up);
    for (formula, want) in CASES {
        let (code, out, err) = run(&dir, &["calc", formula]);
        assert_ne!(code, 0, "{formula}: an error exits non-zero: {out}");
        assert!(out.is_empty(), "{formula}: nothing on stdout: {out}");
        let lines: Vec<&str> = err.lines().filter_map(|l| l.strip_prefix("datumesh: ")).collect();
        assert_eq!(lines.len(), 1, "{formula}: one error line: {err:?}");
        let text = lines[0];
        assert_code_once(&format!("cli {formula}"), text, want, true);
    }
}

// ---------------------------------------------------------------------------------------------
// The MCP tool: the text, the `error` (or `fault`) member and the detail.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_mcp_answer_keeps_its_code_member_and_says_it_once() {
    let up = upstream();
    let dir = TempDir::new("calc-code-once-mcp");
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    for (formula, want) in CASES {
        let v = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, q(formula)));
        assert_eq!(result(&v).get("isError"), Some(&Value::Bool(true)), "{formula}: {}", jcs(&v));
        let sc = structured(&v);
        let member = match (sc.get("fault"), sc.get("error")) {
            (Some(Value::String(f)), _) => f.clone(),
            (_, Some(Value::String(e))) => e.clone(),
            _ => panic!("{formula}: an error or fault member: {}", jcs(sc)),
        };
        let all = texts(&v);
        assert_eq!(all.len(), 1, "{formula}: {all:?}");
        let code = assert_code_once(&format!("mcp text {formula}"), &all[0], want, false);
        assert_eq!(member, code, "{formula}: the member is the code of the text: {}", jcs(sc));
        let detail =
            sc.get("detail").and_then(Value::as_str).unwrap_or_else(|| panic!("{formula}: a detail: {}", jcs(sc)));
        assert_code_once(&format!("mcp detail {formula}"), detail, want, false);
    }
}

// ---------------------------------------------------------------------------------------------
// `Error::Client` itself.
// ---------------------------------------------------------------------------------------------

fn client(code: &str, detail: &str) -> String {
    Error::Client { code: code.to_string(), detail: detail.to_string() }.to_string()
}

#[test]
fn a_detail_that_begins_with_the_code_is_not_prefixed_again() {
    assert_eq!(
        client("E_FORMULA_DIV_ZERO", "E_FORMULA_DIV_ZERO: division by zero"),
        "E_FORMULA_DIV_ZERO: division by zero"
    );
}

#[test]
fn a_detail_equal_to_the_code_is_the_code() {
    assert_eq!(client("E_FORMULA_DIV_ZERO", "E_FORMULA_DIV_ZERO"), "E_FORMULA_DIV_ZERO");
}

#[test]
fn a_detail_that_begins_with_a_longer_code_keeps_both() {
    assert_eq!(
        client("E_FORMULA_DISPATCH", "E_FORMULA_DISPATCH_KEY: x"),
        "E_FORMULA_DISPATCH: E_FORMULA_DISPATCH_KEY: x"
    );
}

#[test]
fn an_ordinary_detail_is_unchanged() {
    assert_eq!(client("E_FORMULA_SYNTAX", "unexpected end of formula"), "E_FORMULA_SYNTAX: unexpected end of formula");
    assert_eq!(client("E_FORMULA_SYNTAX", ""), "E_FORMULA_SYNTAX: ");
}

#[test]
fn a_detail_with_another_code_is_unchanged() {
    assert_eq!(
        client("E_INPUT_UNAVAILABLE", "E_FORMULA_DIV_ZERO: division by zero"),
        "E_INPUT_UNAVAILABLE: E_FORMULA_DIV_ZERO: division by zero"
    );
}
