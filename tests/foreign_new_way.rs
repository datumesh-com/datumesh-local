//! The local side of "a figure whose way has moved to a cell of ANOTHER mesh" (the coordinator's request of 25 Dec; written
//! before any change; NOT compiled or run by me). World from `prefetch.rs`: the test upstream, its `ecb/fx_rate` USD cell
//! (1.1617, corrected to 1.1777 on the upstream). Local: `local/top(k) = if local/sel(k) = 1 then local/alt(k) else <fx USD>`;
//! sel 1, alt 1.1617 (EQUAL to fx, so the move makes no new value and the OLD receipt is kept: the fault's shape), fx 1.1617:
//! top 1.1617 and the same receipt after sel becomes 2; the upstream corrects the fx cell to 1.1777. One test uses alt 7 as the
//! ordinary case (a new receipt at the move).
//! The local rows carry CC-BY-4.0 like the fx cell, so value and licence are equal at the move and the receipt stays.
//! `a_refresh_moves_top`, `a_new_resolver_...` and `a_prefetched_...` are green only with an engine that has the repair (428b966);
//! with the published 0.8.1 they are expected RED for the engine's own reason (the other two pin today's rules).
//! LEFT OUT: a prefetch of the fx cell by itself (`r.prefetch` takes a slice or a function name, not a cell); one test prefetches
//! the fx slice instead of reading the cell first.
//! Expected GREEN today, by reading (local refresh follows the held cells, not the receipt's inputs); the tests pin it:
//! * without a refresh a held cell is not fetched again: top stays 1.1617 and the upstream sees no request (today's rule);
//! * `r.refresh()`: top is 1.1777; a new resolver over the same home sees it too.

mod common;

use common::*;
use datumesh_core::json;
use datumesh_local::Resolver;

const SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": {"of": "USD", "per": "EUR"}}}"#;
const SRC: &str = r#"if local/sel(k: k) = 1 then local/alt(k: k) else mesh-test.datumesh.com/ecb/fx_rate(base: "EUR", quote: "USD", date: 2026-10-30)"#;
/// When the functions are defined: after the upstream binds `fx_rate` (2026-09-01) and before every local cell's tx, and the clock after the story's last tx.
const DEFINED: &str = "2026-09-02T00:00:00.000000Z";
const LATER: &str = "2026-12-01T00:00:00.000000Z";
const TX1: &str = "2026-09-03T09:00:00.000000Z";
const TX2: &str = "2026-09-04T09:00:00.000000Z";
const TX3: &str = "2026-11-03T09:00:00.000000Z";
const TOP: &str = r#"local/top(k: "x")"#;

fn local_cell(f: &str, value: &str, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/{f}", "args": {{"k": {{"type": "string", "value": "x"}}}}}}, "value": {{"type": "number", "value": "{value}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC-BY-4.0", "summary": "A figure."}}"#
    )
}

fn publish(r: &Resolver, dir: &TempDir, name: &str, lines: &[String]) {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(dir, name, &refs)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
}

fn top(r: &Resolver) -> String {
    let g = r.get(TOP).unwrap();
    assert_eq!(g.status, 200, "{}", String::from_utf8_lossy(&g.body));
    s(&receipt(&g.body), "value")
}

/// Up to the correction on the upstream: top is 7, then 1.1617 once sel is 2.
fn story(up: &Upstream, dir: &TempDir, rows: &TempDir, alt: &str, prefetch: bool) -> Resolver {
    // The functions are defined at the clock's start, BEFORE the cells' tx (a name is bound as of its definition); the clock then stands at each
    // tx while it is published (rule A) and at the end of the story after it.
    let clock = ManualClock::new(DEFINED);
    let r = resolver_at(dir, up, &clock);
    let sig = json::parse(SIG.as_bytes()).unwrap();
    for f in ["sel", "alt"] {
        r.define_stored(&format!("local/{f}"), &sig).unwrap_or_else(|e| panic!("{e:?}"));
    }
    r.define_formula("local/top", SRC, &sig).unwrap_or_else(|e| panic!("{e:?}"));
    clock.set(TX1);
    publish(&r, rows, "first.jsonl", &[local_cell("sel", "1", TX1), local_cell("alt", alt, TX1)]);
    if prefetch {
        r.prefetch(FX_SLICE, None, false).unwrap_or_else(|e| panic!("{e:?}"));
    }
    assert_eq!(top(&r), alt);
    let before = r.get(TOP).unwrap().body;
    clock.set(TX2);
    publish(&r, rows, "second.jsonl", &[local_cell("sel", "2", TX2)]);
    clock.set(LATER);
    assert_eq!(top(&r), "1.1617", "sel is 2: top reads the fx cell, which is held now");
    if alt == "1.1617" {
        assert_eq!(r.get(TOP).unwrap().body, before, "equal value at the move: the old receipt is kept");
    }
    let t = TX3;
    let line = datumesh_core::json::parse(
        format!(
            r#"{{"cell": {{"fn": "mesh-test.datumesh.com/ecb/fx_rate", "args": {{"base": {{"type": "string", "value": "EUR"}}, "date": {{"type": "date", "value": "2026-10-30"}}, "quote": {{"type": "string", "value": "USD"}}}}}}, "value": {{"type": "number", "value": "1.1777"}}, "tx": "{t}", "asof": "{t}", "licence": "CC-BY-4.0", "summary": "A correction."}}"#
        )
        .as_bytes(),
    )
    .unwrap();
    up.publish_lines(&[line]);
    r
}

#[test]
fn without_a_refresh_a_held_cell_is_not_fetched_again() {
    let (up, dir, rows) = (upstream(), TempDir::new("fnw"), TempDir::new("fnw-rows"));
    let r = story(&up, &dir, &rows, "1.1617", false);
    let before = up.requests();
    assert_eq!(top(&r), "1.1617", "today's rule, pinned: the held cell is not asked again without a refresh");
    assert_eq!(up.requests(), before);
}

#[test]
fn a_refresh_moves_top() {
    let (up, dir, rows) = (upstream(), TempDir::new("fnw2"), TempDir::new("fnw2-rows"));
    let r = story(&up, &dir, &rows, "1.1617", false);
    let f = r.refresh().unwrap();
    assert!(f.failed.is_empty(), "{:?}", f.failed);
    assert_eq!(top(&r), "1.1777");
}

#[test]
fn a_new_resolver_over_the_same_home_sees_the_refreshed_cell() {
    let (up, dir, rows) = (upstream(), TempDir::new("fnw3"), TempDir::new("fnw3-rows"));
    let r = story(&up, &dir, &rows, "1.1617", false);
    r.refresh().unwrap();
    drop(r);
    let r2 = resolver(&dir, &up);
    assert_eq!(top(&r2), "1.1777");
}

#[test]
fn the_ordinary_case_a_new_receipt_at_the_move_then_a_refresh() {
    let (up, dir, rows) = (upstream(), TempDir::new("fnw4"), TempDir::new("fnw4-rows"));
    let r = story(&up, &dir, &rows, "7", false);
    r.refresh().unwrap();
    assert_eq!(top(&r), "1.1777");
}

#[test]
fn a_prefetched_fx_slice_then_a_refresh_moves_top() {
    let (up, dir, rows) = (upstream(), TempDir::new("fnw5"), TempDir::new("fnw5-rows"));
    let r = story(&up, &dir, &rows, "1.1617", true);
    r.refresh().unwrap();
    assert_eq!(top(&r), "1.1777");
}
