//! The units, integer, year and month round (CONTRACT-units-year-integer.md; spec-0.7.3, D136 to D141), the client's
//! part: the unit list shipped with the command and readable offline (RULINGS-2026-11-30.md, 3 Dec, "the publishing
//! trial rerun", ruling 1), errors that name it and suggest a spelling, and publishing with the types the trial
//! needed (ruling 2: "the right unit and a typed year", the gate of ruling 3).
//!
//! * `datumesh units` prints every unit of units.md (727 strings in spec-0.7.3) with its meaning; `datumesh units
//!   <query>` searches the units and their meanings; `--json` prints a JSON array of `{"unit", "meaning", "group"}`;
//!   `--path` prints the path of the units.md the package carries. None of them needs the network or a home's
//!   configuration beyond the default.
//! * `publish --to-folder` accepts `co2(country: string, year: year valid) -> number in Mt`, a cell keyed by a typed
//!   year, and an `integer` return; it prints the meaning of each unit it accepted and the minimum reader (spec-0.7.3)
//!   when it writes a unit or type newer than spec-0.7.1.
//! * `E_CANON_UNIT` names `datumesh units` and suggests the listed spelling: `Mt CO2` gives `Mt` and the label advice,
//!   `MT` and `megatonne` give `Mt`, `tonne` gives `t`, `%` gives `percent`, `year` gives the type `year`. A number year
//!   argument without a unit names the types `year` and `integer`. `E_CANON_TYPE` for `int` suggests `integer`.
//!   `E_CANON_NUMBER` for `466.270` gives `466.27` (proposal item 10: publish keeps refusing; only import normalises).
//! * A number in `a` on an argument named `year` is published with a warning: a number in `a` is a duration, a
//!   calendar year is the type `year`.
//!
//! These fail today: `units` is an unknown command, and the types and units are spec-0.7.1's.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::Path;

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::*;

const CO2: &str = "example.org/stats/co2";
const CO2_SIG: &str = r#"{"args": {"country": {"type": "string", "valid": false}, "year": {"type": "year", "valid": true}}, "order": ["country", "year"], "returns": {"type": "number", "unit": "Mt"}}"#;

fn co2_args(country: &str, year: &str) -> String {
    format!(
        r#"{{"country": {{"type": "string", "value": "{country}"}}, "year": {{"type": "year", "value": "{year}"}}}}"#
    )
}

fn sig_with(year_decl: &str, returns: &str) -> String {
    format!(
        r#"{{"args": {{"country": {{"type": "string", "valid": false}}, "year": {year_decl}}}, "order": ["country", "year"], "returns": {returns}}}"#
    )
}

/// The units of every `units-*` block of a units.md text.
fn blocks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with("```units-") {
            inside = true;
        } else if inside && line.starts_with("```") {
            inside = false;
        } else if inside {
            out.extend(line.split_whitespace().map(String::from));
        }
    }
    out
}

fn shipped_units_md(home: &Path) -> String {
    let (code, out, err) = dm(home, &["units", "--path"]);
    assert_eq!(code, 0, "units --path answers\nstdout: {out}\nstderr: {err}");
    let path = out.trim();
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("units --path names a readable file ({path}): {e}"))
}

// ---------------------------------------------------------------------------------------------------------------------
// The list, shipped and readable offline

#[test]
fn units_path_names_the_shipped_units_md() {
    let dir = TempDir::new("units-path");
    let home = publisher_home(dir.path());
    let text = shipped_units_md(&home);
    assert!(text.starts_with("# Datumesh units"), "the file is units.md");
    assert!(text.contains("Status: part of `spec-0.7.3`"), "the round's units.md");
    assert_eq!(blocks(&text).len(), 727, "727 units in spec-0.7.3");
}

#[test]
fn units_lists_every_unit_with_its_meaning() {
    let dir = TempDir::new("units-list");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["units"]);
    assert_eq!(code, 0, "units answers\nstdout: {out}\nstderr: {err}");
    let words: std::collections::BTreeSet<&str> =
        out.split_whitespace().map(|w| w.trim_matches(['`', ',', ':'])).collect();
    let missing: Vec<String> =
        blocks(&shipped_units_md(&home)).into_iter().filter(|u| !words.contains(u.as_str())).collect();
    assert!(missing.is_empty(), "{} units not printed: {missing:?}", missing.len());
    for (unit, meaning) in [("Mt", "megatonne"), ("t", "tonne"), ("a", "year"), ("wk", "week"), ("ha", "hectare")] {
        assert!(
            out.lines().any(|l| l.split_whitespace().any(|w| w.trim_matches(['`', ',', ':']) == unit)
                && l.to_lowercase().contains(meaning)),
            "{unit} is printed with its meaning ({meaning}): {out}"
        );
    }
}

#[test]
fn units_query_searches_names_and_meanings() {
    let dir = TempDir::new("units-query");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["units", "tonne"]);
    assert_eq!(code, 0, "units tonne answers\nstdout: {out}\nstderr: {err}");
    for u in ["t", "kt", "Mt", "Gt"] {
        assert!(out.split_whitespace().any(|w| w.trim_matches(['`', ',', ':']) == u), "{u} matches tonne: {out}");
    }
    assert!(!out.split_whitespace().any(|w| w.trim_matches(['`', ',', ':']) == "EUR"), "EUR does not: {out}");
}

#[test]
fn units_json_is_the_list() {
    let dir = TempDir::new("units-json");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["units", "--json"]);
    assert_eq!(code, 0, "units --json answers\nstdout: {out}\nstderr: {err}");
    let v = json::parse(out.trim().as_bytes()).unwrap_or_else(|e| panic!("JSON: {e}: {out}"));
    let Value::Array(items) = v else { panic!("a JSON array: {out}") };
    let mut units: Vec<String> = items
        .iter()
        .map(|i| {
            assert!(i.get("meaning").and_then(Value::as_str).is_some_and(|m| !m.is_empty()), "a meaning: {}", jcs(i));
            assert!(i.get("group").and_then(Value::as_str).is_some(), "a group: {}", jcs(i));
            i.get("unit").and_then(Value::as_str).unwrap().to_string()
        })
        .collect();
    let mut listed = blocks(&shipped_units_md(&home));
    units.sort();
    listed.sort();
    assert_eq!(units, listed);
}

// ---------------------------------------------------------------------------------------------------------------------
// Publishing with the types and units the trial needed

fn publish_lines(name: &str, lines: &[String]) -> (i32, String, String) {
    let dir = TempDir::new(name);
    let home = publisher_home(dir.path());
    let key = dir.path().join("keys").join("example.org.key");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    write_fixed_key(&key);
    let input = write_lines(dir.path(), "lines.jsonl", lines);
    let folder = dir.path().join("site");
    publish_to_folder(&home, &folder, Some(&key), &[&input])
}

#[test]
fn publish_a_typed_year_in_megatonnes() {
    let lines = vec![
        function_line(CO2, CO2_SIG),
        cell_line(CO2, &co2_args("DEU", "2024"), &number("572.3"), &first_tx("2026-10-01"), &first_tx("2026-10-01")),
        cell_line(CO2, &co2_args("DEU", "0999"), &number("0.1"), &first_tx("2026-10-01"), &first_tx("2026-10-01")),
    ];
    let (code, out, err) = publish_lines("units-publish-year", &lines);
    assert_eq!(code, 0, "a year valid-time argument and Mt publish\nstdout: {out}\nstderr: {err}");
    let all = format!("{out}\n{err}");
    assert!(all.contains("Mt") && all.to_lowercase().contains("megatonne"), "the meaning of Mt is printed: {all}");
    assert!(all.contains("spec-0.7.3"), "the minimum reader is named (a unit and type newer than spec-0.7.1): {all}");
}

#[test]
fn publish_an_integer_return() {
    let sig = sig_with(r#"{"type": "year", "valid": true}"#, r#""integer""#);
    let lines = vec![
        function_line("example.org/stats/population", &sig),
        cell_line(
            "example.org/stats/population",
            &co2_args("DEU", "2024"),
            r#"{"type": "integer", "value": "83500000"}"#,
            &first_tx("2026-10-01"),
            &first_tx("2026-10-01"),
        ),
    ];
    let (code, out, err) = publish_lines("units-publish-integer", &lines);
    assert_eq!(code, 0, "an integer needs no unit\nstdout: {out}\nstderr: {err}");
}

fn refused(name: &str, sig: &str) -> String {
    let (code, out, err) = publish_lines(name, &[function_line(CO2, sig)]);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    err
}

fn unit_sig(unit: &str) -> String {
    sig_with(r#"{"type": "year", "valid": true}"#, &format!(r#"{{"type": "number", "unit": {}}}"#, q(unit)))
}

#[test]
fn a_unit_with_a_substance_suggests_the_unit_and_the_label() {
    let err = refused("units-err-substance", &unit_sig("Mt CO2"));
    assert!(err.contains("E_CANON_UNIT"), "{err}");
    assert!(err.contains("\"Mt\""), "suggests Mt: {err}");
    assert!(err.contains("label"), "says the substance goes in the label: {err}");
    assert!(err.contains("datumesh units"), "names the list: {err}");
}

#[test]
fn wrong_spellings_suggest_the_listed_one() {
    let cases = [("MT", "\"Mt\""), ("megatonne", "\"Mt\""), ("tonne", "\"t\""), ("%", "\"percent\""), ("mt", "\"Mt\"")];
    for (i, (unit, want)) in cases.into_iter().enumerate() {
        let err = refused(&format!("units-err-spelling-{i}"), &unit_sig(unit));
        assert!(err.contains("E_CANON_UNIT"), "{unit}: {err}");
        assert!(err.contains(want), "{unit} suggests {want}: {err}");
        assert!(err.contains("datumesh units"), "{unit}: names the list: {err}");
    }
}

#[test]
fn a_year_unit_points_to_the_year_type() {
    let err = refused("units-err-year-unit", &unit_sig("year"));
    assert!(err.contains("E_CANON_UNIT"), "{err}");
    assert!(err.contains("type") && err.contains("\"year\""), "a calendar year is the type year: {err}");
}

#[test]
fn a_number_year_without_a_unit_names_the_types() {
    let sig = sig_with(r#"{"type": "number", "valid": true}"#, r#"{"type": "number", "unit": "Mt"}"#);
    let err = refused("units-err-number-year", &sig);
    assert!(err.contains("E_CANON_UNIT"), "{err}");
    assert!(err.contains("\"year\"") && err.contains("\"integer\""), "names the types year and integer: {err}");
}

#[test]
fn int_suggests_integer() {
    let sig = sig_with(r#"{"type": "int", "valid": false}"#, r#"{"type": "number", "unit": "Mt"}"#);
    let err = refused("units-err-int", &sig);
    assert!(err.contains("E_CANON_TYPE"), "{err}");
    assert!(err.contains("integer"), "suggests integer: {err}");
}

#[test]
fn a_trailing_zero_gives_the_canonical_number() {
    let lines = vec![
        function_line(CO2, CO2_SIG),
        cell_line(
            CO2,
            &co2_args("ZAF", "2024"),
            r#"{"type": "number", "value": "466.270"}"#,
            &first_tx("2026-10-01"),
            &first_tx("2026-10-01"),
        ),
    ];
    let (code, out, err) = publish_lines("units-err-number", &lines);
    assert_eq!(code, 1, "publish keeps refusing a non-canonical number\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_CANON_NUMBER") && err.contains("466.27\""), "gives the canonical spelling: {err}");
}

#[test]
fn a_year_in_annum_is_warned() {
    let sig = sig_with(r#"{"type": "number", "unit": "a", "valid": false}"#, r#"{"type": "number", "unit": "Mt"}"#);
    let (code, out, err) = publish_lines("units-warn-annum", &[function_line(CO2, &sig)]);
    assert_eq!(code, 0, "a number in a is valid\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("duration") && err.contains("year"), "warns that a calendar year is the type year: {err}");
}
