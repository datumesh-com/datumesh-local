//! Table import: the table loader and "load everything and keep" (CONTRACT-table-import.md, recast 5 Dec; the user's
//! item 22, ruling 11 of 3 Dec, and answers 8 and 9 of 5 Dec). Written before the command exists: today `datumesh
//! import-table` is `unknown command import-table` (exit 2), so every test here fails at its first assertion on the
//! command's answer.
//!
//! * **Whose data (answer 9).** The command must be told whose data it is: `--own` (the publisher's own) or
//!   `--relayed-from <name> <url>` (taken from another body: the receipt's `source`, so the cell is `relayed`, SPEC.md
//!   8.1, 5.5). With neither it refuses before reading anything (exit 2). The trial's data was another body's (Our
//!   World in Data), so its acceptance cases are relayed. A free attribution text goes in the summary.
//! * **The trial's needs (ruling 11).** Key and value columns from flags; canonical numbers (`466.270` → `466.27`,
//!   floats as the shortest decimal, the count of changed values reported); unit (today's list, the seam in
//!   `support/table_import.rs`), licence, attribution; the catalogue line; the page's tx/asof/bound rule.
//! * **Sources.** CSV, TSV, JSONL and SQLite give byte-identical lines for one table (PostgreSQL in
//!   `table_import_postgres.rs`); the mapping file and the flags give byte-identical lines.
//! * **Loader-shaped.** `describe` and `mark` are seen in the dry run's `describe` line; `load` is every row (with
//!   `--where` and `--limit` pushed down); "keep" writes through today's store: `--out` lines, `--publish` into the
//!   local store (receipts signed at once), `--to-folder` through the files route. No licence refusal in the load
//!   (answer 8).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::path::Path;

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::{dm, envelope, jcs, publisher_home, reader_home, snapshot, write_fixed_key, StaticServer};
use table_import::*;

fn out_path(dir: &Path) -> std::path::PathBuf {
    dir.join("lines.jsonl")
}

/// Imports the fixture CSV with `args` and `--out`: (code, stdout, stderr, the out file).
fn import_csv(dir: &Path, args: &[String]) -> (i32, String, String, std::path::PathBuf) {
    let home = publisher_home(dir);
    let out = out_path(dir);
    let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(args, &out));
    (code, o, e, out)
}

fn assert_ok(code: i32, out: &str, err: &str) {
    assert_eq!(code, 0, "the import succeeds\nstdout: {out}\nstderr: {err}");
}

fn assert_nothing_written(out: &Path) {
    assert!(!out.exists(), "nothing is written: {} exists", out.display());
}

// =====================================================================================================================
// Whose data (the user's answer 9, 5 Dec)

const WHOSE: &str = "whose data";

#[test]
fn neither_own_nor_relayed_is_refused_before_anything_is_read() {
    let dir = TempDir::new("ti-whose-neither");
    let (code, out, err, file) = import_csv(dir.path(), &trial_flags_unowned(CO2));
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    let line = first_line(&err);
    assert!(line.contains(WHOSE), "the message asks whose data it is: {line}");
    assert!(line.contains("--own") && line.contains("--relayed-from"), "and names both flags: {line}");
    assert!(out.trim().is_empty(), "no report: {out}");
    assert_nothing_written(&file);
}

#[test]
fn neither_in_a_mapping_file_is_refused_too() {
    let dir = TempDir::new("ti-whose-map");
    let text = std::fs::read_to_string(data("co2-map.json")).unwrap();
    let mut map = json::parse(text.as_bytes()).unwrap();
    if let Value::Object(m) = &mut map {
        m.retain(|(k, _)| k != "source");
    }
    let map_path = dir.path().join("map.json");
    std::fs::write(&map_path, jcs(&map)).unwrap();
    let (code, out, err, file) = import_csv(dir.path(), &["--map".into(), path_str(&map_path)]);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    let line = first_line(&err);
    assert!(line.contains(WHOSE) && line.contains("--own") && line.contains("--relayed-from"), "{line}");
    assert_nothing_written(&file);
}

#[test]
fn own_and_relayed_together_are_refused() {
    let dir = TempDir::new("ti-whose-both");
    let mut args = trial_flags(CO2);
    args.push("--own".into());
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    let line = first_line(&err);
    assert!(line.contains("--own") && line.contains("--relayed-from"), "{line}");
    assert!(line.contains("exclude each other"), "{line}");
    assert_nothing_written(&file);
}

#[test]
fn relayed_data_sets_the_source_member_of_every_cell() {
    let dir = TempDir::new("ti-relayed-source");
    let (code, out, err, file) = import_csv(dir.path(), &trial_flags(CO2));
    assert_ok(code, &out, &err);
    let lines = read_lines(&file);
    let cells = cells(&lines);
    assert_eq!(cells.len(), ROWS.len());
    let want = format!(r#"{{"name":"{SOURCE_NAME}","retrieved":"{T0}","url":"{SOURCE_URL}"}}"#);
    for c in cells {
        let src = c.get("source").unwrap_or_else(|| panic!("a source member: {}", jcs(c)));
        assert_eq!(jcs(src), want, "the source: the body's DNS name, the URL, retrieved at the cell's tx");
    }
}

#[test]
fn own_data_has_no_source_member() {
    let dir = TempDir::new("ti-own");
    let mut args = trial_flags_unowned(CO2);
    args.push("--own".into());
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    let lines = read_lines(&file);
    assert_eq!(cells(&lines).len(), ROWS.len());
    for c in cells(&lines) {
        assert!(c.get("source").is_none(), "the publisher's own data: no source: {}", jcs(c));
    }
}

#[test]
fn relayed_from_needs_a_dns_name_and_an_https_url() {
    let dir = TempDir::new("ti-relayed-shape");
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--relayed-from", "Our World in Data");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    assert!(first_line(&err).contains("--relayed-from") && first_line(&err).contains("DNS name"), "{err}");
    assert_nothing_written(&file);

    let mut args = trial_flags(CO2);
    let at = args.iter().position(|a| a == "--relayed-from").unwrap();
    args[at + 2] = "http://github.com/owid/co2-data".into();
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    assert!(first_line(&err).contains("--relayed-from") && first_line(&err).contains("https://"), "{err}");
    assert_nothing_written(&file);
}

#[test]
fn relaying_oneself_is_refused() {
    let dir = TempDir::new("ti-relay-self");
    let mut args = trial_flags_unowned(CO2);
    args.extend(["--relayed-from".into(), "example.org".into(), "https://example.org/co2.csv".into()]);
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("example.org") && err.contains("relay"), "a publisher does not relay itself: {err}");
    assert_nothing_written(&file);
}

#[test]
fn retrieved_sets_the_sources_instant_and_may_not_be_later_than_the_run() {
    let dir = TempDir::new("ti-retrieved");
    let mut args = trial_flags(CO2);
    args.extend(["--retrieved".into(), "2026-11-27T12:00:00.000000Z".into()]);
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    for c in cells(&read_lines(&file)) {
        assert_eq!(str_of(c.get("source").unwrap(), "retrieved"), "2026-11-27T12:00:00.000000Z");
    }
    std::fs::remove_file(&file).unwrap();

    // Later than the run (so later than the receipt's issued): E_TIME_ORDER, nothing written.
    let mut args = trial_flags(CO2);
    args.extend(["--retrieved".into(), "2099-01-01T00:00:00.000000Z".into()]);
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_TIME_ORDER"), "{err}");
    assert_nothing_written(&file);
}

#[test]
fn the_attribution_text_goes_in_the_summary() {
    let dir = TempDir::new("ti-attribution");
    let (code, out, err, file) = import_csv(dir.path(), &trial_flags(CO2));
    assert_ok(code, &out, &err);
    for c in cells(&read_lines(&file)) {
        assert_eq!(str_of(c, "summary"), trial_summary(), "the summary text, a space, the attribution");
    }
    std::fs::remove_file(&file).unwrap();

    // The attribution alone is the summary.
    let mut args = trial_flags(CO2);
    drop_flag(&mut args, "--summary");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    for c in cells(&read_lines(&file)) {
        assert_eq!(str_of(c, "summary"), format!("Attribution: {ATTRIBUTION}"));
    }
    std::fs::remove_file(&file).unwrap();

    // Neither: a receipt needs a summary.
    let mut args = trial_flags(CO2);
    drop_flag(&mut args, "--summary");
    drop_flag(&mut args, "--attribution");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    assert!(first_line(&err).contains("--summary") && first_line(&err).contains("--attribution"), "{err}");
    assert_nothing_written(&file);
}

// =====================================================================================================================
// The trial's needs (3 Dec, ruling 11), with the trial's table

#[test]
fn the_trials_table_by_flags_gives_these_lines() {
    let dir = TempDir::new("ti-trial-lines");
    let (code, out, err, file) = import_csv(dir.path(), &trial_flags(CO2));
    assert_ok(code, &out, &err);
    let raw = raw_lines(&file);
    // The function, then the catalogue line, then one cell line per row in the table's order; each line JCS.
    assert_eq!(raw.len(), 2 + ROWS.len(), "{raw:#?}");
    let function = format!(
        r#"{{"bound":"{T0}","function":"{CO2}","signature":{{"args":{{"country":{{"type":"string","valid":false}},"year":{{"type":"{YEAR_TYPE}","valid":false}}}},"order":["country","year"],"returns":{{"type":"number","unit":"{TRIAL_UNIT}"}}}}}}"#
    );
    assert_eq!(raw[0], function, "the function line");
    let catalog = format!(
        r#"{{"catalog":"{CO2}","description":{},"kind":"function","label":{}}}"#,
        files_host::q(DESCRIPTION),
        files_host::q(LABEL)
    );
    assert_eq!(raw[1], catalog, "the catalogue line");
    let south_africa_2024 = format!(
        r#"{{"asof":"{T0}","cell":{{"args":{{"country":{{"type":"string","value":"South Africa"}},"year":{{"type":"{YEAR_TYPE}","value":"2024"}}}},"fn":"{CO2}"}},"licence":"CC-BY-4.0","source":{{"name":"{SOURCE_NAME}","retrieved":"{T0}","url":"{SOURCE_URL}"}},"summary":{},"tx":"{T0}","value":{{"type":"number","value":"466.27"}}}}"#,
        files_host::q(&trial_summary())
    );
    assert_eq!(raw[2 + 2], south_africa_2024, "the third row's cell line");
    let lines = read_lines(&file);
    for (i, (country, year, _, canonical)) in ROWS.iter().enumerate() {
        let c = &lines[2 + i];
        assert_eq!((arg(c, "country"), arg(c, "year")), (country.to_string(), year.to_string()), "row order");
        assert_eq!(value_of(c), *canonical, "{country} {year}");
    }
    let r = import_report(&out);
    assert_eq!(str_of(&r, "function"), CO2);
    assert_eq!(count(&r, "read"), ROWS.len());
    assert_eq!(count(&r, "written"), ROWS.len());
    assert_eq!(count(&r, "normalised"), CSV_NORMALISED, "466.270, 442.750 and 1491.020 were changed");
    assert_eq!((count(&r, "rejected"), count(&r, "skipped"), count(&r, "unchanged")), (0, 0, 0));
}

#[test]
fn numbers_in_text_are_made_canonical_and_counted() {
    let dir = TempDir::new("ti-canon-text");
    let csv = "country,year,co2_mt\nA,2000,466.270\nB,2000,1.500e3\nC,2000,007.50\nD,2000,-0.0\nE,2000,12\nF,2000,0.000\nG,2000,0.5\n";
    let src = write_csv(dir.path(), "t.csv", csv);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&trial_flags(CO2), &out));
    assert_ok(code, &o, &e);
    let lines = read_lines(&out);
    let got: Vec<String> = cells(&lines).iter().map(|c| value_of(c)).collect();
    assert_eq!(got, ["466.27", "1500", "7.5", "0", "12", "0", "0.5"]);
    assert_eq!(count(&import_report(&o), "normalised"), 5, "five texts were not canonical; 12 and 0.5 were");
}

#[test]
fn floats_from_a_database_are_the_shortest_decimal_of_the_figure() {
    let dir = TempDir::new("ti-canon-float");
    let db = dir.path().join("f.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch("CREATE TABLE t (country TEXT, year INTEGER, co2_mt REAL)").unwrap();
    let values: [f64; 7] = [0.1, 0.1 + 0.2, 1e-7, 1e21, 466.27, -0.0, 25507.824];
    for (i, v) in values.iter().enumerate() {
        c.execute("INSERT INTO t VALUES (?1, 2000, ?2)", rusqlite::params![format!("C{i}"), v]).unwrap();
    }
    drop(c);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), "SELECT country, year, co2_mt FROM t ORDER BY rowid".into()]);
    let (code, o, e) = import(&home, &sqlite_source(&db), &with_out(&args, &out));
    assert_ok(code, &o, &e);
    let lines = read_lines(&out);
    let got: Vec<String> = cells(&lines).iter().map(|c| value_of(c)).collect();
    assert_eq!(got, ["0.1", "0.30000000000000004", "0.0000001", "1000000000000000000000", "466.27", "0", "25507.824"]);
    assert_eq!(count(&import_report(&o), "normalised"), 0, "a float has no text to change: it is not counted");
}

#[test]
fn integer_and_text_columns_of_a_database() {
    let dir = TempDir::new("ti-canon-sql-text");
    let db = dir.path().join("t.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE t (country TEXT, year INTEGER, co2_mt);
         INSERT INTO t VALUES ('A', 2000, 42), ('B', 2000, '466.270'), ('C', 2001, '1.5');",
    )
    .unwrap();
    drop(c);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), "SELECT country, year, co2_mt FROM t ORDER BY rowid".into()]);
    let (code, o, e) = import(&home, &sqlite_source(&db), &with_out(&args, &out));
    assert_ok(code, &o, &e);
    let lines = read_lines(&out);
    let got: Vec<String> = cells(&lines).iter().map(|c| value_of(c)).collect();
    assert_eq!(got, ["42", "466.27", "1.5"]);
    // An integer year column mapped to a string key is its decimal text.
    assert_eq!(arg(cells(&lines)[0], "year"), "2000");
    assert_eq!(count(&import_report(&o), "normalised"), 1, "the text 466.270 was changed");
}

#[test]
fn an_unlisted_unit_is_refused_naming_the_list_and_suggesting_a_spelling() {
    let dir = TempDir::new("ti-unit");
    // As the trial's agents wrote it (a substance in the unit): refused under today's list and the proposed one.
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--unit", "Mt CO2");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("Mt CO2") && err.contains("units.md"), "the error names the unit and the list: {err}");
    assert_nothing_written(&file);

    // A wrong case: the error suggests the listed spelling.
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--unit", "KG");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("units.md"), "{err}");
    assert!(err.contains("did you mean \"kg\""), "a suggestion: {err}");
    assert_nothing_written(&file);

    // Listed units today pass.
    for unit in ["kg", "percent", "1"] {
        let mut args = trial_flags(CO2);
        set_flag(&mut args, "--unit", unit);
        let (code, out, err, file) = import_csv(dir.path(), &args);
        assert_ok(code, &out, &err);
        let lines = read_lines(&file);
        let f = function_lines(&lines)[0];
        let ret = f.get("signature").and_then(|s| s.get("returns")).unwrap();
        assert_eq!(str_of(ret, "unit"), unit);
        std::fs::remove_file(&file).unwrap();
    }
}

#[test]
fn the_catalogue_line_is_written_once_and_its_label_defaults_to_the_name() {
    let dir = TempDir::new("ti-catalog");
    let (code, out, err, file) = import_csv(dir.path(), &trial_flags(CO2));
    assert_ok(code, &out, &err);
    let lines = read_lines(&file);
    let cat = catalog_lines(&lines);
    assert_eq!(cat.len(), 1, "one catalogue line per import");
    assert_eq!(str_of(cat[0], "description"), DESCRIPTION);
    assert_eq!(str_of(cat[0], "kind"), "function");
    std::fs::remove_file(&file).unwrap();

    // No --label: the name's last segment, `_` read as a space.
    let mut args = trial_flags("example.org/co2/annual_emissions");
    drop_flag(&mut args, "--label");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    let lines = read_lines(&file);
    assert_eq!(str_of(catalog_lines(&lines)[0], "label"), "annual emissions");
    std::fs::remove_file(&file).unwrap();

    // No --description: no catalogue line.
    let mut args = trial_flags(CO2);
    drop_flag(&mut args, "--description");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    assert!(catalog_lines(&read_lines(&file)).is_empty());
}

#[test]
fn a_bound_later_than_now_is_refused() {
    let dir = TempDir::new("ti-bound-future");
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--bound", FUTURE);
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("--bound") && err.contains(FUTURE) && err.contains("later than now"), "{err}");
    assert_nothing_written(&file);
}

#[test]
fn an_asof_later_than_now_is_refused() {
    let dir = TempDir::new("ti-asof-future");
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--asof", FUTURE);
    drop_flag(&mut args, "--bound");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("--asof") && err.contains("later than now"), "{err}");
    assert_nothing_written(&file);
}

#[test]
fn a_bound_after_the_cells_asof_is_refused() {
    let dir = TempDir::new("ti-bound-after");
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--bound", "2026-11-29T00:00:00.000000Z");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("--bound") && err.contains("unbound"), "the cells would be unbound as of their tx: {err}");
    assert_nothing_written(&file);
}

/// Changed for fault 2 of 0.6.0 (to/build 2026-12-13-04, section 3; CONTRACT-piece3-final.md): times left to the run
/// are left to the publish. The file has no `bound`, no `tx` and no `asof`, so `datumesh publish <file>` starts the
/// binding at its own clock (rule A) and tx = asof = that start (the page's rule, at the publish). Was: the file
/// carried the instant it was written, which `publish` then refused as earlier than its clock.
#[test]
fn times_left_to_the_run_are_left_to_the_publish() {
    let dir = TempDir::new("ti-times-now");
    let (code, out, err, file) = import_csv(dir.path(), &trial_flags_now(CO2));
    assert_ok(code, &out, &err);
    let lines = read_lines(&file);
    assert!(function_lines(&lines)[0].get("bound").is_none(), "no bound: the publish starts the binding");
    for c in cells(&lines) {
        assert!(c.get("tx").is_none() && c.get("asof").is_none(), "no tx, no asof: the publish's clock gives them");
        assert_eq!(str_of(c.get("source").unwrap(), "retrieved"), T0, "retrieved as given");
    }
}

#[test]
fn asof_from_a_column_sets_tx_and_asof_per_row_and_the_bound_to_the_earliest() {
    let dir = TempDir::new("ti-asof-column");
    let csv = "country,year,co2_mt,released\nWorld,2023,37791.3,2024-11-13T00:00:00.000000Z\nWorld,2024,37900.1,2025-11-13T00:00:00.000000Z\n";
    let src = write_csv(dir.path(), "t.csv", csv);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--asof", "released");
    drop_flag(&mut args, "--bound");
    set_flag(&mut args, "--retrieved", T0);
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&args, &out));
    assert_ok(code, &o, &e);
    let lines = read_lines(&out);
    assert_eq!(str_of(function_lines(&lines)[0], "bound"), "2024-11-13T00:00:00.000000Z", "the earliest tx");
    let got: Vec<(String, String)> = cells(&lines).iter().map(|c| (str_of(c, "tx"), str_of(c, "asof"))).collect();
    assert_eq!(
        got,
        [
            ("2024-11-13T00:00:00.000000Z".to_string(), "2024-11-13T00:00:00.000000Z".to_string()),
            ("2025-11-13T00:00:00.000000Z".to_string(), "2025-11-13T00:00:00.000000Z".to_string()),
        ]
    );
}

#[test]
fn the_licence_is_required_and_checked() {
    let dir = TempDir::new("ti-licence");
    let mut args = trial_flags(CO2);
    drop_flag(&mut args, "--licence");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    assert!(first_line(&err).contains("--licence"), "{err}");
    assert_nothing_written(&file);

    // The trial's `about` table's text is not a licence identifier.
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--licence", "CC BY 4.0");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("CC BY 4.0") && err.contains("licence"), "{err}");
    assert_nothing_written(&file);
}

#[test]
fn the_load_has_no_licence_gate() {
    // Answer 8 (5 Dec): the licence gate stands where a cell is computed on or kept by a reader, not in the loader's
    // load. A licence this home has not accepted is imported as given.
    let dir = TempDir::new("ti-licence-gate");
    let licence = "https://example.org/licences/members-only";
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--licence", licence);
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    for c in cells(&read_lines(&file)) {
        assert_eq!(str_of(c, "licence"), licence);
    }
}

// =====================================================================================================================
// Sources: CSV, TSV, JSONL, SQLite (PostgreSQL: table_import_postgres.rs)

#[test]
fn csv_tsv_jsonl_and_sqlite_give_byte_identical_lines() {
    let dir = TempDir::new("ti-sources");
    let home = publisher_home(dir.path());
    let db = co2_sqlite(dir.path());
    let mut sql_args = trial_flags(CO2);
    sql_args.extend(["--query".into(), CO2_QUERY.into()]);
    let runs: Vec<(&str, String, Vec<String>, usize)> = vec![
        ("csv", path_str(&data("co2.csv")), trial_flags(CO2), CSV_NORMALISED),
        ("tsv", path_str(&data("co2.tsv")), trial_flags(CO2), CSV_NORMALISED),
        ("jsonl", path_str(&data("co2.jsonl")), trial_flags(CO2), CSV_NORMALISED),
        ("sqlite", sqlite_source(&db), sql_args, 0),
    ];
    let mut outputs = Vec::new();
    for (name, source, args, normalised) in runs {
        let out = dir.path().join(format!("{name}.jsonl"));
        let (code, o, e) = import(&home, &source, &with_out(&args, &out));
        assert_eq!(code, 0, "{name}\nstdout: {o}\nstderr: {e}");
        let r = import_report(&o);
        assert_eq!(count(&r, "written"), ROWS.len(), "{name}");
        // A JSON number is read by its text (466.270 is not canonical); a REAL column is a float (not counted).
        assert_eq!(count(&r, "normalised"), normalised, "{name}");
        outputs.push((name, std::fs::read(&out).unwrap()));
    }
    for (name, bytes) in &outputs[1..] {
        assert!(bytes == &outputs[0].1, "{name} gives the same lines as csv");
    }
}

#[test]
fn a_database_is_read_only_a_write_in_the_query_is_refused_by_it() {
    let dir = TempDir::new("ti-sqlite-ro");
    let db = co2_sqlite(dir.path());
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    // Not a plain SELECT: the database, opened read-only (`mode=ro`), refuses the write.
    let query =
        "WITH t AS (SELECT 1) INSERT INTO co2_annual SELECT 'X', 1999, 1.0 FROM t RETURNING country, year, co2_mt";
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), query.into()]);
    let (code, o, e) = import(&home, &sqlite_source(&db), &with_out(&args, &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    let lower = e.to_ascii_lowercase();
    assert!(lower.contains("readonly") || lower.contains("read-only"), "the database's refusal is reported: {e}");
    assert_nothing_written(&out);
    let c = rusqlite::Connection::open(&db).unwrap();
    let n: i64 = c.query_row("SELECT count(*) FROM co2_annual", [], |r| r.get(0)).unwrap();
    assert_eq!(n as usize, ROWS.len(), "the table is unchanged");
}

#[test]
fn where_and_limit_are_pushed_down_into_a_database() {
    let dir = TempDir::new("ti-sqlite-where");
    let db = co2_sqlite(dir.path());
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), CO2_QUERY.into(), "--where".into(), "country = 'World'".into()]);
    let (code, o, e) = import(&home, &sqlite_source(&db), &with_out(&args, &out));
    assert_ok(code, &o, &e);
    let lines = read_lines(&out);
    assert_eq!(cells(&lines).len(), 5);
    assert!(cells(&lines).iter().all(|c| arg(c, "country") == "World"));
    assert_eq!(count(&import_report(&o), "read"), 5, "the filter ran in the database: five rows read");
    std::fs::remove_file(&out).unwrap();

    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), CO2_QUERY.into(), "--limit".into(), "2".into()]);
    let (code, o, e) = import(&home, &sqlite_source(&db), &with_out(&args, &out));
    assert_ok(code, &o, &e);
    assert_eq!(cells(&read_lines(&out)).len(), 2);
    assert_eq!(count(&import_report(&o), "read"), 2);
}

#[test]
fn limit_on_a_file_and_where_only_on_a_database() {
    let dir = TempDir::new("ti-file-limit");
    let mut args = trial_flags(CO2);
    args.extend(["--limit".into(), "4".into()]);
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    assert_eq!(cells(&read_lines(&file)).len(), 4);
    assert_eq!(count(&import_report(&out), "read"), 4);
    std::fs::remove_file(&file).unwrap();

    let mut args = trial_flags(CO2);
    args.extend(["--where".into(), "country = 'World'".into()]);
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    assert!(first_line(&err).contains("--where") && first_line(&err).contains("database"), "{err}");
    assert_nothing_written(&file);
}

fn assert_source_unavailable(code: i32, out: &str, err: &str, detail: &str, file: &Path) {
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_SOURCE_UNAVAILABLE") && err.contains(detail), "E_SOURCE_UNAVAILABLE ({detail}): {err}");
    assert!(!out.contains("\"written\""), "never an empty import: {out}");
    assert_nothing_written(file);
}

#[test]
fn a_missing_file_is_source_unavailable_unreadable() {
    let dir = TempDir::new("ti-missing-file");
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let missing = dir.path().join("no-such.csv");
    let (code, o, e) = import(&home, &path_str(&missing), &with_out(&trial_flags(CO2), &out));
    assert_source_unavailable(code, &o, &e, "unreadable", &out);
    let missing_db = sqlite_source(&dir.path().join("no-such.sqlite"));
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), CO2_QUERY.into()]);
    let (code, o, e) = import(&home, &missing_db, &with_out(&args, &out));
    assert_source_unavailable(code, &o, &e, "unreadable", &out);
    assert!(!dir.path().join("no-such.sqlite").exists(), "a read-only open makes no database");
}

#[test]
fn a_refused_connection_is_source_unavailable_refused() {
    let dir = TempDir::new("ti-refused");
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), "SELECT country, year, co2_mt FROM co2_annual".into()]);
    let source = format!("postgres://reader@127.0.0.1:{port}/co2");
    let (code, o, e) = import(&home, &source, &with_out(&args, &out));
    assert_source_unavailable(code, &o, &e, "refused", &out);
}

#[test]
fn a_column_the_description_names_but_the_source_lacks_is_schema() {
    let dir = TempDir::new("ti-schema");
    let mut args = trial_flags(CO2);
    set_flag(&mut args, "--value", "co2:number");
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_source_unavailable(code, &out, &err, "schema", &file);
    assert!(err.contains("co2"), "names the column: {err}");
}

// =====================================================================================================================
// The mapping file (T2) and the flags (T2b)

#[test]
fn the_mapping_file_and_the_flags_give_byte_identical_lines() {
    let dir = TempDir::new("ti-map-flags");
    let home = publisher_home(dir.path());
    let by_flags = dir.path().join("flags.jsonl");
    let by_map = dir.path().join("map.jsonl");
    let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(&trial_flags(CO2), &by_flags));
    assert_ok(code, &o, &e);
    let map_args = vec!["--map".to_string(), path_str(&data("co2-map.json"))];
    let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(&map_args, &by_map));
    assert_ok(code, &o, &e);
    assert_eq!(raw_lines(&by_map), raw_lines(&by_flags), "the same description gives the same lines");
}

#[test]
fn a_flag_overrides_its_mapping_member() {
    let dir = TempDir::new("ti-map-override");
    let args: Vec<String> =
        vec!["--map".into(), path_str(&data("co2-map.json")), "--unit".into(), "kg".into(), "--own".into()];
    let (code, out, err, file) = import_csv(dir.path(), &args);
    assert_ok(code, &out, &err);
    let lines = read_lines(&file);
    let ret = function_lines(&lines)[0].get("signature").and_then(|s| s.get("returns")).unwrap();
    assert_eq!(str_of(ret, "unit"), "kg", "--unit overrides define.signature.returns.unit");
    // --own overrides the mapping's source: the data is the publisher's own.
    assert!(cells(&lines).iter().all(|c| c.get("source").is_none()));
}

#[test]
fn a_mapping_maps_values_reads_date_formats_sets_constants_and_scales() {
    let dir = TempDir::new("ti-map-rates");
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let args = vec!["--map".to_string(), path_str(&data("rates-map.json"))];
    let (code, o, e) = import(&home, &path_str(&data("rates.csv")), &with_out(&args, &out));
    assert_ok(code, &o, &e);
    let lines = read_lines(&out);
    let got: Vec<(String, String, String, String)> =
        cells(&lines).iter().map(|c| (arg(c, "country"), arg(c, "instrument"), arg(c, "date"), value_of(c))).collect();
    let want = [
        ("EA", "main", "2024-09-18", "0.0365"),
        ("EA", "main", "2024-10-23", "0.034"),
        ("GB", "main", "2024-08-01", "0.05"),
        ("GB", "main", "2024-11-07", "0.0475"),
    ];
    let want: Vec<(String, String, String, String)> =
        want.iter().map(|(a, b, c, d)| (a.to_string(), b.to_string(), c.to_string(), d.to_string())).collect();
    assert_eq!(got, want);
    // The date argument is typed `date`.
    let date = cells(&lines)[0].get("cell").and_then(|c| c.get("args")).and_then(|a| a.get("date")).unwrap();
    assert_eq!(scalar(date).0, "date");
    assert!(cells(&lines).iter().all(|c| c.get("source").is_none()), "the mapping says own");
    assert_eq!(count(&import_report(&o), "normalised"), 2, "3.40 and 5.00 were not canonical");
}

#[test]
fn a_mapping_that_misses_or_adds_an_argument_is_refused_before_any_row() {
    let dir = TempDir::new("ti-map-args");
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let text = std::fs::read_to_string(data("rates-map.json")).unwrap();

    let missing = text.replace(r#""instrument": {"const": "main"}"#, r#""unused": {"const": "x"}"#);
    let p = dir.path().join("missing.json");
    // `unused` is no argument, and `instrument` is not mapped: both are named.
    std::fs::write(&p, missing).unwrap();
    let (code, o, e) = import(&home, &path_str(&data("rates.csv")), &with_out(&["--map".into(), path_str(&p)], &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    assert!(e.contains("E_ARG_MISSING") && e.contains("instrument"), "{e}");
    assert!(e.contains("E_ARG_UNKNOWN") && e.contains("unused"), "{e}");
    assert!(!e.contains("row "), "no row was read: {e}");
    assert_nothing_written(&out);
}

const RATES_BAD: &str = "ccy_area,obs_date,rate_pct
Euro area,18/09/2024,3.65
Narnia,23/10/2024,3.40
Euro area,31/02/2024,3.50
United Kingdom,01/08/2024,five
";

#[test]
fn bad_rows_are_named_by_row_and_column_and_nothing_is_written() {
    let dir = TempDir::new("ti-bad-rows");
    let src = write_csv(dir.path(), "bad.csv", RATES_BAD);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let args = vec!["--map".to_string(), path_str(&data("rates-map.json"))];
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&args, &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    // Rows are the file's line numbers (the header is line 1).
    for (row, column) in [("row 3", "ccy_area"), ("row 4", "obs_date"), ("row 5", "rate_pct")] {
        let line = e.lines().find(|l| l.contains(row)).unwrap_or_else(|| panic!("an error for {row}: {e}"));
        assert!(line.contains(column), "{row} names its column {column}: {line}");
    }
    assert!(!e.lines().any(|l| l.contains("row 2")), "row 2 is good: {e}");
    assert_nothing_written(&out);
}

#[test]
fn skip_bad_writes_the_good_rows_and_lists_the_bad_ones() {
    let dir = TempDir::new("ti-skip-bad");
    let src = write_csv(dir.path(), "bad.csv", RATES_BAD);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let args = vec!["--map".to_string(), path_str(&data("rates-map.json")), "--skip-bad".into()];
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&args, &out));
    assert_ok(code, &o, &e);
    assert_eq!(cells(&read_lines(&out)).len(), 1);
    let r = import_report(&o);
    assert_eq!((count(&r, "written"), count(&r, "rejected")), (1, 3));
    let rejects = dir.path().join("lines.jsonl.rejects.jsonl");
    let rejected = read_lines(&rejects);
    let rows: Vec<String> = rejected.iter().map(|v| str_of(v, "row")).collect();
    assert_eq!(rows, ["3", "4", "5"]);
    let columns: Vec<String> = rejected.iter().map(|v| str_of(v, "column")).collect();
    assert_eq!(columns, ["ccy_area", "obs_date", "rate_pct"]);
}

#[test]
fn at_most_ten_bad_rows_are_listed() {
    let dir = TempDir::new("ti-ten-errors");
    let mut csv = String::from("country,year,co2_mt\n");
    for i in 0..12 {
        csv.push_str(&format!("C{i},2000,n/a\n"));
    }
    let src = write_csv(dir.path(), "bad.csv", &csv);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&trial_flags(CO2), &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    let named = e.lines().filter(|l| l.contains("row ") && l.contains("co2_mt")).count();
    assert_eq!(named, 10, "the first ten: {e}");
    assert!(e.contains("row 11") && !e.contains("row 12"), "rows 2 to 11: {e}");
    assert_nothing_written(&out);
}

#[test]
fn two_rows_with_the_same_keys_and_asof_are_an_error_naming_both() {
    let dir = TempDir::new("ti-duplicate");
    let csv = "country,year,co2_mt\nWorld,2000,1\nWorld,2001,2\nWorld,2000,3\n";
    let src = write_csv(dir.path(), "dup.csv", csv);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&trial_flags(CO2), &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    let line = e.lines().find(|l| l.contains("row 4")).unwrap_or_else(|| panic!("names row 4: {e}"));
    assert!(line.contains("row 2"), "and the row it repeats: {line}");
    assert_nothing_written(&out);
}

#[test]
fn an_empty_value_is_skipped_unless_the_mapping_says_error() {
    let dir = TempDir::new("ti-null");
    let src = write_csv(dir.path(), "t.csv", &csv_with("World", "2004", ""));
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&trial_flags(CO2), &out));
    assert_ok(code, &o, &e);
    let r = import_report(&o);
    assert_eq!((count(&r, "written"), count(&r, "skipped")), (ROWS.len() - 1, 1));
    std::fs::remove_file(&out).unwrap();

    let text = std::fs::read_to_string(data("co2-map.json")).unwrap();
    let map = text.replace(r#""value": {"column": "co2_mt"}"#, r#""value": {"column": "co2_mt", "null": "error"}"#);
    let p = dir.path().join("map.json");
    std::fs::write(&p, map).unwrap();
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&["--map".into(), path_str(&p)], &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    assert!(e.contains("row 13") && e.contains("co2_mt"), "{e}");
    assert_nothing_written(&out);
}

// =====================================================================================================================
// The loader: describe and mark (seen in the dry run), load

#[test]
fn a_dry_run_describes_the_source_reads_at_most_100_rows_and_writes_nothing() {
    let dir = TempDir::new("ti-dry-run");
    let mut csv = String::from("country,year,co2_mt\n");
    for i in 0..250 {
        csv.push_str(&format!("C{i},2000,{i}.5\n"));
    }
    let src = write_csv(dir.path(), "big.csv", &csv);
    let home = publisher_home(dir.path());
    let out = out_path(dir.path());
    let mut args = with_out(&trial_flags(CO2), &out);
    args.push("--dry-run".into());
    let (code, o, e) = import(&home, &path_str(&src), &args);
    assert_ok(code, &o, &e);
    let d = describe_of(&o);
    assert_eq!(str_of(&d, "function"), CO2);
    assert_eq!(str_of(&d, "kind"), "changing", "a table's default kind");
    assert_eq!(str_of(&d, "mark"), format!("sha256:{}", sha256_file(&src)), "a file's mark is its SHA-256");
    assert_eq!(strings_of(&d, "pushdown"), ["limit"], "a file pushes down only the limit");
    assert_eq!(strings_of(&d, "columns"), ["country", "year", "co2_mt"]);
    assert!(d.get("signature").and_then(|s| s.get("returns")).is_some(), "{}", jcs(&d));
    let r = import_report(&o);
    assert_eq!(count(&r, "read"), 100);
    assert_eq!(count(&r, "written"), 0, "a dry run keeps nothing");
    // The lines it would write are printed: the function, the catalogue line and 100 cells.
    let printed = o.lines().filter(|l| l.starts_with("{\"asof\"")).count();
    assert_eq!(printed, 100);
    assert_nothing_written(&out);
}

#[test]
fn the_mark_of_a_file_is_the_same_twice_and_changes_with_the_file() {
    let dir = TempDir::new("ti-mark-file");
    let src = write_csv(dir.path(), "t.csv", &csv_with("World", "2004", "28609.527"));
    let home = publisher_home(dir.path());
    let mut args = trial_flags(CO2);
    args.push("--dry-run".into());
    let mark = |home: &Path| {
        let (code, o, e) = import(home, &path_str(&src), &args);
        assert_ok(code, &o, &e);
        str_of(&describe_of(&o), "mark")
    };
    let first = mark(&home);
    assert_eq!(mark(&home), first, "no change, no change of mark");
    std::fs::write(&src, csv_with("World", "2004", "28609.6")).unwrap();
    let second = mark(&home);
    assert_ne!(second, first, "a change of the file changes the mark");
    assert_eq!(second, format!("sha256:{}", sha256_file(&src)));
}

#[test]
fn the_mark_of_a_query_changes_with_the_table_and_sql_pushes_down_where() {
    let dir = TempDir::new("ti-mark-sql");
    let db = co2_sqlite(dir.path());
    let home = publisher_home(dir.path());
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), CO2_QUERY.into(), "--dry-run".into()]);
    let describe = || {
        let (code, o, e) = import(&home, &sqlite_source(&db), &args);
        assert_ok(code, &o, &e);
        describe_of(&o)
    };
    let d = describe();
    let push = strings_of(&d, "pushdown");
    assert!(push.contains(&"where".to_string()) && push.contains(&"limit".to_string()), "{push:?}");
    let first = str_of(&d, "mark");
    assert_eq!(str_of(&describe(), "mark"), first, "the same twice");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute("UPDATE co2_annual SET co2_mt = 466.3 WHERE country = 'South Africa' AND year = 2024", []).unwrap();
    drop(c);
    assert_ne!(str_of(&describe(), "mark"), first, "a changed row changes the mark");
}

#[test]
fn import_table_help_lists_the_flags() {
    let dir = TempDir::new("ti-help");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["import-table", "--help"]);
    assert_eq!(code, 0, "import-table --help answers\nstdout: {out}\nstderr: {err}");
    for flag in [
        "--own",
        "--relayed-from",
        "--map",
        "--function",
        "--key",
        "--value",
        "--unit",
        "--licence",
        "--summary",
        "--attribution",
        "--description",
        "--asof",
        "--bound",
        "--out",
        "--publish",
        "--to-folder",
        "--dry-run",
    ] {
        assert!(out.contains(flag), "the help lists {flag}: {out}");
    }
}

// =====================================================================================================================
// Keep: --publish (the local store) and --to-folder (the files route); receipts signed at once

fn local_args(own: bool) -> Vec<String> {
    let mut args = trial_flags_now(CO2_LOCAL);
    if own {
        let at = args.iter().position(|a| a == "--relayed-from").unwrap();
        args.drain(at..at + 5);
        args.push("--own".into());
    }
    args.push("--publish".into());
    args
}

fn local_get(home: &Path, country: &str, year: &str) -> (i32, Value, String) {
    let call = format!(r#"{CO2_LOCAL}(country: "{country}", year: {year})"#);
    let (code, out, err) = dm(home, &["get", &call]);
    (code, if out.trim().is_empty() { Value::Null } else { envelope(&out) }, err)
}

#[test]
fn publish_then_get_gives_the_rows_value_with_its_licence_summary_unit_and_source() {
    let dir = TempDir::new("ti-publish-get");
    let home = publisher_home(dir.path());
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &local_args(false));
    assert_ok(code, &out, &err);
    let r = import_report(&out);
    assert_eq!(count(&r, "written"), ROWS.len());
    let (code, env, err) = local_get(&home, "South Africa", "2024");
    assert_eq!(code, 0, "{err}");
    assert_eq!(str_of(&env, "outcome"), "ok");
    assert_eq!(str_of(&env, "trust"), "relayed", "the trial's data is another body's: relayed");
    let receipt = env.get("receipt").unwrap();
    assert_eq!(scalar(receipt).1, "466.27");
    assert_eq!(str_of(receipt, "licence"), "CC-BY-4.0");
    assert_eq!(str_of(receipt, "summary"), trial_summary());
    let source = receipt.get("source").unwrap_or_else(|| panic!("a source: {}", jcs(receipt)));
    assert_eq!((str_of(source, "name"), str_of(source, "url")), (SOURCE_NAME.to_string(), SOURCE_URL.to_string()));
    assert!(receipt.get("sig").is_some(), "signed at once");
    // The unit is the function's (7.1): describe gives it.
    let (code, out, err) = dm(&home, &["describe", CO2_LOCAL_FULL]);
    assert_eq!(code, 0, "{out}\n{err}");
    let d = json::parse(out.lines().next().unwrap().as_bytes()).unwrap();
    assert_eq!(str_of(d.get("returns").unwrap(), "unit"), TRIAL_UNIT, "{out}");
}

#[test]
fn publish_of_own_data_is_primary() {
    let dir = TempDir::new("ti-publish-own");
    let home = publisher_home(dir.path());
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &local_args(true));
    assert_ok(code, &out, &err);
    let (code, env, err) = local_get(&home, "World", "2000");
    assert_eq!(code, 0, "{err}");
    assert_eq!(str_of(&env, "trust"), "primary");
    let receipt = env.get("receipt").unwrap();
    assert!(receipt.get("source").is_none(), "{}", jcs(receipt));
    assert_eq!(scalar(receipt).1, "25507.824");
}

#[test]
fn publish_twice_writes_nothing_the_second_time_and_one_change_writes_one_version() {
    let dir = TempDir::new("ti-publish-rerun");
    let home = publisher_home(dir.path());
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &local_args(false));
    assert_ok(code, &out, &err);
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &local_args(false));
    assert_ok(code, &out, &err);
    let r = import_report(&out);
    assert_eq!((count(&r, "written"), count(&r, "unchanged")), (0, ROWS.len()), "an unchanged value is no version");

    let src = write_csv(dir.path(), "changed.csv", &csv_with("South Africa", "2024", "466.3"));
    let (code, out, err) = import(&home, &path_str(&src), &local_args(false));
    assert_ok(code, &out, &err);
    let r = import_report(&out);
    assert_eq!((count(&r, "written"), count(&r, "unchanged")), (1, ROWS.len() - 1));
    let (_, env, err) = local_get(&home, "South Africa", "2024");
    assert_eq!(scalar(env.get("receipt").unwrap_or_else(|| panic!("{err}"))).1, "466.3");
}

#[test]
fn publish_to_a_name_bound_to_another_signature_is_refused_and_writes_nothing() {
    let dir = TempDir::new("ti-publish-signature");
    let home = publisher_home(dir.path());
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &local_args(false));
    assert_ok(code, &out, &err);
    let src = write_csv(dir.path(), "changed.csv", &csv_with("World", "2000", "1"));
    let mut args = local_args(false);
    set_flag(&mut args, "--unit", "kg");
    let (code, out, err) = import(&home, &path_str(&src), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(CO2_LOCAL_FULL) && err.contains("signature"), "it never rebinds unasked: {err}");
    let (_, env, _) = local_get(&home, "World", "2000");
    assert_eq!(scalar(env.get("receipt").unwrap()).1, "25507.824", "nothing written");
}

#[test]
fn publish_with_an_asof_before_now_is_refused_by_the_local_stores_rule() {
    // The local store takes no binding that starts before its clock (rule A); the history import of the page's step 7
    // is for a folder.
    let dir = TempDir::new("ti-publish-history");
    let home = publisher_home(dir.path());
    let mut args = trial_flags(CO2_LOCAL);
    args.push("--publish".into());
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(T0), "{err}");
    let (code, _, _) = local_get(&home, "World", "2000");
    assert_ne!(code, 0, "nothing written");
}

fn folder_args(folder: &Path, key: &Path) -> Vec<String> {
    let mut args = trial_flags(CO2);
    args.extend(["--to-folder".into(), path_str(folder), "--signing-key".into(), path_str(key)]);
    args
}

#[test]
fn to_folder_writes_signed_relayed_receipts_a_reader_verifies() {
    let dir = TempDir::new("ti-folder");
    let home = publisher_home(dir.path());
    let folder = dir.path().join("site");
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &folder_args(&folder, &key));
    assert_ok(code, &out, &err);
    let r = import_report(&out);
    assert_eq!(count(&r, "written"), ROWS.len());
    assert!(folder.join(".well-known/datumesh.json").exists());
    let receipts = std::fs::read_dir(folder.join("receipts")).unwrap().count();
    assert_eq!(receipts, ROWS.len(), "one signed receipt per row");
    assert!(!snapshot(&folder).keys().any(|p| p.ends_with(".key")), "no key in the folder");
    let catalog = std::fs::read_to_string(folder.join("catalog.json")).unwrap();
    assert!(catalog.contains(CO2) && catalog.contains(LABEL), "the catalogue line reached the folder: {catalog}");

    let server = StaticServer::start(&folder);
    let reader = reader_home(dir.path(), "reader", &server.origin());
    let call = format!(r#"{CO2}(country: "South Africa", year: 2024)"#);
    let (code, out, err) = dm(&reader, &["get", &call]);
    assert_eq!(code, 0, "read back\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    assert_eq!(str_of(&env, "trust"), "relayed");
    let receipt = env.get("receipt").unwrap();
    assert_eq!(scalar(receipt).1, "466.27");
    assert_eq!(str_of(receipt.get("source").unwrap(), "name"), SOURCE_NAME);
    assert_eq!((str_of(receipt, "tx"), str_of(receipt, "asof")), (T0.to_string(), T0.to_string()));
}

#[test]
fn to_folder_twice_writes_nothing_the_second_time_and_a_change_writes_one_version() {
    let dir = TempDir::new("ti-folder-rerun");
    let home = publisher_home(dir.path());
    let folder = dir.path().join("site");
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &folder_args(&folder, &key));
    assert_ok(code, &out, &err);
    let before = snapshot(&folder);
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &folder_args(&folder, &key));
    assert_ok(code, &out, &err);
    let r = import_report(&out);
    assert_eq!((count(&r, "written"), count(&r, "unchanged")), (0, ROWS.len()));
    assert!(snapshot(&folder) == before, "the folder is unchanged");

    // A correction, recorded a day later.
    let src = write_csv(dir.path(), "changed.csv", &csv_with("South Africa", "2024", "466.3"));
    let mut args = folder_args(&folder, &key);
    set_flag(&mut args, "--asof", "2026-11-29T00:00:00.000000Z");
    let (code, out, err) = import(&home, &path_str(&src), &args);
    assert_ok(code, &out, &err);
    let r = import_report(&out);
    assert_eq!((count(&r, "written"), count(&r, "unchanged")), (1, ROWS.len() - 1));
    let receipts = std::fs::read_dir(folder.join("receipts")).unwrap().count();
    assert_eq!(receipts, ROWS.len() + 1, "one new version");
}
