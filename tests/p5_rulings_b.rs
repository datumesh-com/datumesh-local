//! The owner's rulings of 6 Dec on P5, part b (/root/datumesh-libs/CONTRACT-p4-trial-fixes.md, "Round 4b (6 Dec,
//! owner)"). Written before the implementation.
//!
//! * A mapping's `source` is held to the same rule as `--relayed-from`: with no `retrieved` member and no `--retrieved`
//!   flag, a relayed import is refused `E_RETRIEVED_MISSING` (nothing written, no key made); with one, the cells'
//!   `source.retrieved` is that value in the canonical instant form (3.3).
//! * `--retrieved now` with times left to the run (no `--asof`) is the run's one instant: every cell's
//!   `source.retrieved` is exactly its `tx` (the same string), and never later than the receipt's `issued`. In an
//!   `--out` file (fault 2 of 0.6.0) tx is left to the publish: retrieved is the run's instant, and no later than tx.
//! * A bare date in a mapping's `retrieved` behaves as the flag's: midnight UTC in the canonical form, with a note.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::{publisher_home, snapshot, write_fixed_key, FILES_HOST};
use table_import::{
    cells, data, import, import_report, is_instant, path_str, read_lines, str_of, trial_flags_now, with_out, ROWS, T0,
};

/// The trial's mapping (as `tests/data/table-import/co2-map.json`, asof and bound `T0`), relayed from Our World in
/// Data, with `source` written as given (`retrieved` only when the test puts it there).
fn mapping(source: &str) -> String {
    format!(
        r#"{{
  "function": "example.org/co2/annual",
  "define": {{
    "signature": {{
      "args": {{"country": {{"type": "string", "valid": false}}, "year": {{"type": "year", "valid": false}}}},
      "order": ["country", "year"],
      "returns": {{"type": "number", "unit": "Mt"}}
    }},
    "bound": "{T0}"
  }},
  "keys": {{"country": {{"column": "country"}}, "year": {{"column": "year"}}}},
  "value": {{"column": "co2_mt"}},
  "asof": {{"const": "{T0}"}},
  "licence": "CC-BY-4.0",
  "summary": "Annual CO2 emissions, in million tonnes of CO2 a year (total, excluding land-use change).",
  "attribution": "Our World in Data, based on the Global Carbon Budget (Global Carbon Project).",
  "label": "annual CO2 emissions",
  "source": {source}
}}
"#
    )
}

const NO_RETRIEVED: &str = r#"{"name": "ourworldindata.org", "url": "https://github.com/owid/co2-data"}"#;

fn with_retrieved(r: &str) -> String {
    format!(r#"{{"name": "ourworldindata.org", "url": "https://github.com/owid/co2-data", "retrieved": "{r}"}}"#)
}

/// Writes the mapping into `dir` and gives the `--map <file>` flags.
fn map_flags(dir: &Path, source: &str) -> Vec<String> {
    let p = dir.join("map.json");
    std::fs::write(&p, mapping(source)).unwrap();
    vec!["--map".to_string(), path_str(&p)]
}

/// `import-table co2.csv <flags> --out <dir>/out.jsonl` from a fresh publisher home: (code, stdout, stderr, the file).
fn import_out(dir: &Path, flags: &[String]) -> (i32, String, String, PathBuf) {
    let home = publisher_home(dir);
    let file = dir.join("out.jsonl");
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &with_out(flags, &file));
    (code, out, err, file)
}

/// Every cell line's `source.retrieved` (every row written).
fn retrieved_of(file: &Path) -> Vec<String> {
    let lines = read_lines(file);
    let cs = cells(&lines);
    assert_eq!(cs.len(), ROWS.len(), "every row written");
    cs.iter()
        .map(|c| {
            str_of(c.get("source").unwrap_or_else(|| panic!("a source member: {}", files_host::jcs(c))), "retrieved")
        })
        .collect()
}

/// The folder's receipts, by path.
fn receipts(folder: &Path) -> BTreeMap<String, Value> {
    snapshot(folder)
        .into_iter()
        .filter(|(k, _)| k.starts_with("receipts/") && k.ends_with(".json"))
        .map(|(k, v)| (k, json::parse(&v).unwrap()))
        .collect()
}

// =====================================================================================================================
// a, b: a mapping's source.retrieved

#[test]
fn pb_a_a_mapping_without_retrieved_and_no_flag_is_refused_before_anything_is_written_or_a_key_is_made() {
    // To a folder, with no signing key: the refusal comes before the home's key is made.
    let dir = TempDir::new("p5b-a-folder");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    let mut flags = map_flags(dir.path(), NO_RETRIEVED);
    flags.extend(["--to-folder".to_string(), path_str(&site)]);
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &flags);
    assert_eq!(code, 1, "a refusal (exit 1)\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_RETRIEVED_MISSING"), "names the code: {err}");
    assert!(!out.contains("\"written\""), "no report: {out}");
    assert!(!site.exists() || snapshot(&site).is_empty(), "nothing written in the folder");
    assert!(!home.join("keys").join(format!("{FILES_HOST}.key")).exists(), "no key is made");

    // To a file.
    let dir = TempDir::new("p5b-a-out");
    let flags = map_flags(dir.path(), NO_RETRIEVED);
    let (code, out, err, file) = import_out(dir.path(), &flags);
    assert_eq!(code, 1, "refused with --out too\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_RETRIEVED_MISSING"), "{err}");
    assert!(!out.contains("\"written\""), "no report: {out}");
    assert!(!file.exists(), "no lines written");
}

#[test]
fn pb_b_a_mapping_with_retrieved_imports_and_the_cells_carry_it_in_canonical_form() {
    for (i, (given, want)) in [
        ("2026-11-27T12:00:00.000000Z", "2026-11-27T12:00:00.000000Z"),
        ("2026-11-27T09:30:00Z", "2026-11-27T09:30:00.000000Z"),
    ]
    .iter()
    .enumerate()
    {
        let dir = TempDir::new(&format!("p5b-b-{i}"));
        let flags = map_flags(dir.path(), &with_retrieved(given));
        let (code, out, err, file) = import_out(dir.path(), &flags);
        assert_eq!(code, 0, "retrieved {given} in the mapping is taken\nstdout: {out}\nstderr: {err}");
        for r in retrieved_of(&file) {
            assert_eq!(&r, want, "the mapping's retrieved {given}, in the canonical instant form");
        }
        assert_eq!(import_report(&out).get("written").and_then(|v| v.as_str()), Some("12"), "{out}");
    }
}

// =====================================================================================================================
// c: --retrieved now with times left to the run is the run's one instant

/// The trial's flags with times left to the run (no `--asof`, no `--bound`) and `--retrieved now`.
fn now_flags() -> Vec<String> {
    let mut flags = trial_flags_now(table_import::CO2);
    while let Some(at) = flags.iter().position(|a| a == "--retrieved") {
        flags.drain(at..at + 2);
    }
    flags.extend(["--retrieved".to_string(), "now".to_string()]);
    flags
}

#[test]
fn pb_c_retrieved_now_without_asof_is_exactly_the_cells_tx() {
    // The lines.
    let dir = TempDir::new("p5b-c-out");
    let (code, out, err, file) = import_out(dir.path(), &now_flags());
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    // Changed for fault 2 of 0.6.0 (to/build 2026-12-13-04, section 3): the --out file leaves tx and asof to the
    // publish, so retrieved is the run's one instant and tx is the publish's (retrieved <= tx, SPEC 8.2; tested in
    // import_table_061_routes.rs). Was: tx in the file, equal to retrieved. The one-run routes below keep retrieved = tx.
    let lines = read_lines(&file);
    let cs = cells(&lines);
    assert_eq!(cs.len(), ROWS.len(), "every row written");
    let r0 = str_of(cs[0].get("source").unwrap(), "retrieved");
    assert!(is_instant(&r0), "{r0}");
    for c in &cs {
        assert!(c.get("tx").is_none() && c.get("asof").is_none(), "times left to the publish");
        let r = str_of(c.get("source").unwrap(), "retrieved");
        assert_eq!(r, r0, "retrieved now = the run's one instant, the same string in every cell");
    }

    // The signed receipts: retrieved = tx, and never later than issued.
    let dir = TempDir::new("p5b-c-folder");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let mut flags = now_flags();
    flags.extend(["--to-folder".to_string(), path_str(&site), "--signing-key".to_string(), path_str(&key)]);
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &flags);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let rs = receipts(&site);
    assert_eq!(rs.len(), ROWS.len(), "one receipt per row");
    let mut txs: Vec<String> = Vec::new();
    for (path, rc) in &rs {
        let tx = str_of(rc, "tx");
        let issued = str_of(rc, "issued");
        let r = str_of(rc.get("source").unwrap_or_else(|| panic!("a source in {path}")), "retrieved");
        assert_eq!(r, tx, "{path}: retrieved now = tx, the same string");
        assert!(r <= issued, "{path}: retrieved no later than issued (SPEC 8.2): {r} > {issued}");
        txs.push(tx);
    }
    txs.dedup();
    assert_eq!(txs.len(), 1, "one instant of the run: {txs:?}");
}

// =====================================================================================================================
// d: a bare date in a mapping's retrieved

#[test]
fn pb_d_a_bare_date_in_a_mapping_is_midnight_utc_with_a_note() {
    let dir = TempDir::new("p5b-d");
    let flags = map_flags(dir.path(), &with_retrieved("2026-11-27"));
    let (code, out, err, file) = import_out(dir.path(), &flags);
    assert_eq!(code, 0, "a bare date is taken\nstdout: {out}\nstderr: {err}");
    for r in retrieved_of(&file) {
        assert_eq!(r, "2026-11-27T00:00:00.000000Z", "a date is midnight UTC, in the canonical instant form");
    }
    // The note: the flag's wording names `--retrieved`; the mapping's may name its member, so only its parts are pinned.
    let note = err.lines().find(|l| l.starts_with("import-table: note: ") && l.contains("2026-11-27 is a date"));
    let note = note.unwrap_or_else(|| panic!("a note on stderr that 2026-11-27 is a date:\n{err}"));
    assert!(
        note.contains("written as 2026-11-27T00:00:00.000000Z (midnight UTC)"),
        "the note names what is written: {note}"
    );
}
