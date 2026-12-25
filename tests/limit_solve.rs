//! SPEC 5.9: a `whatif` with `solve` that finds nothing within its bounds or its fuel is `not_covered` with the fault
//! `E_WHATIF_NO_SOLUTION` (that stays). New: when the fuel is what ended the search, the text says so, so that a reader does
//! not take it for "there is no solution" (provisional file name; written before the code).
//!
//! The world of `limit_named.rs`: 100 rows of value 1, and a recorded number to vary inside the daily formula, so that every
//! trial works the days out again:
//!   `local/shift(id)` recorded, id "s", value 0;
//!   `local/day_shift(as_at) = sum(map(local/row(id: *), v -> v ^ 1024)) + local/shift(id: "s")` (about 103,000 steps a day);
//!   `local/low_shift(from, to) = min(local/day_shift(as_at: [from .. to]))`.
//! 60 days cost about 6.2 million steps: one trial fits in the 10,000,000, the second does not. The solution of
//! `low_shift = 105` is `shift = 5` (each day is 100 + shift).
//!
//! Only the parts named are asserted, not the sentence: the structured content's `error` (`not_covered`) and `fault`; in the
//! text `10,000,000` and `limit` when the fuel ended the search, neither when the bounds did.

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
use files_host::publisher_home;
use tools::{everything, is_error, jcs, q, structured, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const ROW_SIG: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;
const DAY_SIG: &str = r#"{"args": {"as_at": {"type": "date", "valid": true}}, "order": ["as_at"], "returns": {"type": "number", "unit": "1"}}"#;
const RANGE_SIG: &str = r#"{"args": {"from": {"type": "date", "valid": true}, "to": {"type": "date", "valid": true}}, "order": ["from", "to"], "returns": {"type": "number", "unit": "1"}}"#;

const D60: &str = "local/low_shift(from: 2026-01-01, to: 2026-03-01)";
const D2: &str = "local/low_shift(from: 2026-01-01, to: 2026-01-02)";
const D120: &str = "local/low_shift(from: 2026-01-01, to: 2026-04-30)";
const SHIFT: &str = r#"local/shift(id: "s")"#;

fn line(f: &str, id: &str, value: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "{f}", "args": {{"id": {{"type": "string", "value": "{id}"}}}}}}, "value": {{"type": "number", "value": "{value}"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new("limit-solve");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    let sig = |t: &str| json::parse(t.as_bytes()).unwrap();
    r.define_stored("local/row", &sig(ROW_SIG)).unwrap();
    r.define_stored("local/shift", &sig(ROW_SIG)).unwrap();
    r.define_formula(
        "local/day_shift",
        r#"sum(map(local/row(id: *), v -> v ^ 1024)) + local/shift(id: "s")"#,
        &sig(DAY_SIG),
    )
    .unwrap();
    r.define_formula("local/low_shift", "min(local/day_shift(as_at: [from .. to]))", &sig(RANGE_SIG)).unwrap();
    clock.set(T_PUB);
    let tmp = TempDir::new("limit-solve-rows");
    let mut lines: Vec<String> = (1..=100).map(|i| line("local/row", &format!("r{i:03}"), "1")).collect();
    lines.push(line("local/shift", "s", "0"));
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    drop(r);
    (dir, home)
}

fn server(home: &std::path::Path) -> McpServer {
    McpServer::new(Arc::new(Resolver::open(Config::in_dir(home).unwrap()).unwrap()))
}

fn solve(srv: &McpServer, call: &str, equals: &str) -> Value {
    tool(
        srv,
        "whatif",
        &format!(
            r#"{{"request":{c},"solve":{{"vary":{v},"target":{c},"equals":{e},"lo":0,"hi":10}}}}"#,
            c = q(call),
            v = q(SHIFT),
            e = q(equals)
        ),
    )
}

/// A top-level member of the structured content, as text.
fn member(v: &Value, k: &str) -> String {
    structured(v).get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn no_solution(v: &Value) {
    assert!(is_error(v), "{}", jcs(v));
    assert_eq!(member(v, "error"), "not_covered", "{}", jcs(v));
    assert_eq!(member(v, "fault"), "E_WHATIF_NO_SOLUTION", "{}", jcs(v));
}

/// 1. The fuel ended the search: the fault stays, and the text says the search stopped at the limit.
#[test]
fn a_search_ended_by_the_fuel_says_so() {
    let (_d, home) = home();
    let srv = server(&home);
    let v = solve(&srv, D60, "105");
    no_solution(&v);
    let text = everything(&v);
    assert!(text.contains("10,000,000"), "names the limit: {text}");
    assert!(text.to_ascii_lowercase().contains("limit"), "says the search stopped at the limit: {text}");
}

/// 2. Inside the fuel the same solve works: a scenario, solved with 5.
#[test]
fn inside_the_fuel_the_solve_finds_five() {
    let (_d, home) = home();
    let srv = server(&home);
    let v = solve(&srv, D2, "105");
    assert!(!is_error(&v), "{}", jcs(&v));
    let s = structured(&v);
    assert_eq!(member(&v, "outcome"), "scenario", "{}", jcs(s));
    assert_eq!(member(&v, "value"), "105", "{}", jcs(s));
    let solved = s.get("solved").unwrap_or_else(|| panic!("a solved member: {}", jcs(s)));
    assert_eq!(solved.get("value").and_then(Value::as_str), Some("5"), "{}", jcs(s));
}

/// 3. A target outside the bounds: the same fault, and the text does not blame the limit.
#[test]
fn a_target_outside_the_bounds_is_no_solution_and_does_not_blame_the_limit() {
    let (_d, home) = home();
    let srv = server(&home);
    let v = solve(&srv, D2, "1000");
    no_solution(&v);
    let text = everything(&v);
    assert!(!text.contains("10,000,000"), "{text}");
    assert!(!text.to_ascii_lowercase().contains("limit"), "{text}");
}

/// 4. An override and no solve, over 120 days: still `E_EVAL_UNAVAILABLE` with `E_FORMULA_BUDGET`, not the solve's text.
#[test]
fn an_override_without_a_solve_over_the_limit_keeps_the_budget_error() {
    let (_d, home) = home();
    let srv = server(&home);
    let cell = r#"local/row(id: "r001")"#;
    let v = tool(
        &srv,
        "whatif",
        &format!(r#"{{"request":{},"overrides":[{{"cell":{},"value":"-1"}}]}}"#, q(D120), q(cell)),
    );
    assert!(is_error(&v), "{}", jcs(&v));
    let text = everything(&v);
    assert!(text.contains("E_FORMULA_BUDGET"), "{text}");
    assert!(!text.contains("E_WHATIF_NO_SOLUTION"), "{text}");
}
