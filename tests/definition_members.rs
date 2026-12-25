//! Nothing written in a definition is passed over silently, in local (the implementer's request of 25 Dec; tests unreleased,
//! written before the source was compiled).
//! 1. `define --class` and `publish` give the same refusals: a member an inline method does not have is refused, its name in the
//!    text; the right spelling defines, and the five-day class gives 100, 150, 140, 180, 230 (as `class_applies_from.rs`).
//! 2. The MCP tool `define`: an unknown argument ("test") is refused with its name; `tests` or `signature` beside `class` is
//!    refused; the normal calls are as before.

mod common;

use common::*;
use datumesh_core::json::{self, Value};

const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;
const DAY_SIG: &str = r#"{"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false, "view": true}}, "order": ["account", "day"], "returns": {"type": "number", "unit": "1"}}"#;
const BALANCE: &str = "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)";

fn home() -> TempDir {
    let dir = TempDir::new("definition-members");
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

/// A subclass file whose `balance` has these extra members (text of members, with a leading comma, or empty).
fn sub_file(extra: &str) -> String {
    format!(
        r#"{{"keys": {{}}, "methods": {{"balance": {{"formula": {}, "signature": {DAY_SIG}{extra}}}}}, "order": [], "parent": "local/acct", "steward": {STEWARD}}}"#,
        q("super.balance(day) + 10")
    )
}

fn define(dir: &TempDir, name: &str, file: &str) -> (i32, String, String) {
    let path = write(dir, &format!("{}.json", name.replace('/', "_")), file);
    run(dir, &["define", name, "--class", &path])
}

/// The same class as a line of `publish`: `{"class": name, "descriptor": ...}` (the parent by its hash, as publish takes it).
fn publish_line(dir: &TempDir, name: &str, descriptor: &str) -> (i32, String, String) {
    let line = format!(r#"{{"class": "{name}", "descriptor": {descriptor}}}"#);
    let f = write(dir, "line.jsonl", &format!("{line}\n"));
    run(dir, &["publish", &f])
}

fn class_hash(dir: &TempDir, name: &str) -> String {
    let (code, out, err) = run(dir, &["describe", name]);
    assert_eq!(code, 0, "{err}");
    json::parse(out.trim_end().as_bytes()).unwrap().get("class_hash").and_then(Value::as_str).unwrap().to_string()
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

/// A misspelt member of an inline method is refused by `define --class` and by `publish`, the name in the text; the right
/// spelling defines and gives the figures.
#[test]
fn define_and_publish_refuse_the_same_and_the_right_spelling_defines() {
    let dir = home();
    let (code, _, err) = define(&dir, "local/acct", &base_file());
    assert_eq!(code, 0, "{err}");
    publish_moves(&dir);
    let (code, _, err) = define(&dir, "local/sbad", &sub_file(r#", "aplies_from": "2026-01-03""#));
    assert_ne!(code, 0);
    assert!(err.contains("aplies_from"), "define names the member: {err}");
    let ph = class_hash(&dir, "local/acct");
    let desc = format!(
        r#"{{"keys": {{}}, "methods": {{"balance": {{"formula": {}, "signature": {DAY_SIG}, "aplies_from": "2026-01-03"}}}}, "order": [], "parent": "{ph}", "steward": {STEWARD}}}"#,
        q("super.balance(day) + 10")
    );
    let (code, _, err) = publish_line(&dir, "local/sbad2", &desc);
    assert_ne!(code, 0);
    assert!(err.contains("aplies_from"), "publish names it too: {err}");
    // the right spelling
    let (code, _, err) = define(&dir, "local/sacct", &sub_file(r#", "applies_from": "2026-01-03""#));
    assert_eq!(code, 0, "{err}");
    for (d, want) in ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"]
        .iter()
        .zip(["100", "150", "140", "180", "230"])
    {
        assert_eq!(got(&dir, &format!("local.invalid/sacct(a).balance({d})")), want, "{d}");
    }
}

/// The MCP tool `define`: an unknown argument is refused with its name; `tests` or `signature` beside `class` is refused; the
/// normal call is as before.
#[test]
fn the_mcp_define_tool_refuses_what_it_does_not_know() {
    use datumesh_local::mcp::{McpServer, Transport};
    use std::sync::Arc;
    const M: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
    let up = upstream();
    let dir = TempDir::new("definition-members-mcp");
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    let call = |tool: &str, arguments: &str| -> Value {
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{{M},"name":{},"arguments":{arguments}}}}}"#,
            q(tool)
        );
        json::parse(srv.handle(&line, Transport::Stdio).expect("a response").as_bytes()).unwrap()
    };
    let text = |v: &Value| String::from_utf8_lossy(&v.to_jcs()).into_owned();
    let is_error = |v: &Value| {
        v.get("error").is_some() || v.get("result").and_then(|r| r.get("isError")) == Some(&Value::Bool(true))
    };
    // the normal call, as before
    let ok = call("define", &format!(r#"{{"name": "local/acct", "class": {}}}"#, base_file()));
    assert!(!is_error(&ok), "{}", text(&ok));
    // an unknown argument: refused, named
    let bad = call("define", &format!(r#"{{"name": "local/acct2", "class": {}, "test": "x"}}"#, base_file()));
    assert!(is_error(&bad) && text(&bad).contains("test"), "{}", text(&bad));
    // `tests` or `signature` beside `class`
    for extra in [r#""tests": []"#, &format!(r#""signature": {DAY_SIG}"#)] {
        let bad = call("define", &format!(r#"{{"name": "local/acct3", "class": {}, {extra}}}"#, base_file()));
        let key = if extra.starts_with("\"tests") { "tests" } else { "signature" };
        assert!(is_error(&bad) && text(&bad).contains(key), "{key}: {}", text(&bad));
    }
}

// ---- the lines of `publish` (the second request of 25 Dec) ---------------------------------------------------------------------

fn publish_file(dir: &TempDir, lines: &str) -> (i32, String, String) {
    let f = write(dir, "lines.jsonl", lines);
    run(dir, &["publish", &f])
}

const FN_SIG: &str = r#"{"args": {"x": {"type": "string", "valid": false}}, "order": ["x"], "returns": {"type": "number", "unit": "1"}}"#;

/// Refused, nothing written: the bad line is line 4 of a file with a blank line and a formula line before it, and "line 4" is
/// said, with the member and the known ones; for `bonud` "did you mean bound?". Only a slip of a known member (`bonud`,
/// `aplies_from`) is refused (the rule of 25 Dec); `note` and `tests` are warnings, below.
#[test]
fn publish_refuses_an_unknown_member_of_a_line_and_says_line_4() {
    let dir = home();
    let f1 = format!(r#"{{"function": "local/pf", "signature": {FN_SIG}}}"#);
    let formula = format!(r#"{{"formula": "local/pg", "source": "local.invalid/pf(x: x)", "signature": {FN_SIG}}}"#);
    let class = format!(
        r#"{{"class": "local/pc", "descriptor": {{"keys": {{"x": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"m": {{"stored": {FN_SIG}}}}}, "order": ["x"], "steward": {STEWARD}}}, "bonud": "2026-11-15T11:59:59.000000Z"}}"#
    );
    let aplies = format!(
        r#"{{"formula": "local/pj", "source": "local.invalid/pf(x: x)", "signature": {FN_SIG}, "applies_from": "2026-01-03"}}"#
    );
    for (bad, member, guess) in [(class, "bonud", true), (aplies, "applies_from", false)] {
        let dir2 = home();
        let (code, _, err) = publish_file(&dir2, &format!("{f1}\n\n{formula}\n{bad}\n"));
        assert_ne!(code, 0, "{member}");
        assert!(err.contains("line 4") && err.contains(member), "{member}: {err}");
        assert_eq!(err.contains("did you mean bound?"), guess, "{member}: {err}");
        let (code, _, _) = run(&dir2, &["describe", "local/pf"]);
        assert_ne!(code, 0, "nothing of the file is written: {member}");
    }
    let _ = dir;
    // `note` and `tests` are warnings: published, `warning: ` on stderr, exit 0
    let dir3 = home();
    let note = format!(r#"{{"function": "local/ph", "signature": {FN_SIG}, "note": "x"}}"#);
    let tests =
        format!(r#"{{"formula": "local/pi", "source": "local.invalid/ph(x: x)", "signature": {FN_SIG}, "tests": []}}"#);
    let (code, _, err) = publish_file(&dir3, &format!("{note}\n{tests}\n"));
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("warning: 1 function line has the member note, which is not read"), "{err}");
    assert!(err.contains("1 formula line has the member tests"), "{err}");
}

/// `publish --to-folder` the same, with file:line: `bonud` is refused, `note` is a warning (names are full names under the host).
#[test]
fn publish_to_folder_refuses_a_slip_with_file_and_line_and_warns_of_a_note() {
    let dir = home();
    let f1 = format!(r#"{{"function": "local.invalid/pf", "signature": {FN_SIG}}}"#);
    let bad =
        format!(r#"{{"function": "local.invalid/ph", "signature": {FN_SIG}, "bonud": "2026-11-15T11:59:59.000000Z"}}"#);
    let path = write(&dir, "lines.jsonl", &format!("{f1}\n\n{bad}\n"));
    let out = dir.path().join("folder");
    let (code, _, err) =
        run(&dir, &["publish", "--to-folder", &out.to_string_lossy(), "--host", "local.invalid", "--own", &path]);
    assert_ne!(code, 0);
    assert!(err.contains("lines.jsonl:3") && err.contains("bonud"), "file:line: {err}");
    // `note` is a warning
    let note = format!(r#"{{"function": "local.invalid/pk", "signature": {FN_SIG}, "note": "x"}}"#);
    let path = write(&dir, "note.jsonl", &format!("{note}\n"));
    let out2 = dir.path().join("folder2");
    let (code, _, err) =
        run(&dir, &["publish", "--to-folder", &out2.to_string_lossy(), "--host", "local.invalid", "--own", &path]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("warning: ") && err.contains("note.jsonl:1"), "{err}");
}

/// `define --class` with `note` in a method: defined, the warning on stderr.
#[test]
fn define_class_with_a_note_in_a_method_defines_and_warns() {
    let dir = home();
    let file = format!(
        r#"{{"keys": {{"account": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"moves": {{"stored": {DAY_SIG}, "note": "x"}}}}, "order": ["account"], "steward": {STEWARD}}}"#
    );
    let (code, _, err) = define(&dir, "local/acn", &file);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("warning: ") && err.contains("note"), "{err}");
}

/// Never refused, but told: cell lines with `recorded_on` and `valid` publish, exit 0, with `warning: ` lines on standard error;
/// the MCP publish answer has `warnings`, absent when there is none. A line with both `function` and `formula` stays a formula
/// line, accepted as released.
#[test]
fn unread_cell_members_warn_on_stderr_and_in_the_mcp_answer() {
    let dir = home();
    let mut lines = vec![format!(r#"{{"function": "local/pf", "signature": {FN_SIG}}}"#)];
    let cell = |x: &str, extra: &str| {
        format!(
            r#"{{"cell": {{"fn": "local/pf", "args": {{"x": {{"type": "string", "value": "{x}"}}}}}}, "value": {{"type": "number", "value": "1"}}, "licence": "CC0-1.0", "summary": "A figure."{extra}}}"#
        )
    };
    lines.push(cell("a", ""));
    lines.push(cell("b", r#", "recorded_on": "2026-01-01""#));
    lines.push(cell("c", r#", "valid": {}"#));
    let (code, _, err) = publish_file(&dir, &(lines.join("\n") + "\n"));
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("warning: ") && err.contains("recorded_on") && err.contains("valid"), "{err}");
    // a line with both `function` and `formula` is a formula line, as released
    let both = format!(
        r#"{{"function": "local/pk", "formula": "local/pk", "source": "local.invalid/pf(x: x)", "signature": {FN_SIG}}}"#
    );
    let (code, _, err) = publish_file(&dir, &format!("{both}\n"));
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("warning: "), "{err}");
    // the MCP answer: `warnings` only when there is one
    use datumesh_local::mcp::{McpServer, Transport};
    use std::sync::Arc;
    const M: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
    let up = upstream();
    let dir2 = TempDir::new("definition-members-mcp-pub");
    let srv = McpServer::new(Arc::new(resolver(&dir2, &up)));
    let call = |tool: &str, arguments: &str| -> Value {
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{{M},"name":{},"arguments":{arguments}}}}}"#,
            q(tool)
        );
        json::parse(srv.handle(&line, Transport::Stdio).expect("a response").as_bytes()).unwrap()
    };
    let structured =
        |v: &Value| v.get("result").and_then(|r| r.get("structuredContent")).cloned().unwrap_or(Value::Null);
    let as_array = |ls: &[String]| format!("[{}]", ls.join(", "));
    let with = call("publish", &format!(r#"{{"lines": {}}}"#, as_array(&lines)));
    assert!(structured(&with).get("warnings").is_some(), "{}", String::from_utf8_lossy(&with.to_jcs()));
    let clean = vec![lines[0].clone(), cell("z", "")];
    let without = call("publish", &format!(r#"{{"lines": {}}}"#, as_array(&clean)));
    assert!(structured(&without).get("warnings").is_none(), "{}", String::from_utf8_lossy(&without.to_jcs()));
}

/// `publish --to-folder <dir> --host <domain> --own <file.jsonl>`: names are full names under the domain; unread cell members
/// warn on standard error, `warning: 3 cell lines have the member recorded_on, ... (the first: <file>:<line>)`, exit 0.
#[test]
fn publish_to_folder_warns_of_unread_cell_members_with_file_and_line() {
    let dir = home();
    let mut lines = vec![format!(r#"{{"function": "local.invalid/pf", "signature": {FN_SIG}}}"#)];
    let cell = |x: &str, extra: &str| {
        format!(
            r#"{{"cell": {{"fn": "local.invalid/pf", "args": {{"x": {{"type": "string", "value": "{x}"}}}}}}, "value": {{"type": "number", "value": "1"}}, "licence": "CC0-1.0", "summary": "A figure."{extra}}}"#
        )
    };
    lines.push(cell("a", ""));
    for x in ["b", "c", "d"] {
        lines.push(cell(x, r#", "recorded_on": "2026-01-01""#));
    }
    let path = write(&dir, "lines.jsonl", &(lines.join("\n") + "\n"));
    let out = dir.path().join("folder");
    let (code, _, err) =
        run(&dir, &["publish", "--to-folder", &out.to_string_lossy(), "--host", "local.invalid", "--own", &path]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("warning: 3 cell lines have the member recorded_on"), "{err}");
    assert!(err.contains("lines.jsonl:3"), "(the first: file:line) is line 3: {err}");
}

/// Known members of a `publish` file in local, no warning: a cell with a `source`, a withdrawal, and a `close` line.
#[test]
fn a_source_a_withdrawal_and_a_close_are_known_in_local_too() {
    let dir = home();
    let cell = r#"{"cell": {"fn": "local/pf", "args": {"x": {"type": "string", "value": "a"}}}, "value": {"type": "number", "value": "1"}, "licence": "CC0-1.0", "summary": "A figure.", "source": {"name": "example.org", "url": "https://example.org/data", "retrieved": "2026-01-01T00:00:00.000000Z"}}"#;
    let first = format!(r#"{{"function": "local/pf", "signature": {FN_SIG}}}"#) + "\n";
    let (code, _, err) = publish_file(&dir, &format!("{first}{cell}\n"));
    assert_eq!(code, 0, "a cell with a source: {err}");
    assert!(!err.contains("warning: "), "{err}");
    let withdrawal = r#"{"cell": {"fn": "local/pf", "args": {"x": {"type": "string", "value": "a"}}}, "withdrawn": "gone", "licence": "CC0-1.0", "summary": "A figure."}"#;
    let (code, _, err) = publish_file(&dir, &format!("{withdrawal}\n"));
    assert_eq!(code, 0, "a withdrawal: {err}");
    assert!(!err.contains("warning: "), "{err}");
    let (code, _, err) = publish_file(&dir, "{\"close\": \"local.invalid/pf\"}\n");
    assert_eq!(code, 0, "a close line: {err}");
    assert!(!err.contains("warning: "), "{err}");
}
