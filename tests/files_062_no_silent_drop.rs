//! `publish --to-folder` refuses computed functions instead of dropping them (datumesh-local 0.6.2, first part;
//! build's REPORT-fault-peer-chain-061.md, "What fails", and the suspected cause). Written before the code.
//!
//! On 0.6.1, a `formula` line is dropped without a word, and a function line that carries `formula` is written as a
//! stored function with an empty body. Computed functions in a folder are route 2 (later). Until then each is REFUSED
//! (exit 1) with an error that names the line (`<file>:<line>`) and says
//! `computed functions in a folder are not supported yet`; nothing is written to the folder (the lines before it in
//! the same file included), and no key is made.
//!
//! The only command of 0.6.1 that takes function lines for a folder is `publish --to-folder`: `import-table
//! --to-folder` writes its own function line (a stored one) and takes no function lines from the user, so it has
//! nothing to refuse (its `--map` file describes a table, not a function body).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use common::TempDir;
use files_host::*;

const SAID: &str = "computed functions in a folder are not supported yet";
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

fn refused_with(what: &str, lines: Vec<String>, bad_line_number: usize) {
    let dir = TempDir::new(what);
    let home = publisher_home(dir.path());
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let file = write_lines(dir.path(), "lines.jsonl", &lines);
    let folder = dir.path().join("site");
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&file]);
    assert_eq!(code, 1, "{what}: refused, not dropped\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(SAID), "{what}: says computed functions in a folder are not supported yet: {err}");
    let at = format!("{}:{bad_line_number}", file.display());
    assert!(err.contains(&at), "{what}: names the line {at}: {err}");
    assert!(err.contains(CALC), "{what}: names the function: {err}");
    assert!(out.trim().is_empty(), "{what}: no report: {out}");
    assert!(!folder.exists() || snapshot(&folder).is_empty(), "{what}: nothing written to the folder");
}

#[test]
fn a_formula_line_is_refused_not_dropped() {
    // The bad line is the third: after a good function line and a good cell.
    let mut lines = good_lines();
    lines.push(formula_line());
    refused_with("formula-line", lines, 3);
}

#[test]
fn a_formula_line_right_after_its_callee_is_refused() {
    refused_with("formula-second", vec![function_line(TEMP, TEMP_SIG), formula_line()], 2);
}

#[test]
fn a_function_line_carrying_formula_is_refused_not_stored_empty() {
    let mut lines = good_lines();
    lines.insert(1, function_with_formula_line());
    refused_with("function-with-formula", lines, 2);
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
    let more = write_lines(
        dir.path(),
        "more.jsonl",
        &[
            cell_line(TEMP, &temp_args("paris", &day(1)), &number("12"), &first_tx(&day(1)), &first_tx(&day(1))),
            formula_line(),
        ],
    );
    let (code, _, err) = publish_to_folder(&home, &folder, Some(&key), &[&more]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains(SAID) && err.contains(&format!("{}:2", more.display())), "{err}");
    assert_eq!(snapshot(&folder), before, "the folder is as it was: the good cell before the formula was not written");
}
