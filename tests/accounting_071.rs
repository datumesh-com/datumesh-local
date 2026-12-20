//! datumesh-local 0.7.1, items 2, 4 and 5 (accounting). Written before the fix.
//!
//! * Item 2: a text column imports. `import-table` of a string value column failed with
//!   `E_CANON_UNIT at $.signature.returns: only a number return is written as an object`; a value column named with
//!   no `:type` and no `--unit` is read as a number. The fix: a string return is the bare type name, and an untyped
//!   column whose values are not numbers is taken as text (said on stderr). A numeric column with no unit is still
//!   refused. The help marks `--licence`, `--summary` and the choice `--own | --relayed-from` as required.
//! * Item 4: `calc --asof T0 'local/q2()'` over a formula that reads a formula failed with `store: the input receipt
//!   <hash> is not held` (a computation in the past is not stored, and the lineage read the store).
//! * Item 5: the sum by label and date range, a pin (it passes on 0.7.0).
//!
//! The home is built in process on a manual clock before the cells' times (so the definitions are bound before them);
//! the commands run through [`datumesh_local::cli::run`].

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::Path;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};

// ---------------------------------------------------------------------------------------------------------------------
// Item 2: text tables

fn text_flags(value: &str) -> Vec<String> {
    [
        "--function",
        "local/status",
        "--key",
        "id=id:integer",
        "--value",
        value,
        "--own",
        "--licence",
        "CC-BY-4.0",
        "--summary",
        "Status.",
        "--publish",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn import_csv(home: &Path, csv: &Path, args: &[String]) -> (i32, String, String) {
    let mut all: Vec<&str> = vec!["import-table", csv.to_str().unwrap()];
    all.extend(args.iter().map(String::as_str));
    dm(home, &all)
}

/// The value text of the answer to `request` (`get`), from the envelope's receipt.
fn answer(home: &Path, request: &str) -> String {
    let (code, out, err) = dm(home, &["get", request]);
    assert_eq!(code, 0, "get {request}\nstdout: {out}\nstderr: {err}");
    let env = json::parse(out.trim_end().as_bytes()).unwrap();
    env.get("receipt")
        .and_then(|r| r.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a value in {out}"))
        .to_string()
}

fn status_csv(dir: &Path, rows: &[&str]) -> std::path::PathBuf {
    let p = dir.join("status.csv");
    std::fs::write(&p, format!("id,status\n{}\n", rows.join("\n"))).unwrap();
    p
}

#[test]
fn a2_text_value_column_imports() {
    let dir = TempDir::new("acc-a2-text");
    let home = publisher_home(dir.path());
    let csv = status_csv(dir.path(), &["1,open", "2,closed"]);
    let (code, out, err) = import_csv(&home, &csv, &text_flags("status:string"));
    assert_eq!(code, 0, "a text column imports\nstdout: {out}\nstderr: {err}");
    assert_eq!(answer(&home, "local/status(id: 2)"), "closed");
    assert_eq!(answer(&home, "local/status(id: 1)"), "open");
}

#[test]
fn a2_untyped_text_column_is_text() {
    let dir = TempDir::new("acc-a2-untyped");
    let home = publisher_home(dir.path());
    let csv = status_csv(dir.path(), &["1,open", "2,closed"]);
    let (code, out, err) = import_csv(&home, &csv, &text_flags("status"));
    assert_eq!(code, 0, "an untyped, unitless column of words imports as text\nstdout: {out}\nstderr: {err}");
    assert!(
        err.to_lowercase().contains("text") || err.contains("string"),
        "stderr says the column was taken as text: {err}"
    );
    assert_eq!(answer(&home, "local/status(id: 2)"), "closed");
}

#[test]
fn a2_untyped_numeric_column_still_needs_unit() {
    let dir = TempDir::new("acc-a2-numeric");
    let home = publisher_home(dir.path());
    let csv = status_csv(dir.path(), &["1,10", "2,20"]);
    let (code, out, err) = import_csv(&home, &csv, &text_flags("status"));
    assert_ne!(code, 0, "a numeric column with no type and no unit is refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("unit"), "and the refusal is about the unit: {err}");
    // Nothing was published.
    let (code, _, _) = dm(&home, &["get", "local/status(id: 2)"]);
    assert_ne!(code, 0, "nothing was kept");
}

#[test]
fn a2_help_marks_required() {
    let dir = TempDir::new("acc-a2-help");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["import-table", "--help"]);
    assert_eq!(code, 0, "{err}");
    let usage = out.split("<source>:").next().unwrap();
    for flag in ["--licence", "--summary"] {
        let at = usage.find(flag).unwrap_or_else(|| panic!("{flag} in the usage: {usage}"));
        let before = &usage[..at];
        assert!(
            before.rfind('[').is_none_or(|o| before.rfind(']').is_some_and(|c| c > o)),
            "{flag} is required, so not inside optional brackets: {usage}"
        );
    }
    let at = usage.find("--own").expect("--own in the usage");
    let before = &usage[..at];
    assert!(
        before.rfind('[').is_none_or(|o| before.rfind(']').is_some_and(|c| c > o)),
        "the choice --own | --relayed-from is required: {usage}"
    );
    assert!(usage.contains("--own |") && usage.contains("--relayed-from"), "the choice is shown: {usage}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Items 4 and 5: the ledger

const LEDGER_SIG: &str = r#"{"args": {"account": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "line": {"type": "integer", "valid": false}}, "order": ["account", "date", "line"], "returns": {"type": "number", "unit": "GBP"}}"#;
const NOARG_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "GBP"}}"#;
const Q1_SRC: &str = r#"sum(local/ledger(account: "4000", date: [2026-01-01..2026-03-31], line: *))"#;
const Q2_SRC: &str = "local/q1() * 2";
/// When the first four rows are published; T0 is when "nothing is asked"; the correction comes after.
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

/// A home with the ledger (rows published at `T_PUB`), the formulas `q1` and `q2`; the clock then stands at `T_PUB`.
fn ledger_home() -> (TempDir, std::path::PathBuf, std::sync::Arc<ManualClock>, Resolver) {
    let dir = TempDir::new("acc-ledger");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_stored("local/ledger", &sig(LEDGER_SIG)).unwrap();
    r.define_formula("local/q1", Q1_SRC, &sig(NOARG_SIG)).unwrap();
    r.define_formula("local/q2", Q2_SRC, &sig(NOARG_SIG)).unwrap();
    clock.set(T_PUB);
    let lines = [
        row("4000", "2026-01-05", 1, "100", T_PUB),
        row("4000", "2026-03-31", 2, "20.5", T_PUB),
        row("4000", "2026-04-01", 3, "7", T_PUB),
        row("5000", "2026-02-01", 4, "999", T_PUB),
    ];
    let tmp = TempDir::new("acc-ledger-rows");
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let f = jsonl(&tmp, "ledger.jsonl", &refs);
    r.publish(&f).unwrap();
    (dir, home, clock, r)
}

/// The number as the command wrote it in a `calc` answer.
fn calc_value(home: &Path, formula: &str, asof: Option<&str>) -> (String, Value) {
    let mut args = vec!["calc", formula];
    if let Some(a) = asof {
        args.extend(["--asof", a]);
    }
    let (code, out, err) = dm(home, &args);
    assert_eq!(code, 0, "calc {formula} {asof:?}\nstdout: {out}\nstderr: {err}");
    let v = json::parse(out.trim_end().as_bytes()).unwrap();
    let value = v.get("value").and_then(Value::as_str).unwrap_or_else(|| panic!("a value in {out}")).to_string();
    (value, v)
}

fn num(s: &str) -> f64 {
    s.parse().unwrap_or_else(|_| panic!("a number: {s}"))
}

#[test]
fn a4_calc_asof_over_a_formula_reading_a_formula() {
    let (_dir, home, clock, r) = ledger_home();
    // At T0 nothing is asked. After T0, row 1 is corrected: a new version, the old figure stays readable (note 07).
    clock.set(T_FIX);
    let tmp = TempDir::new("acc-fix");
    let f = jsonl(&tmp, "fix.jsonl", &[&row("4000", "2026-01-05", 1, "150", T_FIX)]);
    r.publish(&f).unwrap();
    drop(r);

    // Now and at T0, through get.
    assert_eq!(num(&answer(&home, "local/q2()")), 341.0, "q2 now");
    assert_eq!(num(&answer(&home, &format!("local/q2()?asof={T0}"))), 241.0, "q2 at T0 by get");
    let row1 = r#"local/ledger(account: "4000", date: 2026-01-05, line: 1)"#;
    assert_eq!(num(&answer(&home, &format!("{row1}?asof={T0}"))), 100.0, "the stored row at T0");
    assert_eq!(num(&answer(&home, row1)), 150.0, "the stored row now");

    // calc at T0 over the formula that reads a formula.
    let (value, whole) = calc_value(&home, "local/q2()", Some(T0));
    assert_eq!(num(&value), 241.0, "calc --asof T0 of q2: {}", files_host::jcs(&whole));
    let Some(Value::Array(lineage)) = whole.get("lineage") else { panic!("a lineage: {}", files_host::jcs(&whole)) };
    assert!(!lineage.is_empty(), "a lineage: {}", files_host::jcs(&whole));
    // The inner formula and the plain sum at T0, and calc now.
    assert_eq!(num(&calc_value(&home, "local/q1()", Some(T0)).0), 120.5);
    assert_eq!(num(&calc_value(&home, Q1_SRC, Some(T0)).0), 120.5);
    assert_eq!(num(&calc_value(&home, "local/q2()", None).0), 341.0, "calc now");
}

#[test]
fn a5_sum_by_label_and_date_range() {
    let (_dir, home, _clock, _r) = ledger_home();
    // The plain sum: account 4000 only, 2026-01-01..2026-03-31 only (2026-04-01 and account 5000 left out).
    let (value, whole) = calc_value(&home, Q1_SRC, None);
    assert_eq!(num(&value), 120.5, "the sum: {}", files_host::jcs(&whole));
    // Through a defined formula.
    assert_eq!(num(&answer(&home, "local/q1()")), 120.5, "q1 by get");
    assert_eq!(num(&calc_value(&home, "local/q1()", None).0), 120.5, "q1 by calc");
    assert_eq!(num(&answer(&home, "local/q2()")), 241.0, "and a formula over it");
    // The other label and the other range are different sums.
    let (v, _) =
        calc_value(&home, r#"sum(local/ledger(account: "5000", date: [2026-01-01..2026-03-31], line: *))"#, None);
    assert_eq!(num(&v), 999.0);
    let (v, _) =
        calc_value(&home, r#"sum(local/ledger(account: "4000", date: [2026-04-01..2026-04-30], line: *))"#, None);
    assert_eq!(num(&v), 7.0);
}
