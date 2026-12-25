//! datumesh-local, a what-if says which lists it does not reach (tests first; track 1, 25 Dec; test writer's; provisional; not compiled or run).
//! The engine's rule is in datumesh-engine tests/whatif_not_reached.rs. Here: `takings(day, id)` recorded, one cell of 100 on 11 January (r1);
//! `local/all()` is the sum of `takings(day: *, id: *)` and `local/between(from, to)` of `takings(day: [from .. to], id: *)`; a what-if gives
//! r2 (15 February, 40) a value that no list has recorded.
//!
//! The JSON of a scenario (the MCP `whatif`, one request and a list of requests) has a member `not_reached` ONLY when there is something to say:
//! `[{"list": "<call form, ranges as [lo..hi]>", "not_added": ["<call>", ...], "not_removed": [...]}]`; the text has, for each, a line that
//! contains "does not change", the list's call and the cells' calls. The plain text of the command line says it too. The value is what it was.
//!
//! Left out, said plainly: a computed slice's scenario (a request that is itself a slice of computed figures), which needs a world this file
//! does not make; `serve` (the other writer's, with http).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::path::PathBuf;
use std::sync::Arc;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};
use tools::{everything, is_error, jcs, q, structured, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const TAKINGS_SIG: &str = r#"{"args": {"day": {"type": "date", "valid": false}, "id": {"type": "string", "valid": false}}, "order": ["day", "id"], "returns": {"type": "number", "unit": "1"}}"#;
const NONE_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
const RANGE_SIG: &str = r#"{"args": {"from": {"type": "date", "valid": false}, "to": {"type": "date", "valid": false}}, "order": ["from", "to"], "returns": {"type": "number", "unit": "1"}}"#;

const ALL: &str = "local/all()";
const YEAR: &str = "local/between(from: 2026-01-01, to: 2026-12-31)";
const LATE: &str = "local/between(from: 2026-03-01, to: 2026-12-31)";
/// What a scenario writes: this machine's functions as `local.invalid/...`.
const LIST_FULL: &str = "local.invalid/takings(day: [2026-01-01..2026-12-31], id: *)";
const R2_FULL: &str = r#"local.invalid/takings(day: 2026-02-15, id: "r2")"#;
const R2: &str = r#"local/takings(day: 2026-02-15, id: "r2")"#;

fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new("whatif-not-reached");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    let sig = |t: &str| json::parse(t.as_bytes()).unwrap();
    r.define_stored("local/takings", &sig(TAKINGS_SIG)).unwrap();
    r.define_formula("local/all", "sum(local.invalid/takings(day: *, id: *))", &sig(NONE_SIG)).unwrap();
    r.define_formula("local/between", "sum(local.invalid/takings(day: [from .. to], id: *))", &sig(RANGE_SIG)).unwrap();
    clock.set(T_PUB);
    let tmp = TempDir::new("whatif-not-reached-rows");
    let line = format!(
        r#"{{"cell": {{"fn": "local/takings", "args": {{"day": {{"type": "date", "value": "2026-01-11"}}, "id": {{"type": "string", "value": "r1"}}}}}}, "value": {{"type": "number", "value": "100"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    );
    r.publish(&jsonl(&tmp, "rows.jsonl", &[&line])).unwrap();
    drop(r);
    (dir, home)
}

fn resolver(home: &std::path::Path) -> Arc<Resolver> {
    Arc::new(Resolver::open(Config::in_dir(home).unwrap()).unwrap())
}

fn whatif(srv: &McpServer, request: &str) -> Value {
    tool(
        srv,
        "whatif",
        &format!(r#"{{"request":{},"overrides":[{{"cell":{},"value":"40"}}]}}"#, request_json(request), q(R2)),
    )
}

fn request_json(r: &str) -> String {
    if r.starts_with('[') {
        r.to_string()
    } else {
        q(r)
    }
}

fn not_reached(v: &Value) -> Option<&Value> {
    structured(v).get("not_reached")
}

fn names(list: &Value, member: &str) -> Vec<String> {
    match list.get(member) {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        other => panic!("no {member}: {other:?}"),
    }
}

/// The single MCP `whatif`: the range list is named with the cell it does not reach; the value is as it was.
#[test]
fn w1_the_mcp_whatif_names_the_list_and_the_cell() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    let v = whatif(&srv, YEAR);
    assert!(!is_error(&v), "{}", jcs(&v));
    let nr = match not_reached(&v) {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("a `not_reached` member: {other:?}: {}", jcs(&v)),
    };
    assert_eq!(nr.len(), 1, "{}", jcs(&v));
    let list = nr[0].get("list").and_then(Value::as_str).unwrap_or_else(|| panic!("a list: {}", jcs(&v)));
    assert_eq!(list, LIST_FULL, "the list's call in full, ranges as [lo..hi]");
    assert_eq!(names(&nr[0], "not_added").len(), 1, "{}", jcs(&v));
    assert_eq!(names(&nr[0], "not_added")[0], R2_FULL, "{}", jcs(&v));
    assert!(names(&nr[0], "not_removed").is_empty());
    let text = everything(&v);
    let line = text
        .lines()
        .find(|l| l.contains("does not change"))
        .unwrap_or_else(|| panic!("a line with \"does not change\": {text}"));
    assert!(line.contains(LIST_FULL) && line.contains(R2_FULL), "{line}");
    assert!(text.contains("100"), "the value stays as it was: {text}");
}

/// Nothing to say: no `not_reached` member and no such line (a range that does not reach the cell).
#[test]
fn w2_nothing_to_say_has_no_member_and_no_line() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    let v = whatif(&srv, LATE);
    assert!(not_reached(&v).is_none(), "no member when there is nothing: {}", jcs(&v));
    assert!(!everything(&v).contains("does not change"), "{}", everything(&v));
}

/// A list of requests: each item has its own; the one that reads no list reached has none.
#[test]
fn w3_a_list_of_requests_gives_each_its_own() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    let v = whatif(&srv, &format!("[{},{},{}]", q(YEAR), q(LATE), q(ALL)));
    assert!(!is_error(&v), "{}", jcs(&v));
    let text = everything(&v);
    let lines = text.lines().filter(|l| l.contains("does not change")).count();
    assert_eq!(
        lines, 2,
        "the year range and `all` are told (a value override alone reaches neither), the late range is not: {text}"
    );
}

/// The command line: the plain text says it too.
#[test]
fn w4_the_command_line_says_it_in_plain_text() {
    let (_d, home) = home();
    let set = format!("{R2}=40");
    let (code, out, err) = dm(&home, &["--offline", "whatif", YEAR, "--set", &set]);
    assert_eq!(code, 0, "{out}\n{err}");
    let all = format!("{out}\n{err}");
    let line = all
        .lines()
        .find(|l| l.contains("does not change"))
        .unwrap_or_else(|| panic!("a line with \"does not change\": {all}"));
    assert!(line.contains(LIST_FULL) && line.contains(R2_FULL), "{line}");
    let (code, out, _) = dm(&home, &["--offline", "whatif", LATE, "--set", &set]);
    assert_eq!(code, 0);
    assert!(!out.contains("does not change"), "nothing to say: {out}");
}

/// The scenario of a computed SLICE (`local.invalid/part(k: [1..3])`, each member the sum of a ranged list): one `not_reached` for the whole
/// answer, each list once, each cell once.
#[test]
fn w5_the_scenario_of_a_computed_slice_is_told_once() {
    let (_d, home) = home();
    {
        let mut c = Config::in_dir(&home).unwrap();
        c.offline = true;
        let r = Resolver::open(c).unwrap();
        let k_sig = r#"{"args": {"k": {"type": "number", "unit": "1", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;
        r.define_formula(
            "local/part",
            "sum(local.invalid/takings(day: [2026-01-01 .. 2026-12-31], id: *)) + k",
            &json::parse(k_sig.as_bytes()).unwrap(),
        )
        .unwrap();
    }
    let srv = McpServer::new(resolver(&home));
    let v = whatif(&srv, "local.invalid/part(k: [1..3])");
    assert!(!is_error(&v), "{}", jcs(&v));
    let nr = match not_reached(&v) {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("one `not_reached` for the whole answer: {other:?}: {}", jcs(&v)),
    };
    assert_eq!(nr.len(), 1, "each list once: {}", jcs(&v));
    assert_eq!(names(&nr[0], "not_added"), vec![R2_FULL.to_string()], "each cell once: {}", jcs(&v));
    assert_eq!(everything(&v).lines().filter(|l| l.contains("does not change")).count(), 1, "{}", everything(&v));
}
