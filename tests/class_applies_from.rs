//! An override that applies from a day, through local's `define` (the owner's second ruling, 25 Dec; SPEC 16.3): the class file
//! with `"applies_from": "2026-01-03"` beside the formula and signature of an inline method, by the command line
//! (`define <name> --class <file>`) and by the MCP `define` tool. The answer has `applies_from` ({"balance": "2026-01-03"}) only
//! when there is one; `get` gives the figures of the five-day class: S/balance 100, 150, 140, 180, 230 (day marked `view`).
//! The figures are the reference tool's; if the code disagrees the test is not to be bent.

mod common;

use common::*;
use datumesh_core::json::{self, Value};

const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;
const DAY_SIG: &str = r#"{"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false, "view": true}}, "order": ["account", "day"], "returns": {"type": "number", "unit": "1"}}"#;
const BALANCE: &str = "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)";

fn home() -> TempDir {
    let dir = TempDir::new("class-applies-from");
    common::in_dir_050(dir.path()).unwrap();
    dir
}

fn run(dir: &TempDir, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), dir.path().to_string_lossy().into_owned(), "--offline".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn write(dir: &TempDir, name: &str, text: &str) -> String {
    let p = dir.path().join(name);
    std::fs::write(&p, text).unwrap();
    p.to_string_lossy().into_owned()
}

fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

fn base_file() -> String {
    format!(
        r#"{{"keys": {{"account": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"moves": {{"stored": {DAY_SIG}}}, "balance": {{"formula": {}, "signature": {DAY_SIG}}}}}, "order": ["account"], "steward": {STEWARD}}}"#,
        q(BALANCE)
    )
}

fn sub_file(applies_from: Option<&str>) -> String {
    let af = applies_from.map(|d| format!(r#", "applies_from": "{d}""#)).unwrap_or_default();
    format!(
        r#"{{"keys": {{}}, "methods": {{"balance": {{"formula": {}, "signature": {DAY_SIG}{af}}}}}, "order": [], "parent": "local/acct", "steward": {STEWARD}}}"#,
        q("super.balance(day) + 10")
    )
}

fn define(dir: &TempDir, name: &str, file: &str) -> Value {
    let path = write(dir, &format!("{}.json", name.replace('/', "_")), file);
    let (code, out, err) = run(dir, &["define", name, "--class", &path]);
    assert_eq!(code, 0, "define {name}: {err}");
    json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("{out}: {e:?}"))
}

fn publish_moves(dir: &TempDir) {
    let mut lines = Vec::new();
    for (d, v) in ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"]
        .iter()
        .zip(["100", "50", "-20", "30", "40"])
    {
        lines.push(format!(
            r#"{{"cell": {{"fn": "local/acct/moves", "args": {{"account": {{"type": "string", "value": "a"}}, "day": {{"type": "date", "value": "{d}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "licence": "CC0-1.0", "summary": "A figure."}}"#
        ));
    }
    let f = write(dir, "moves.jsonl", &(lines.join("\n") + "\n"));
    let (code, _, err) = run(dir, &["publish", &f]);
    assert_eq!(code, 0, "{err}");
}

fn got(dir: &TempDir, request: &str) -> String {
    let (code, out, err) = run(dir, &["get", request]);
    assert_eq!(code, 0, "get {request}: {err}{out}");
    let env = json::parse(out.trim_end().as_bytes()).unwrap();
    env.get("receipt")
        .and_then(|r| r.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{out}"))
        .to_string()
}

/// The command line: the answer of `define` has `applies_from` only when there is one, and `get` gives the figures.
#[test]
fn the_cli_defines_the_class_and_get_gives_the_figures() {
    let dir = home();
    let p = define(&dir, "local/acct", &base_file());
    assert!(p.get("applies_from").is_none(), "no day, no member: {}", jcs(&p));
    publish_moves(&dir);
    let s = define(&dir, "local/sacct", &sub_file(Some("2026-01-03")));
    let af = s.get("applies_from").unwrap_or_else(|| panic!("applies_from in {}", jcs(&s)));
    assert_eq!(af.get("balance").and_then(Value::as_str), Some("2026-01-03"), "{}", jcs(&s));
    for (d, want) in ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"]
        .iter()
        .zip(["100", "150", "140", "180", "230"])
    {
        assert_eq!(got(&dir, &format!("local.invalid/sacct(a).balance({d})")), want, "{d}");
    }
    // a subclass without a day: no member
    let t = define(&dir, "local/tacct", &sub_file(None).replace("local/acct", "local/acct"));
    assert!(t.get("applies_from").is_none(), "{}", jcs(&t));
}

fn jcs(v: &Value) -> String {
    String::from_utf8_lossy(&v.to_jcs()).into_owned()
}

/// A day that is not one of the argument's type is refused with a clear error and nothing is bound.
#[test]
fn a_bad_day_is_refused_and_binds_nothing() {
    let dir = home();
    define(&dir, "local/acct", &base_file());
    let path = write(&dir, "bad.json", &sub_file(Some("2026-01")));
    let (code, _, err) = run(&dir, &["define", "local/sbad", "--class", &path]);
    assert_ne!(code, 0);
    assert!(err.contains("E_CLASS_METHOD"), "{err}");
    let (code, _, _) = run(&dir, &["describe", "local/sbad"]);
    assert_ne!(code, 0, "nothing is bound");
}

/// The MCP `define` tool: the same member, only when there is one.
#[test]
fn the_mcp_define_tool_says_applies_from_only_when_there_is_one() {
    use datumesh_local::mcp::{McpServer, Transport};
    use std::sync::Arc;
    const M: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
    let up = upstream();
    let dir = TempDir::new("class-applies-from-mcp");
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    let call = |tool: &str, arguments: &str| -> Value {
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{{M},"name":{},"arguments":{arguments}}}}}"#,
            q(tool)
        );
        json::parse(srv.handle(&line, Transport::Stdio).expect("a response").as_bytes()).unwrap()
    };
    let structured = |v: &Value| {
        v.get("result").and_then(|r| r.get("structuredContent")).cloned().unwrap_or_else(|| panic!("{}", jcs(v)))
    };
    let base = call("define", &format!(r#"{{"name": "local/acct", "class": {}}}"#, base_file()));
    assert!(structured(&base).get("applies_from").is_none(), "{}", jcs(&base));
    let with = call("define", &format!(r#"{{"name": "local/sacct", "class": {}}}"#, sub_file(Some("2026-01-03"))));
    let sc = structured(&with);
    assert_eq!(
        sc.get("applies_from").and_then(|a| a.get("balance")).and_then(Value::as_str),
        Some("2026-01-03"),
        "{}",
        jcs(&with)
    );
    let without = call("define", &format!(r#"{{"name": "local/tacct", "class": {}}}"#, sub_file(None)));
    assert!(structured(&without).get("applies_from").is_none(), "{}", jcs(&without));
}
