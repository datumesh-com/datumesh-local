//! datumesh-local 0.7.1, item 4 (the implementer's own test): `calc --asof T0` over a formula that reads TWO past
//! computed figures, as a VAT box reads several sums. Each computed input of a past read is made, not stored, and
//! carries its issue time, so the lineage of the answer must come from the evaluation itself (engine 0.8.1
//! `keep_unstored`), not from asking again. Written before the fix: with a re-ask that pairs one missing input with
//! one unmatched answer, two missing inputs fail with "the input receipt <hash> is not held".

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::Path;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};

const LEDGER_SIG: &str = r#"{"args": {"account": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "line": {"type": "integer", "valid": false}}, "order": ["account", "date", "line"], "returns": {"type": "number", "unit": "GBP"}}"#;
const NOARG_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "GBP"}}"#;
const SALES_SRC: &str = r#"sum(local/ledger(account: "4000", date: [2026-01-01..2026-03-31], line: *))"#;
const COSTS_SRC: &str = r#"sum(local/ledger(account: "5000", date: [2026-01-01..2026-03-31], line: *))"#;
const BOTH_SRC: &str = "local/sales() + local/costs()";
const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const T0: &str = "2026-12-05T10:00:00.000000Z";
const T_FIX: &str = "2026-12-10T10:00:00.000000Z";

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

fn row(account: &str, date: &str, line: u32, amount: &str, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/ledger", "args": {{"account": {{"type": "string", "value": "{account}"}}, "date": {{"type": "date", "value": "{date}"}}, "line": {{"type": "integer", "value": "{line}"}}}}}}, "value": {{"type": "number", "value": "{amount}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A ledger line."}}"#
    )
}

/// A home with the ledger, `sales`, `costs` and `both` (reading the two); rows at `T_PUB`, both accounts corrected
/// at `T_FIX`; the clock then stands at `T_FIX`.
fn home() -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new("calc-asof-two");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_stored("local/ledger", &sig(LEDGER_SIG)).unwrap();
    r.define_formula("local/sales", SALES_SRC, &sig(NOARG_SIG)).unwrap();
    r.define_formula("local/costs", COSTS_SRC, &sig(NOARG_SIG)).unwrap();
    r.define_formula("local/both", BOTH_SRC, &sig(NOARG_SIG)).unwrap();
    clock.set(T_PUB);
    let tmp = TempDir::new("calc-asof-two-rows");
    let lines = [
        row("4000", "2026-01-05", 1, "100", T_PUB),
        row("4000", "2026-03-31", 2, "20.5", T_PUB),
        row("5000", "2026-02-01", 3, "999", T_PUB),
    ];
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "ledger.jsonl", &refs)).unwrap();
    clock.set(T_FIX);
    let fix = [row("4000", "2026-01-05", 1, "150", T_FIX), row("5000", "2026-02-01", 3, "1000", T_FIX)];
    let refs: Vec<&str> = fix.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "fix.jsonl", &refs)).unwrap();
    drop(r);
    (dir, home)
}

fn calc(home: &Path, formula: &str, asof: Option<&str>) -> Value {
    let mut args = vec!["calc", formula];
    if let Some(a) = asof {
        args.extend(["--asof", a]);
    }
    let (code, out, err) = dm(home, &args);
    assert_eq!(code, 0, "calc {formula} {asof:?}\nstdout: {out}\nstderr: {err}");
    json::parse(out.trim_end().as_bytes()).unwrap()
}

fn num(v: &Value) -> f64 {
    let s = v.get("value").and_then(Value::as_str).unwrap_or_else(|| panic!("a value: {}", files_host::jcs(v)));
    s.parse().unwrap_or_else(|_| panic!("a number: {s}"))
}

/// The lineage's calls, sorted, each entry checked to name a receipt (64 hex digits).
fn lineage_calls(v: &Value) -> Vec<String> {
    let Some(Value::Array(lineage)) = v.get("lineage") else { panic!("a lineage: {}", files_host::jcs(v)) };
    let mut calls: Vec<String> = lineage
        .iter()
        .map(|l| {
            let receipt = l.get("receipt").and_then(Value::as_str).unwrap_or_default();
            assert!(
                receipt.len() == 64 && receipt.bytes().all(|b| b.is_ascii_hexdigit()),
                "each entry names its receipt: {}",
                files_host::jcs(v)
            );
            assert_eq!(l.get("trust").and_then(Value::as_str), Some("computed"), "{}", files_host::jcs(v));
            l.get("call").and_then(Value::as_str).unwrap_or_default().to_string()
        })
        .collect();
    calls.sort();
    calls
}

#[test]
fn calc_asof_over_two_past_computed_figures() {
    let (_dir, home) = home();
    // Now: 150 + 20.5 + 1000; at T0: 100 + 20.5 + 999.
    assert_eq!(num(&calc(&home, BOTH_SRC, None)), 1170.5, "now");
    let past = calc(&home, BOTH_SRC, Some(T0));
    assert_eq!(num(&past), 1119.5, "at T0: {}", files_host::jcs(&past));
    assert_eq!(
        lineage_calls(&past),
        ["local.invalid/costs()", "local.invalid/sales()"],
        "both inputs: {}",
        files_host::jcs(&past)
    );
}

#[test]
fn calc_asof_of_a_formula_reading_two() {
    let (_dir, home) = home();
    let past = calc(&home, "local/both()", Some(T0));
    assert_eq!(num(&past), 1119.5, "at T0: {}", files_host::jcs(&past));
    assert_eq!(lineage_calls(&past), ["local.invalid/both()"], "{}", files_host::jcs(&past));
    // And again: a second past read makes the same answer and lineage (nothing was kept by the first).
    let again = calc(&home, BOTH_SRC, Some(T0));
    assert_eq!(num(&again), 1119.5);
    assert_eq!(lineage_calls(&again).len(), 2);
}
