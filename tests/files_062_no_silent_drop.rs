//! `publish --to-folder` and computed functions: no line is dropped (datumesh-local 0.6.2, first part; build's
//! REPORT-fault-peer-chain-061.md). Written before the code; changed for 0.7.0 (route 2).
//!
//! On 0.6.1 a `formula` line is dropped without a word, and a function line that carries `formula` is written as a
//! stored function with an empty body. 0.6.2 refused both. With route 2 (0.7.0) the same lines are published: the
//! formula's descriptor and binding and its computed receipts go to the folder, and `check-folder` passes. What stays
//! a refusal is a formula whose callee is in neither the publish file nor the folder (exit 1, nothing written).
//!
//! The only command that takes function lines for a folder is `publish --to-folder`: `import-table --to-folder`
//! writes its own function line (a stored one) and takes no function lines from the user.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::*;

const MISSING: &str = "example.org/weather/missing";
const CALC: &str = "example.org/weather/temp_f";

fn formula_line() -> String {
    format!(
        r#"{{"bound": "{BOUND}", "formula": {}, "signature": {TEMP_SIG}, "source": {}}}"#,
        q(CALC),
        q(r#"example.org/weather/temp(city: city, date: date) * 2"#)
    )
}

/// A function line that carries `formula` (the shape 0.6.1 stores with an empty body).
fn function_with_formula_line() -> String {
    format!(
        r#"{{"bound": "{BOUND}", "formula": {}, "function": {}, "signature": {TEMP_SIG}, "source": {}}}"#,
        q(CALC),
        q(CALC),
        q(r#"example.org/weather/temp(city: city, date: date) * 2"#)
    )
}

fn good_lines() -> Vec<String> {
    vec![
        function_line(TEMP, TEMP_SIG),
        cell_line(TEMP, &temp_args("paris", &day(0)), &number("11"), &first_tx(&day(0)), &first_tx(&day(0))),
    ]
}

/// Publishes `lines` (exit 0), then checks that nothing is dropped: every formula line has its binding and its
/// descriptor in the folder, `outputs` computed receipts of `CALC` are there, and `check-folder` passes.
fn published_with(what: &str, lines: Vec<String>, outputs: usize) {
    let dir = TempDir::new(what);
    let home = publisher_home(dir.path());
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let file = write_lines(dir.path(), "lines.jsonl", &lines);
    let folder = dir.path().join("site");
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&file]);
    assert_eq!(code, 0, "{what}: published, not refused\nstdout: {out}\nstderr: {err}");
    let files = snapshot(&folder);
    // Every formula line of the input has its binding and descriptor.
    let formulas: Vec<String> = lines
        .iter()
        .map(|l| json::parse(l.as_bytes()).unwrap())
        .filter_map(|v| v.get("formula").and_then(Value::as_str).map(str::to_string))
        .collect();
    assert!(!formulas.is_empty());
    for name in &formulas {
        let text =
            files.get(&format!("bindings/{name}.json")).unwrap_or_else(|| panic!("{what}: a binding for {name}"));
        let doc = json::parse(text).unwrap();
        let Some(Value::Array(b)) = doc.get("bindings") else { panic!("{what}: bindings of {name}") };
        assert_eq!(b.len(), 1, "{what}: one binding for {name}");
        let hash = st(&b[0], "fn_hash");
        let d =
            files.get(&format!("descriptors/{hash}.json")).unwrap_or_else(|| panic!("{what}: descriptor of {name}"));
        assert!(!d.is_empty(), "{what}: the descriptor of {name} is not empty");
    }
    // The computed receipts of the formula: one per held output, under the host's key.
    let (ns, f) = CALC.rsplit_once('/').unwrap();
    let computed: Vec<Value> = files
        .iter()
        .filter(|(p, _)| p.starts_with("receipts/"))
        .map(|(_, b)| json::parse(b).unwrap())
        .filter(|r| {
            let c = r.get("cell").unwrap();
            c.get("ns").and_then(Value::as_str) == Some(ns) && c.get("fn").and_then(Value::as_str) == Some(f)
        })
        .collect();
    assert_eq!(computed.len(), outputs, "{what}: computed receipts of {CALC}");
    for r in &computed {
        assert!(st(r, "computed_by").starts_with("example.org#"), "{what}: computed under the host's key");
    }
    let checker = dir.path().join("checker-home");
    datumesh_local::Config::in_dir(&checker).unwrap();
    let (code, out, err) = dm(&checker, &["check-folder", &folder.to_string_lossy()]);
    assert_eq!(code, 0, "{what}: check-folder\nstdout: {out}\nstderr: {err}");
}

#[test]
fn a_formula_line_is_published_with_its_descriptor_binding_and_computed_receipts() {
    let mut lines = good_lines();
    lines.push(formula_line());
    published_with("formula-line", lines, 1);
}

#[test]
fn a_formula_line_right_after_its_callee_is_published_with_its_descriptor_and_binding() {
    // The callee has no cell: nothing to compute, but the formula is not dropped.
    published_with("formula-second", vec![function_line(TEMP, TEMP_SIG), formula_line()], 0);
}

#[test]
fn a_function_line_carrying_formula_is_published_as_a_formula_not_stored_empty() {
    let mut lines = good_lines();
    lines.insert(1, function_with_formula_line());
    published_with("function-with-formula", lines, 1);
}

#[test]
fn the_refusal_also_holds_in_a_second_run_and_leaves_the_folder_as_it_was() {
    let dir = TempDir::new("formula-second-run");
    let home = publisher_home(dir.path());
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let folder = dir.path().join("site");
    let first = write_lines(dir.path(), "first.jsonl", &good_lines());
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&first]);
    assert_eq!(code, 0, "{out}{err}");
    let before = snapshot(&folder);
    // The formula reads a function that is neither in this file nor in the folder.
    let more = write_lines(
        dir.path(),
        "more.jsonl",
        &[
            cell_line(TEMP, &temp_args("paris", &day(1)), &number("12"), &first_tx(&day(1)), &first_tx(&day(1))),
            format!(
                r#"{{"bound": "{BOUND}", "formula": {}, "signature": {TEMP_SIG}, "source": {}}}"#,
                q(CALC),
                q(&format!("{MISSING}(city: city, date: date) * 2"))
            ),
        ],
    );
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&more]);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    let want = format!(
        "publish --to-folder: {}:2: {CALC} reads {MISSING}, which is neither in this file nor in the folder; publish {MISSING} first. Nothing was written.",
        more.display()
    );
    assert!(err.contains(&want), "the message, exactly: {want}\ngot: {err}");
    assert_eq!(snapshot(&folder), before, "the folder is as it was: the good cell before the formula was not written");
}
