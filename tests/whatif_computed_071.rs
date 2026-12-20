//! datumesh-local 0.7.1: what-if over a computed cell (tests only; the behaviour already works).
//!
//! * A chain of three steps, stored `rate`, computed `df = 1 / (1 + rate)`, computed
//!   `pv = 100 * df`: a what-if on `pv` that sets the computed middle point `df` answers from the
//!   override, and the real figures (`pv`, `df`) read exactly as before, with nothing stored.
//! * The keyed case: `curve(day) = rate(day) * 2` over a stored keyed table and `total = sum(curve(day: [2026-11-01..2026-11-03]))` (a computed slice needs a bounded range: `day: *` is refused at define time as `E_FORMULA_UNBOUNDED`):
//!   overriding one member of the curve changes `total` by exactly that member's difference, and
//!   the real `total` and member are unchanged.
//!
//! The world is `whatif.rs`'s local one: a resolver on a manual clock, the stored cells published
//! from a JSONL file, then the formulas defined.

use std::sync::Arc;

use datumesh_core::json;
use datumesh_local::mcp::McpServer;
use datumesh_local::Resolver;

mod common;
#[path = "support/tools.rs"]
mod tools;

use common::*;
use tools::{everything, is_error, items, jcs, structured, tool};

const T: &str = "2026-11-15T12:00:00.000000Z";
const CELLS_TX: &str = "2026-11-15T11:00:00.000000Z";
const SIG: &str = r#"{"args": {"day": {"type": "date", "valid": true}}, "order": ["day"], "returns": {"type": "number", "unit": "1"}}"#;
const NO_ARGS_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;

/// A resolver with `local/rate(day)` stored: one cell per `(day, value)`; the clock is at `T`.
fn world(rates: &[(&str, &str)]) -> (TempDir, Arc<Resolver>, McpServer) {
    let up = upstream();
    let dir = TempDir::new("whatif-computed");
    let tmp = TempDir::new("whatif-computed-tmp");
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Arc::new(resolver_at(&dir, &up, &clock));
    let sig = |t: &str| json::parse(t.as_bytes()).unwrap();
    r.define_stored("local/rate", &sig(SIG)).unwrap();
    let lines: Vec<String> = rates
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
    clock.set(T);
    let srv = McpServer::new(r.clone());
    (dir, r, srv)
}

/// The value of a plain read of `call`, and the body's bytes.
fn read(r: &Resolver, call: &str) -> (String, Vec<u8>) {
    let a = r.get(call).unwrap_or_else(|e| panic!("{call}: {e:?}"));
    (s(&receipt(&a.body), "value"), a.body)
}

/// The what-if tool's scenario value for `request` with one override.
fn whatif_value(srv: &McpServer, request: &str, cell: &str, value: &str) -> String {
    let args = format!(
        r#"{{"request":{},"overrides":[{{"cell":{},"value":{}}}]}}"#,
        tools::q(request),
        tools::q(cell),
        tools::q(value)
    );
    let v = tool(srv, "whatif", &args);
    assert!(!is_error(&v), "{}", jcs(&v));
    assert!(items(&v)[0].starts_with("Scenario (not a fact):"), "{:?}", items(&v)[0]);
    let sc = structured(&v);
    assert_eq!(s(sc, "outcome"), "scenario", "{}", jcs(sc));
    assert!(sc.get("receipt").is_none() && sc.get("trust").is_none(), "{}", jcs(sc));
    assert!(!everything(&v).to_lowercase().contains("verified"));
    s(sc, "value")
}

#[test]
fn a_whatif_sets_the_middle_point_of_a_three_step_chain_and_changes_nothing_real() {
    let (_dir, r, srv) = world(&[("2026-11-01", "0.25")]);
    r.define_formula("local/df", "1 / (1 + local.invalid/rate(day: day))", &json::parse(SIG.as_bytes()).unwrap())
        .unwrap();
    r.define_formula("local/pv", "100 * local.invalid/df(day: day)", &json::parse(SIG.as_bytes()).unwrap()).unwrap();
    let pv = "local/pv(day: 2026-11-01)";
    let df = "local/df(day: 2026-11-01)";

    let (pv_before, pv_body) = read(&r, pv);
    let (df_before, df_body) = read(&r, df);
    assert_eq!(pv_before, "80");
    assert_eq!(df_before, "0.8");

    // Setting the computed middle point answers from the override.
    assert_eq!(whatif_value(&srv, pv, df, "0.5"), "50");

    // The real figures read as before (the same bytes), and the scenario stored nothing.
    let (pv_after, pv_body_after) = read(&r, pv);
    let (df_after, df_body_after) = read(&r, df);
    assert_eq!((pv_after.as_str(), df_after.as_str()), ("80", "0.8"));
    assert_eq!(pv_body_after, pv_body);
    assert_eq!(df_body_after, df_body);
    // The stored input is untouched too.
    assert_eq!(read(&r, "local/rate(day: 2026-11-01)").0, "0.25");
}

#[test]
fn a_whatif_sets_one_member_of_a_curve_read_by_a_sum() {
    let (_dir, r, srv) = world(&[("2026-11-01", "1"), ("2026-11-02", "2"), ("2026-11-03", "3.5")]);
    r.define_formula("local/curve", "local.invalid/rate(day: day) * 2", &json::parse(SIG.as_bytes()).unwrap()).unwrap();
    r.define_formula(
        "local/total",
        "sum(local.invalid/curve(day: [2026-11-01..2026-11-03]))",
        &json::parse(NO_ARGS_SIG.as_bytes()).unwrap(),
    )
    .unwrap();
    let total = "local/total()";
    let member = "local/curve(day: 2026-11-02)";

    let (total_before, total_body) = read(&r, total);
    let (member_before, member_body) = read(&r, member);
    assert_eq!(total_before, "13");
    assert_eq!(member_before, "4");

    // The member goes from 4 to 10: the total moves by exactly 6.
    assert_eq!(whatif_value(&srv, total, member, "10"), "19");

    let (total_after, total_body_after) = read(&r, total);
    let (member_after, member_body_after) = read(&r, member);
    assert_eq!((total_after.as_str(), member_after.as_str()), ("13", "4"));
    assert_eq!(total_body_after, total_body);
    assert_eq!(member_body_after, member_body);
}
