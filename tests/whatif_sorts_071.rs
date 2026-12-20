//! datumesh-local 0.7.1: a slice override's `add` and `remove` lists are accepted in any order.
//!
//! The engine wants both lists sorted by cell id (an unsorted list is `E_ENVELOPE`); `POST /whatif`
//! sorted them itself, local's MCP tool did not. Local's `Resolver::whatif` sorts them now, so the
//! order a client writes them in does not matter, and the answer is the one the sorted order gives.
//!
//! The cell id is a hash, so the tests do not compute it: each list is posted in both orders, and
//! one of the two is always the reverse of the sorted one. Both must be accepted and answer alike.
//! `Resolver::whatif` is crate-private, so the MCP tool is the one entry here; the CLI's `whatif`
//! takes `--set` value overrides only, and the localhost endpoint has no `/whatif`: neither can
//! carry a slice override, so neither has a case.
//!
//! The world: stored `local/rate(day)` for three days (1, 2, 4) and `total() = sum(rate(day: *))`,
//! which reads exactly the slice `local/rate(day: *)` that the override names.

use std::sync::Arc;

use datumesh_core::json;
use datumesh_local::mcp::McpServer;
use datumesh_local::Resolver;

mod common;
#[path = "support/tools.rs"]
mod tools;

use common::*;
use tools::{is_error, jcs, structured, tool};

const T: &str = "2026-11-15T12:00:00.000000Z";
const CELLS_TX: &str = "2026-11-15T11:00:00.000000Z";
const SIG: &str = r#"{"args": {"day": {"type": "date", "valid": true}}, "order": ["day"], "returns": {"type": "number", "unit": "1"}}"#;
const NO_ARGS_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
const SLICE: &str = "local/rate(day: *)";
const TOTAL: &str = "local/total()";

fn rate(day: &str) -> String {
    format!("local/rate(day: {day})")
}

fn world() -> (TempDir, Arc<Resolver>, McpServer) {
    let up = upstream();
    let dir = TempDir::new("whatif-sorts");
    let tmp = TempDir::new("whatif-sorts-tmp");
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Arc::new(resolver_at(&dir, &up, &clock));
    r.define_stored("local/rate", &json::parse(SIG.as_bytes()).unwrap()).unwrap();
    let lines: Vec<String> = [("2026-11-01", "1"), ("2026-11-02", "2"), ("2026-11-03", "4")]
        .iter()
        .map(|(day, v)| {
            format!(
                r#"{{"cell": {{"fn": "local/rate", "args": {{"day": {{"type": "date", "value": "{day}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{CELLS_TX}", "asof": "{CELLS_TX}", "licence": "CC0-1.0", "summary": "A test cell."}}"#
            )
        })
        .collect();
    let refs: Vec<&str> = lines.iter().map(|l| l.as_str()).collect();
    let f = jsonl(&tmp, "rate.jsonl", &refs);
    r.publish(&f).unwrap();
    r.define_formula("local/total", "sum(local.invalid/rate(day: *))", &json::parse(NO_ARGS_SIG.as_bytes()).unwrap())
        .unwrap();
    clock.set(T);
    let srv = McpServer::new(r.clone());
    (dir, r, srv)
}

/// `{"cell": .., "value": ..}` members.
fn adds(members: &[(&str, &str)]) -> String {
    let m: Vec<String> =
        members.iter().map(|(c, v)| format!(r#"{{"cell":{},"value":{}}}"#, tools::q(c), tools::q(v))).collect();
    format!("[{}]", m.join(","))
}

fn removes(cells: &[&str]) -> String {
    let m: Vec<String> = cells.iter().map(|c| tools::q(c)).collect();
    format!("[{}]", m.join(","))
}

/// The scenario value of `total()` with one slice override, given as the `add` and `remove` JSON.
fn total_with(srv: &McpServer, add: &str, remove: &str) -> String {
    let args = format!(
        r#"{{"request":{},"overrides":[{{"slice":{},"add":{add},"remove":{remove}}}]}}"#,
        tools::q(TOTAL),
        tools::q(SLICE)
    );
    let v = tool(srv, "whatif", &args);
    assert!(!is_error(&v), "add {add} remove {remove}: {}", jcs(&v));
    let sc = structured(&v);
    assert_eq!(s(sc, "outcome"), "scenario", "{}", jcs(sc));
    s(sc, "value")
}

#[test]
fn the_world_reads_as_expected() {
    let (_dir, r, _srv) = world();
    let a = r.get(TOTAL).unwrap();
    assert_eq!(s(&receipt(&a.body), "value"), "7");
}

#[test]
fn added_members_in_either_order_answer_the_same_figure() {
    let (_dir, r, srv) = world();
    let (d4, d5) = (rate("2026-11-04"), rate("2026-11-05"));
    let one = adds(&[(&d4, "10"), (&d5, "20")]);
    let other = adds(&[(&d5, "20"), (&d4, "10")]);
    // One of the two is the reverse of the sorted order; both are accepted: 7 + 10 + 20.
    assert_eq!(total_with(&srv, &one, "[]"), "37");
    assert_eq!(total_with(&srv, &other, "[]"), "37");
    // A scenario is not a fact: the real total is unchanged.
    assert_eq!(s(&receipt(&r.get(TOTAL).unwrap().body), "value"), "7");
}

#[test]
fn three_added_members_in_every_order_answer_the_same_figure() {
    let (_dir, _r, srv) = world();
    let c = [(rate("2026-11-04"), "10"), (rate("2026-11-05"), "20"), (rate("2026-11-06"), "40")];
    let perms = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    for p in perms {
        let list: Vec<(&str, &str)> = p.iter().map(|&i| (c[i].0.as_str(), c[i].1)).collect();
        assert_eq!(total_with(&srv, &adds(&list), "[]"), "77", "order {p:?}");
    }
}

#[test]
fn removed_members_in_either_order_answer_the_same_figure() {
    let (_dir, r, srv) = world();
    let (d1, d2) = (rate("2026-11-01"), rate("2026-11-02"));
    // Removing the days worth 1 and 2 leaves 4.
    assert_eq!(total_with(&srv, "[]", &removes(&[&d1, &d2])), "4");
    assert_eq!(total_with(&srv, "[]", &removes(&[&d2, &d1])), "4");
    assert_eq!(s(&receipt(&r.get(TOTAL).unwrap().body), "value"), "7");
}

#[test]
fn add_and_remove_together_in_every_order_answer_the_same_figure() {
    let (_dir, _r, srv) = world();
    let (d1, d2, d4, d5) = (rate("2026-11-01"), rate("2026-11-02"), rate("2026-11-04"), rate("2026-11-05"));
    // 7 - 1 - 2 + 10 + 20 = 34.
    for add in [adds(&[(&d4, "10"), (&d5, "20")]), adds(&[(&d5, "20"), (&d4, "10")])] {
        for rm in [removes(&[&d1, &d2]), removes(&[&d2, &d1])] {
            assert_eq!(total_with(&srv, &add, &rm), "34", "add {add} remove {rm}");
        }
    }
}
