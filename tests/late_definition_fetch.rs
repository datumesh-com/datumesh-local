//! A host rebinds a function with a past `since` after local has worked out a figure with the old definition; local fetches the
//! new definition later and the figure must be the new one (provisional test name; the coordinator decides where this goes).
//! Through local, on the test mesh: `ecb/fx_cross` over open cells (GBP) is computed locally; then the upstream binds the name
//! to a new formula dated 2026-10-01 (after its first binding, 2026-09-01, and before now), and `prefetch` fetches it; the next
//! request for a cell not asked before, and the same cell, must give the new formula's figure (the old one times 1,000).
//!
//! IT WILL FAIL UNTIL LOCAL IS BUILT ON THE UPGRADED STORE: the stored lineage check of the figure worked out with the old
//! definition covers a binding dated before it was worked out (the fault in the released engines 0.7.1 and 0.8.1, see
//! datumesh-engine tests/late_definition.rs), and the store upgrade carries the repair.

#![cfg(unix)]

mod common;

use std::io::Write;

use common::*;

const GBP_X: &str = r#"ecb/fx_cross(base: "USD", quote: "GBP", date: 2026-10-30)"#;
const GBP_X2: &str = r#"ecb/fx_cross(base: "USD", quote: "GBP", date: 2026-10-29)"#;
const NAME: &str = "mesh-test.datumesh.com/ecb/fx_cross";

/// The formula line of `fx_cross` bound at `bound` with `source` (as tests/data/ecb.jsonl writes it).
fn formula_line(bound: &str, source: &str) -> String {
    format!(
        r#"{{"bound": "{bound}", "formula": "{NAME}", "signature": {{"args": {{"base": {{"type": "string", "valid": false}}, "date": {{"type": "date", "valid": true}}, "quote": {{"type": "string", "valid": false}}}}, "order": ["base", "quote", "date"], "returns": {{"type": "number", "unit": {{"of": {{"arg": "quote"}}, "per": {{"arg": "base"}}}}}}}}, "source": {source:?}}}"#
    )
}

fn value(a: &datumesh_local::Reply) -> f64 {
    assert_eq!(a.status, 200, "{}", String::from_utf8_lossy(&a.body));
    s(&receipt(&a.body), "value").parse().unwrap()
}

#[test]
fn a_definition_the_host_dated_in_the_past_is_the_figure_after_the_fetch() {
    let up = upstream();
    let dir = TempDir::new("late-definition");
    let r = resolver(&dir, &up);
    // Worked out with the old definition (fx_rate(EUR, quote) / fx_rate(EUR, base)).
    let old = value(&r.get(GBP_X).unwrap());
    // The host rebinds the name to a new formula, dated in the past (after its first binding, before now).
    let new_source = "(mesh-test.datumesh.com/ecb/fx_rate(base: \"EUR\", quote: quote, date: date) / mesh-test.datumesh.com/ecb/fx_rate(base: \"EUR\", quote: base, date: date)) * 1000";
    let file = dir.path().join("rebind.jsonl");
    std::fs::File::create(&file)
        .unwrap()
        .write_all(format!("{}\n", formula_line("2026-10-01T00:00:00.000000Z", new_source)).as_bytes())
        .unwrap();
    publish_seed(&*up.store, &file);
    // Local fetches the new definition later.
    r.prefetch("ecb/fx_cross", None, false).unwrap();
    let same = value(&r.get(GBP_X).unwrap());
    assert!(
        (same - old * 1000.0).abs() < 1e-6 * old.abs().max(1.0),
        "the same cell after the fetch: {same}, the old figure {old}"
    );
    let other_old = value(&alone(&up, GBP_X2));
    let other = value(&r.get(GBP_X2).unwrap());
    assert!(
        (other - other_old * 1000.0).abs() < 1e-6 * other_old.abs().max(1.0),
        "another cell: {other}, old {other_old}"
    );
}

/// What a fresh machine gives for `call` with the OLD definition: asked before the rebinding is published (a home of its own on
/// the same upstream is not enough once rebound), so this helper reads the old figure from a sibling mesh with the seed only.
fn alone(_up: &Upstream, call: &str) -> datumesh_local::Reply {
    let old_up = upstream();
    let d = TempDir::new("late-definition-old");
    let r = resolver(&d, &old_up);
    r.get(call).unwrap()
}
