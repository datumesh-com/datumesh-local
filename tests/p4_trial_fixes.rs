//! The fixes the publishing trial P3 asked for (experiments P3/REPORT-P3.md; the owner's items 5 to 11 of 6 Dec;
//! /root/datumesh-libs/CONTRACT-p4-trial-fixes.md). Written before the implementation: every test here fails today,
//! for the reason its item names.
//!
//! * Item 5, the page `docs/publish-to-folder.md`: it leads with `import-table` (CSV and SQLite, `--own` and
//!   `--relayed-from`), lists every argument type with a year and a month, its publish-lines example carries no `tx`
//!   and no `asof` (they default to now), and it says where the key lives and how to check the folder. The page's
//!   `import-table` examples are run here against fixture files made from their own flags, and their folders checked.
//! * Item 6, hints: the `E_CANON_NUMBER` hint names `import-table` with a one-line example; every `datumesh <word>` in
//!   the source's strings names a command the dispatcher takes.
//! * Item 7, `datumesh --help` lists `import-table` as the way to publish a table.
//! * Item 8, a `--key <arg>=<column>` with no type: inferred from the column (month, date, year, integer, string, in
//!   that order; every value must match) and said on stderr, one line per key.
//! * Item 9, `publish --to-folder` refuses (`E_ORIGIN_UNDECLARED`) unless `--own` is given or every cell line carries a
//!   `source`.
//! * Item 10, after writing a folder, both commands check it and say how many receipts verify; `datumesh check-folder
//!   <dir> [--host <domain>]` checks a folder on disk without serving it.
//! * Item 11, a key file inside the folder is refused with `E_KEY_IN_FOLDER`, in both commands.
//! * Publish lines with no `tx` take now, and with no `asof` take their `tx` (item 5's "they default to now").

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
use files_host::{
    cell_line, dm, first_tx, function_line, number, publisher_home, rate_args, snapshot, write_fixed_key, write_lines,
    FILES_HOST, RATE, RATE_SIG,
};
use table_import::{
    co2_sqlite, data, function_lines, now_instant, path_str, read_lines, sqlite_source, trial_flags, CO2, CO2_QUERY,
    ROWS, SOURCE_NAME, SOURCE_URL,
};

const PAGE: &str = "docs/publish-to-folder.md";
const SOURCE: &str =
    r#"{"name": "ecb.europa.eu", "retrieved": "2026-10-01T16:00:00.000000Z", "url": "https://www.ecb.europa.eu/"}"#;

fn sv(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn run(home: &Path, args: &[String]) -> (i32, String, String) {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    dm(home, &a)
}

/// The receipts of a folder, parsed, by their file name.
fn receipts(folder: &Path) -> BTreeMap<String, Value> {
    snapshot(folder)
        .into_iter()
        .filter(|(k, _)| k.starts_with("receipts/") && k.ends_with(".json"))
        .map(|(k, v)| (k, json::parse(&v).unwrap()))
        .collect()
}

/// The `checked <folder>: <n> of <m> receipts verify against its key document` line of stderr: (n, m).
fn checked(err: &str) -> (usize, usize) {
    let line = err
        .lines()
        .find(|l| l.starts_with("checked ") && l.ends_with(" receipts verify against its key document"))
        .unwrap_or_else(|| panic!("a `checked <folder>: <n> of <m> receipts verify ...` line on stderr:\n{err}"));
    let counts = line.rsplit(": ").next().unwrap();
    let w: Vec<&str> = counts.split(' ').collect();
    assert_eq!(w[1], "of", "{line}");
    (w[0].parse().unwrap(), w[2].parse().unwrap())
}

fn rate_cell(i: usize) -> String {
    let d = files_host::day(i);
    cell_line(RATE, &rate_args("EUR", "USD", &d), &number(&format!("1.16{i}")), &first_tx(&d), &first_tx(&d))
}

/// A cell line with a relay `source` (the form `import-table --relayed-from` writes).
fn with_source(line: &str) -> String {
    format!(r#"{{"source": {SOURCE}, {}"#, &line[1..])
}

/// `publish --to-folder <site> --host example.org --key <dir>/example.org.key [extra...] <lines>`.
fn publish_folder(dir: &Path, lines: &[String], extra: &[&str]) -> (i32, String, String, PathBuf, PathBuf) {
    let home = publisher_home(dir);
    let key = dir.join("example.org.key");
    if !key.exists() {
        write_fixed_key(&key);
    }
    let input = write_lines(dir, "lines.jsonl", lines);
    let site = dir.join("site");
    let mut args = sv(&["publish", "--to-folder", &path_str(&site), "--host", FILES_HOST, "--key", &path_str(&key)]);
    args.extend(extra.iter().map(|a| a.to_string()));
    args.push(path_str(&input));
    let (code, out, err) = run(&home, &args);
    (code, out, err, site, home)
}

// =====================================================================================================================
// Item 9: publish --to-folder refuses unless --own is given or every cell line carries a source

#[test]
fn p4_09_publish_to_folder_without_own_or_source_is_refused_and_nothing_is_written() {
    let dir = TempDir::new("p4-09-refused");
    let lines = vec![function_line(RATE, RATE_SIG), rate_cell(0), rate_cell(1)];
    let (code, out, err, site, _) = publish_folder(dir.path(), &lines, &[]);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_ORIGIN_UNDECLARED"), "names the code: {err}");
    assert!(err.contains("2 of 2 cell lines carry no source"), "counts the lines: {err}");
    assert!(err.contains("--own") && err.contains("\"source\""), "names both ways out: {err}");
    assert!(out.trim().is_empty(), "no report: {out}");
    assert!(snapshot(&site).is_empty(), "nothing written");
}

#[test]
fn p4_09_some_lines_without_a_source_and_no_own_are_refused() {
    let dir = TempDir::new("p4-09-mixed");
    let lines = vec![function_line(RATE, RATE_SIG), with_source(&rate_cell(0)), rate_cell(1)];
    let (code, out, err, site, _) = publish_folder(dir.path(), &lines, &[]);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_ORIGIN_UNDECLARED") && err.contains("1 of 2 cell lines carry no source"), "{err}");
    assert!(snapshot(&site).is_empty(), "nothing written");
}

#[test]
fn p4_09_the_refusal_comes_before_a_key_is_made() {
    let dir = TempDir::new("p4-09-no-key");
    let home = publisher_home(dir.path());
    let input = write_lines(dir.path(), "lines.jsonl", &[function_line(RATE, RATE_SIG), rate_cell(0)]);
    let site = dir.path().join("site");
    let (code, out, err) =
        run(&home, &sv(&["publish", "--to-folder", &path_str(&site), "--host", FILES_HOST, &path_str(&input)]));
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_ORIGIN_UNDECLARED"), "{err}");
    assert!(!home.join("keys/example.org.key").exists(), "no key is made");
}

#[test]
fn p4_09_with_own_the_lines_publish() {
    let dir = TempDir::new("p4-09-own");
    let lines = vec![function_line(RATE, RATE_SIG), rate_cell(0), rate_cell(1)];
    let (code, out, err, site, _) = publish_folder(dir.path(), &lines, &["--own"]);
    assert_eq!(code, 0, "--own: the publisher's own\nstdout: {out}\nstderr: {err}");
    let rs = receipts(&site);
    assert_eq!(rs.len(), 2, "{rs:?}");
    assert!(rs.values().all(|r| r.get("source").is_none()), "own cells carry no source");
}

#[test]
fn p4_09_every_cell_line_with_a_source_publishes_without_own_and_keeps_the_source() {
    let dir = TempDir::new("p4-09-relayed");
    let lines = vec![function_line(RATE, RATE_SIG), with_source(&rate_cell(0)), with_source(&rate_cell(1))];
    let (code, out, err, site, _) = publish_folder(dir.path(), &lines, &[]);
    assert_eq!(code, 0, "every cell is relayed\nstdout: {out}\nstderr: {err}");
    let rs = receipts(&site);
    assert_eq!(rs.len(), 2);
    for r in rs.values() {
        let s = r.get("source").expect("the receipt keeps the source");
        assert_eq!(s.get("name").and_then(Value::as_str), Some("ecb.europa.eu"));
        assert_eq!(s.get("url").and_then(Value::as_str), Some("https://www.ecb.europa.eu/"));
    }
}

#[test]
fn p4_09_lines_with_no_cells_need_no_own() {
    let dir = TempDir::new("p4-09-no-cells");
    let (code, out, err, _, _) = publish_folder(dir.path(), &[function_line(RATE, RATE_SIG)], &[]);
    assert_eq!(code, 0, "no cell line, nothing to source\nstdout: {out}\nstderr: {err}");
}

#[test]
fn p4_09_publish_help_and_usage_name_own() {
    let dir = TempDir::new("p4-09-help");
    let home = publisher_home(dir.path());
    let (code, out, _) = run(&home, &sv(&["publish", "--help"]));
    assert_eq!(code, 0);
    assert!(out.lines().any(|l| l.contains("--to-folder") && l.contains("--own")), "publish --help: {out}");
    let (_, help, _) = run(&home, &sv(&["--help"]));
    assert!(help.lines().any(|l| l.contains("publish --to-folder") && l.contains("--own")), "--help: {help}");
}

// =====================================================================================================================
// Item 11: a key inside the folder is refused, E_KEY_IN_FOLDER, in both commands

#[test]
fn p4_11_publish_with_a_key_inside_the_folder_names_e_key_in_folder() {
    let dir = TempDir::new("p4-11-publish");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    let key = site.join("example.org.key");
    std::fs::create_dir_all(&site).unwrap();
    write_fixed_key(&key);
    let input = write_lines(dir.path(), "lines.jsonl", &[function_line(RATE, RATE_SIG), rate_cell(0)]);
    let args = sv(&[
        "publish",
        "--to-folder",
        &path_str(&site),
        "--host",
        FILES_HOST,
        "--key",
        &path_str(&key),
        "--own",
        &path_str(&input),
    ]);
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_KEY_IN_FOLDER") && err.contains("would be published"), "{err}");
    assert_eq!(snapshot(&site).into_keys().collect::<Vec<_>>(), vec!["example.org.key".to_string()], "nothing written");
}

#[test]
fn p4_11_import_table_with_a_signing_key_inside_the_folder_names_e_key_in_folder() {
    let dir = TempDir::new("p4-11-import");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    let key = site.join("keys/example.org.key");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    write_fixed_key(&key);
    let mut args = sv(&["import-table", &path_str(&data("co2.csv"))]);
    args.extend(trial_flags(CO2));
    args.extend(sv(&["--to-folder", &path_str(&site), "--signing-key", &path_str(&key)]));
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_KEY_IN_FOLDER") && err.contains("would be published"), "{err}");
    assert_eq!(snapshot(&site).into_keys().collect::<Vec<_>>(), vec!["keys/example.org.key".to_string()]);
}

#[test]
fn p4_11_import_table_with_the_homes_key_inside_the_folder_names_e_key_in_folder() {
    let dir = TempDir::new("p4-11-import-home");
    let site = dir.path().join("site");
    let home = site.join("home");
    datumesh_local::Config::in_dir(&home).unwrap();
    let mut args = sv(&["import-table", &path_str(&data("co2.csv"))]);
    args.extend(trial_flags(CO2));
    args.extend(sv(&["--to-folder", &path_str(&site)]));
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_KEY_IN_FOLDER"), "{err}");
    assert!(!home.join("keys/example.org.key").exists(), "no key is made");
    assert!(!snapshot(&site).keys().any(|k| k.starts_with("receipts/")), "nothing published");
}

// =====================================================================================================================
// Item 10: the folder checked after writing; check-folder reads a folder from disk

#[test]
fn p4_10_publish_to_folder_says_how_many_receipts_verify_counting_the_whole_folder() {
    let dir = TempDir::new("p4-10-publish");
    let lines = vec![function_line(RATE, RATE_SIG), rate_cell(0), rate_cell(1)];
    let (code, out, err, site, home) = publish_folder(dir.path(), &lines, &["--own"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(checked(&err), (2, 2), "{err}");
    assert!(err.contains(&format!("checked {}: ", path_str(&site))), "names the folder: {err}");
    // A second run counts every receipt of the folder, not only its own.
    let input = write_lines(dir.path(), "more.jsonl", &[rate_cell(2)]);
    let key = dir.path().join("example.org.key");
    let args = sv(&[
        "publish",
        "--to-folder",
        &path_str(&site),
        "--host",
        FILES_HOST,
        "--key",
        &path_str(&key),
        "--own",
        &path_str(&input),
    ]);
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(checked(&err), (3, 3), "{err}");
    assert_eq!(receipts(&site).len(), 3);
}

#[test]
fn p4_10_import_table_to_folder_says_how_many_receipts_verify() {
    let dir = TempDir::new("p4-10-import");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    let mut args = sv(&["import-table", &path_str(&data("co2.csv"))]);
    args.extend(trial_flags(CO2));
    args.extend(sv(&["--to-folder", &path_str(&site)]));
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(checked(&err), (ROWS.len(), ROWS.len()), "{err}");
}

fn check_folder(home: &Path, site: &Path, host: Option<&str>) -> (i32, String, String) {
    let mut args = sv(&["check-folder", &path_str(site)]);
    if let Some(h) = host {
        args.extend(sv(&["--host", h]));
    }
    run(home, &args)
}

#[test]
fn p4_10_check_folder_verifies_a_folder_on_disk_without_serving_it() {
    let dir = TempDir::new("p4-10-check");
    let lines = vec![function_line(RATE, RATE_SIG), rate_cell(0), rate_cell(1), rate_cell(2)];
    let (code, _, err, site, _) = publish_folder(dir.path(), &lines, &["--own"]);
    assert_eq!(code, 0, "{err}");
    // A fresh home: the check needs nothing but the folder.
    let reader = publisher_home(&dir.path().join("reader"));
    for host in [Some(FILES_HOST), None] {
        let (code, out, err) = check_folder(&reader, &site, host);
        assert_eq!(code, 0, "check-folder (host {host:?})\nstdout: {out}\nstderr: {err}");
        let r = json::parse(out.trim().as_bytes()).unwrap_or_else(|e| panic!("one JSON line: {e}: {out}"));
        assert_eq!(r.get("receipts").and_then(Value::as_str), Some("3"), "{out}");
        assert_eq!(r.get("verified").and_then(Value::as_str), Some("3"), "{out}");
        assert_eq!(r.get("descriptors").and_then(Value::as_str), Some("1"), "{out}");
        assert_eq!(r.get("host").and_then(Value::as_str), Some(FILES_HOST), "{out}");
        assert_eq!(r.get("folder").and_then(Value::as_str), Some(path_str(&site).as_str()), "{out}");
        assert_eq!(checked(&err), (3, 3), "{err}");
    }
}

#[test]
fn p4_10_check_folder_finds_a_tampered_receipt() {
    let dir = TempDir::new("p4-10-tampered");
    let lines = vec![function_line(RATE, RATE_SIG), rate_cell(0), rate_cell(1), rate_cell(2)];
    let (code, _, err, site, home) = publish_folder(dir.path(), &lines, &["--own"]);
    assert_eq!(code, 0, "{err}");
    let (name, _) = receipts(&site).into_iter().next().unwrap();
    let path = site.join(&name);
    let text = std::fs::read_to_string(&path).unwrap().replacen("Synthetic", "Synthetiq", 1);
    std::fs::write(&path, text).unwrap();
    let (code, out, err) = check_folder(&home, &site, Some(FILES_HOST));
    assert_eq!(code, 1, "a receipt fails\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(&name), "names the receipt: {err}");
    assert!(err.contains("E_"), "with its code: {err}");
    assert_eq!(checked(&err), (2, 3), "checks every receipt and counts: {err}");
}

#[test]
fn p4_10_check_folder_is_in_the_usage() {
    let dir = TempDir::new("p4-10-usage");
    let home = publisher_home(dir.path());
    let (_, help, _) = run(&home, &sv(&["--help"]));
    let first = help.lines().next().unwrap_or_default();
    assert!(first.contains("|check-folder|") || first.contains("|check-folder>"), "listed: {first}");
    assert!(help.lines().any(|l| l.starts_with("  check-folder <dir>")), "described: {help}");
}

// =====================================================================================================================
// Publish lines with no tx and no asof: they default to now (item 5)

fn cell_without_times(i: usize, keep_tx: Option<&str>) -> String {
    let d = files_host::day(i);
    let tx = keep_tx.map(|t| format!(r#", "tx": "{t}""#)).unwrap_or_default();
    format!(
        r#"{{"cell": {{"args": {}, "fn": "{RATE}"}}, "licence": "CC-BY-4.0", "summary": "Synthetic test data.", "value": {}{tx}}}"#,
        rate_args("EUR", "USD", &d),
        number("1.2")
    )
}

#[test]
fn p4_05_publish_lines_without_tx_and_asof_take_now() {
    let dir = TempDir::new("p4-05-now");
    let lines = vec![function_line(RATE, RATE_SIG), cell_without_times(0, None), cell_without_times(1, None)];
    let before = now_instant();
    let (code, out, err, site, _) = publish_folder(dir.path(), &lines, &["--own"]);
    let after = now_instant();
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let rs = receipts(&site);
    assert_eq!(rs.len(), 2);
    for r in rs.values() {
        let (tx, asof) = (r.get("tx").and_then(Value::as_str).unwrap(), r.get("asof").and_then(Value::as_str).unwrap());
        assert_eq!(tx, asof, "asof = tx");
        assert!(before.as_str() <= tx && tx <= after.as_str(), "tx {tx} is the run's now ({before} .. {after})");
    }
}

#[test]
fn p4_05_a_line_with_tx_and_no_asof_takes_asof_equal_to_tx() {
    let dir = TempDir::new("p4-05-tx-only");
    let tx = first_tx(&files_host::day(0));
    let lines = vec![function_line(RATE, RATE_SIG), cell_without_times(0, Some(&tx))];
    let (code, out, err, site, _) = publish_folder(dir.path(), &lines, &["--own"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let rs = receipts(&site);
    let r = rs.values().next().unwrap();
    assert_eq!(r.get("tx").and_then(Value::as_str), Some(tx.as_str()));
    assert_eq!(r.get("asof").and_then(Value::as_str), Some(tx.as_str()), "asof defaults to tx");
}

// =====================================================================================================================
// Item 6: hints name commands that exist; E_CANON_NUMBER names import-table

/// The commands in the first usage line's `<a|b|...>` list (as tests/local_053_usage.rs reads it).
fn listed() -> Vec<String> {
    let dir = TempDir::new("p4-06-usage");
    let home = publisher_home(dir.path());
    let (code, help, err) = run(&home, &sv(&["--help"]));
    assert_eq!(code, 0, "{err}");
    let first = help.lines().next().unwrap_or_default().to_string();
    let open = first
        .match_indices('<')
        .map(|(i, _)| i)
        .find(|&i| first[i..].split('>').next().is_some_and(|x| x.contains('|')))
        .expect("a <a|b|...> list of commands");
    let end = first[open..].find('>').unwrap() + open;
    first[open + 1..end].split('|').map(str::to_string).collect()
}

/// The commands `run` dispatches: `        "<name>" => {` arms and `if cmd == "<name>"` of src/cli.rs.
fn dispatched() -> Vec<String> {
    let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli.rs")).unwrap();
    let mut out = Vec::new();
    for line in src.lines() {
        if let Some((name, tail)) = line.strip_prefix("        \"").and_then(|r| r.split_once('"')) {
            if (tail == " => {" || tail.starts_with(" if "))
                && name.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')
            {
                out.push(name.to_string());
            }
        }
        if let Some((name, _)) = line.trim().strip_prefix("if cmd == \"").and_then(|r| r.split_once('"')) {
            out.push(name.to_string());
        }
    }
    out
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every `datumesh <word>` in the source's code lines (comments left out): (file:line, word, the line).
fn named_commands() -> Vec<(String, String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rs_files(&root.join("src"), &mut files);
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for (at, _) in line.match_indices("datumesh ") {
                let before = line[..at].chars().last();
                if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/') {
                    continue;
                }
                let word: String = line[at + 9..].chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
                if !word.is_empty() {
                    let place = format!("{}:{}", f.strip_prefix(root).unwrap().display(), n + 1);
                    out.push((place, word, line.to_string()));
                }
            }
        }
    }
    out
}

#[test]
fn p4_06_every_command_a_hint_or_help_names_exists() {
    let (listed, dispatched) = (listed(), dispatched());
    let named = named_commands();
    assert!(named.iter().any(|(_, w, _)| w == "publish"), "the scan reads the source: {named:?}");
    for (place, word, line) in &named {
        assert!(
            listed.contains(word) && dispatched.contains(word),
            "{place}: `datumesh {word}` is not a command (usage {listed:?}, dispatched {dispatched:?}): {line}"
        );
        // `import` is the command that imports receipts: a text about tables names `import-table`.
        if word == "import" {
            assert!(!line.contains("table"), "{place}: a table's import is `datumesh import-table`: {line}");
        }
    }
}

fn assert_names_import_table(hint: &str) {
    assert!(hint.contains("the canonical spelling is \"12\""), "{hint}");
    assert!(!hint.contains("`datumesh import`") && !hint.contains("datumesh import "), "not `datumesh import`: {hint}");
    let example = hint
        .lines()
        .find(|l| l.contains("datumesh import-table "))
        .unwrap_or_else(|| panic!("an import-table example: {hint}"));
    assert!(example.contains("--to-folder"), "the example writes a folder, on one line: {example}");
    assert!(example.contains("--own") || example.contains("--relayed-from"), "and says whose data: {example}");
}

#[test]
fn p4_06_the_canon_number_hint_names_import_table_with_an_example() {
    let dir = TempDir::new("p4-06-number");
    let d = files_host::day(0);
    let bad = cell_line(
        RATE,
        &rate_args("EUR", "USD", &d),
        r#"{"type": "number", "value": "12.0"}"#,
        &first_tx(&d),
        &first_tx(&d),
    );
    let (code, out, err, _, _) = publish_folder(dir.path(), &[function_line(RATE, RATE_SIG), bad], &["--own"]);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_CANON_NUMBER"), "{err}");
    assert_names_import_table(&err);
}

// =====================================================================================================================
// Item 7: the top-level help lists import-table as the way to publish a table

#[test]
fn p4_07_help_lists_import_table_as_the_way_to_publish_a_table() {
    let dir = TempDir::new("p4-07-help");
    let home = publisher_home(dir.path());
    let (code, help, _) = run(&home, &sv(&["--help"]));
    assert_eq!(code, 0);
    let lines: Vec<&str> = help.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("  import-table "))
        .unwrap_or_else(|| panic!("a line `  import-table ...`: {help}"));
    let line = lines[at];
    for want in ["--own", "--relayed-from", "--key", "--to-folder", "publish a table"] {
        assert!(line.contains(want), "the import-table line says {want:?}: {line}");
    }
    let publish = lines.iter().position(|l| l.starts_with("  publish ")).unwrap();
    assert!(at < publish, "import-table comes before the publish forms: {help}");
}

// =====================================================================================================================
// Item 8: a --key with no type is inferred, and said

const INFER_FN: &str = "example.org/p4/infer";

/// Imports `csv` (its last column `v`, numbers) with `keys`, to publish lines; the function line's argument types.
fn import_inferred(name: &str, csv: &str, keys: &[&str]) -> (i32, String, BTreeMap<String, String>) {
    let dir = TempDir::new(name);
    let home = publisher_home(dir.path());
    let src = dir.path().join("t.csv");
    std::fs::write(&src, csv).unwrap();
    let out_file = dir.path().join("lines.jsonl");
    let mut args = sv(&["import-table", &path_str(&src), "--own", "--function", INFER_FN]);
    for k in keys {
        args.extend(sv(&["--key", k]));
    }
    args.extend(sv(&[
        "--value",
        "v:number",
        "--unit",
        "Mt",
        "--licence",
        "CC-BY-4.0",
        "--summary",
        "Synthetic test data.",
        "--out",
        &path_str(&out_file),
    ]));
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "imported\nstdout: {out}\nstderr: {err}");
    let lines = read_lines(&out_file);
    let f = function_lines(&lines);
    let sig_args = f[0].get("signature").and_then(|s| s.get("args")).and_then(Value::as_object).unwrap().to_vec();
    let types = sig_args
        .iter()
        .map(|(k, v)| (k.clone(), v.get("type").and_then(Value::as_str).unwrap_or_default().to_string()))
        .collect();
    (code, err, types)
}

fn inferred_line(arg: &str, column: &str, ty: &str, reason: &str) -> String {
    format!("import-table: --key {arg}={column} has no type: inferred {ty} ({reason}); write --key {arg}={column}:{ty} to set it")
}

const R_MONTH: &str = "every value is YYYY-MM";
const R_DATE: &str = "every value is YYYY-MM-DD";
const R_YEAR: &str = "every value is four digits and the column is named for a year";
const R_INT: &str = "every value is a whole number";
const R_STRING: &str = "not every value is a month, a date, a year or a whole number";

fn inference_lines(err: &str) -> Vec<&str> {
    err.lines().filter(|l| l.starts_with("import-table: --key ") && l.contains(" has no type: inferred ")).collect()
}

#[test]
fn p4_08_explicit_types_are_used_as_given_and_nothing_is_inferred() {
    let csv = "region,month,v\nnorth,2024-01,1.5\nsouth,2024-02,2.5\n";
    let (_, err, types) = import_inferred("p4-08-explicit", csv, &["region=region:string", "month=month:month"]);
    assert_eq!(types.get("month").map(String::as_str), Some("month"));
    assert!(inference_lines(&err).is_empty(), "no inference line: {err}");
}

#[test]
fn p4_08_month_date_and_string_are_inferred_and_said_one_line_per_key() {
    let csv = "region,month,day,v\nnorth,2024-01,2024-01-05,1.5\nsouth,2024-12,2024-02-29,2.5\n";
    let (_, err, types) = import_inferred("p4-08-mds", csv, &["region=region", "period=month", "on=day"]);
    assert_eq!(types.get("period").map(String::as_str), Some("month"), "{types:?}");
    assert_eq!(types.get("on").map(String::as_str), Some("date"), "{types:?}");
    assert_eq!(types.get("region").map(String::as_str), Some("string"), "{types:?}");
    let said = inference_lines(&err);
    assert_eq!(said.len(), 3, "one line per untyped key: {err}");
    assert!(said.contains(&inferred_line("period", "month", "month", R_MONTH).as_str()), "{err}");
    assert!(said.contains(&inferred_line("on", "day", "date", R_DATE).as_str()), "{err}");
    assert!(said.contains(&inferred_line("region", "region", "string", R_STRING).as_str()), "{err}");
}

#[test]
fn p4_08_four_digits_in_a_column_named_for_a_year_is_a_year() {
    let csv = "Year,fiscal_year,YR,v\n2020,2019,0999,1.5\n2021,2020,2024,2.5\n";
    let (_, err, types) = import_inferred("p4-08-year", csv, &["y=Year", "fy=fiscal_year", "yr=YR"]);
    for k in ["y", "fy", "yr"] {
        assert_eq!(types.get(k).map(String::as_str), Some("year"), "{k}: {types:?}");
    }
    assert!(inference_lines(&err).contains(&inferred_line("fy", "fiscal_year", "year", R_YEAR).as_str()), "{err}");
}

#[test]
fn p4_08_four_digits_in_another_column_are_integers_and_whole_numbers_are_integers() {
    let csv = "code,years,n,v\n2020,2020,-3,1.5\n2021,2021,40,2.5\n";
    let (_, err, types) = import_inferred("p4-08-int", csv, &["code=code", "years=years", "n=n"]);
    for k in ["code", "years", "n"] {
        assert_eq!(types.get(k).map(String::as_str), Some("integer"), "{k}: {types:?}");
    }
    assert!(inference_lines(&err).contains(&inferred_line("code", "code", "integer", R_INT).as_str()), "{err}");
}

#[test]
fn p4_08_one_value_that_does_not_match_falls_back_down_the_list() {
    // year: one value is not four digits, so not a year; not every value is a whole number either: a string.
    // month: 2024-13 is not a month (and not a date, year or whole number): a string.
    // n: 007 is not a whole number's spelling: a string.
    let csv = "year,month,n,v\n2020,2024-01,7,1.5\n2021e,2024-13,007,2.5\n";
    let (_, err, types) = import_inferred("p4-08-fallback", csv, &["year=year", "month=month", "n=n"]);
    for k in ["year", "month", "n"] {
        assert_eq!(types.get(k).map(String::as_str), Some("string"), "{k}: {types:?}");
    }
    assert_eq!(inference_lines(&err).len(), 3, "{err}");
    // year: every value four digits but one is 12345: whole numbers, so integer.
    let csv = "year,v\n2020,1.5\n12345,2.5\n";
    let (_, _, types) = import_inferred("p4-08-fallback-int", csv, &["year=year"]);
    assert_eq!(types.get("year").map(String::as_str), Some("integer"), "{types:?}");
}

#[test]
fn p4_08_an_inferred_key_is_the_same_as_the_written_type() {
    let csv = "region,month,v\nnorth,2024-01,1.5\nsouth,2024-02,2.5\n";
    let dir = TempDir::new("p4-08-same");
    let home = publisher_home(dir.path());
    let src = dir.path().join("t.csv");
    std::fs::write(&src, csv).unwrap();
    let mut outs = Vec::new();
    for (i, month_key) in ["month=month:month", "month=month"].iter().enumerate() {
        let out_file = dir.path().join(format!("lines{i}.jsonl"));
        let args = sv(&[
            "import-table",
            &path_str(&src),
            "--own",
            "--function",
            INFER_FN,
            "--key",
            "region=region:string",
            "--key",
            month_key,
            "--value",
            "v:number",
            "--unit",
            "Mt",
            "--licence",
            "CC-BY-4.0",
            "--summary",
            "s.",
            "--asof",
            "2026-11-28T00:00:00.000000Z",
            "--bound",
            "2026-11-28T00:00:00.000000Z",
            "--out",
            &path_str(&out_file),
        ]);
        let (code, out, err) = run(&home, &args);
        assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
        outs.push(std::fs::read_to_string(&out_file).unwrap());
    }
    assert_eq!(outs[0], outs[1], "the same publish lines");
}

// =====================================================================================================================
// Item 5: the page

fn page() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGE)).unwrap()
}

struct Block {
    info: String,
    lines: Vec<String>,
    at: usize,
}

fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut cur: Option<Block> = None;
    for (n, l) in text.lines().enumerate() {
        if let Some(info) = l.strip_prefix("```") {
            match cur.take() {
                Some(b) => out.push(b),
                None => cur = Some(Block { info: info.trim().to_string(), lines: Vec::new(), at: n + 1 }),
            }
        } else if let Some(b) = cur.as_mut() {
            b.lines.push(l.to_string());
        }
    }
    out
}

/// A block's lines with `\` continuations joined.
fn joined(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = String::new();
    for l in lines {
        match l.strip_suffix('\\') {
            Some(s) => {
                pending.push_str(s);
                pending.push(' ');
            }
            None => {
                pending.push_str(l);
                out.push(std::mem::take(&mut pending));
            }
        }
    }
    out
}

/// `$NAME` or `${NAME}` at `it` (after the `$`), from `vars`, onto `cur`.
fn expand_var(
    it: &mut std::iter::Peekable<std::str::Chars<'_>>,
    cur: &mut String,
    vars: &BTreeMap<&str, String>,
    line: &str,
) {
    let braced = it.peek() == Some(&'{');
    if braced {
        it.next();
    }
    let mut name = String::new();
    while let Some(&c) = it.peek() {
        if c.is_ascii_alphanumeric() || c == '_' {
            name.push(c);
            it.next();
        } else {
            break;
        }
    }
    if braced {
        it.next();
    }
    cur.push_str(vars.get(name.as_str()).unwrap_or_else(|| panic!("${name} in {line}")));
}

/// A POSIX shell's words (single and double quotes, backslash in double quotes), `$NAME` from `vars`.
fn words(line: &str, vars: &BTreeMap<&str, String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut any = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            ' ' | '\t' if any => {
                out.push(std::mem::take(&mut cur));
                any = false;
            }
            ' ' | '\t' => {}
            '\'' => {
                any = true;
                for c in it.by_ref() {
                    if c == '\'' {
                        break;
                    }
                    cur.push(c);
                }
            }
            '"' => {
                any = true;
                while let Some(c) = it.next() {
                    match c {
                        '"' => break,
                        '\\' => cur.push(it.next().unwrap()),
                        '$' => expand_var(&mut it, &mut cur, vars, line),
                        c => cur.push(c),
                    }
                }
            }
            '$' => {
                any = true;
                expand_var(&mut it, &mut cur, vars, line);
            }
            c => {
                any = true;
                cur.push(c);
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// The page's shell blocks (run or shown), not its install block.
fn sh_blocks(text: &str) -> Vec<Block> {
    blocks(text).into_iter().filter(|b| b.info.starts_with("sh") && b.info != "sh install").collect()
}

/// The `## ` section of the page that holds byte offset `at`.
fn section_at(text: &str, at: usize) -> &str {
    let start = text[..at].rfind("\n## ").map_or(0, |n| n + 1);
    let end = text[at..].find("\n## ").map_or(text.len(), |n| at + n);
    &text[start..end]
}

#[test]
fn p4_05_the_page_leads_with_import_table() {
    let text = page();
    let intro = &text[..text.find("\n## ").expect("sections")];
    assert!(
        intro.contains("import-table"),
        "{PAGE}: the introduction names import-table as the way to publish a table"
    );
    let first = sh_blocks(&text)
        .into_iter()
        .find(|b| joined(&b.lines).iter().any(|l| l.trim_start().starts_with("datumesh ")))
        .expect("a datumesh command");
    assert!(
        joined(&first.lines).iter().any(|l| l.trim_start().starts_with("datumesh import-table ")),
        "{PAGE}:{}: the first command block is import-table",
        first.at
    );
    let (it, pf) = (text.find("datumesh import-table").unwrap(), text.find("datumesh publish --to-folder").unwrap());
    assert!(it < pf, "{PAGE}: import-table comes before publish --to-folder");
}

/// Every `datumesh import-table ...` command of the page's shell blocks, with its block's line.
fn import_commands(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for b in sh_blocks(text) {
        for l in joined(&b.lines) {
            if l.trim_start().starts_with("datumesh import-table ") {
                out.push((b.at, l.trim().to_string()));
            }
        }
    }
    out
}

#[test]
fn p4_05_the_page_shows_csv_and_sqlite_own_and_relayed_year_and_month() {
    let text = page();
    let cmds = import_commands(&text);
    let has = |f: &dyn Fn(&str) -> bool| cmds.iter().any(|(_, c)| f(c));
    assert!(has(&|c| c.split_whitespace().nth(2).is_some_and(|s| s.ends_with(".csv"))), "{PAGE}: a CSV example");
    assert!(
        has(&|c| c.split_whitespace().nth(2).is_some_and(|s| s.starts_with("sqlite:"))),
        "{PAGE}: a SQLite example"
    );
    assert!(has(&|c| c.contains(" --own")), "{PAGE}: an example with --own");
    assert!(has(&|c| c.contains(" --relayed-from ")), "{PAGE}: an example with --relayed-from");
    assert!(cmds.iter().all(|(_, c)| c.contains(" --to-folder ")), "{PAGE}: every example writes a folder: {cmds:?}");
    let shown = sh_blocks(&text).iter().flat_map(|b| b.lines.clone()).collect::<Vec<_>>().join("\n");
    for ty in ["year", "month"] {
        assert!(
            shown.contains(&format!(":{ty}")) || shown.contains(&format!("\"type\": \"{ty}\"")),
            "{PAGE}: an example with a {ty} argument"
        );
    }
}

#[test]
fn p4_05_the_page_lists_every_argument_type() {
    let text = page();
    let types = ["`string`", "`date`", "`boolean`", "`integer`", "`year`", "`month`"];
    let at = text
        .match_indices("`month`")
        .map(|(i, _)| i)
        .find(|&i| {
            let s = section_at(&text, i);
            types.iter().all(|t| s.contains(t))
        })
        .unwrap_or_else(|| panic!("{PAGE}: a section that lists the argument types {types:?}"));
    let s = section_at(&text, at);
    for form in ["YYYY-MM-DD", "four digits"] {
        assert!(s.contains(form), "{PAGE}: the list of types shows how to write them ({form:?})");
    }
    let month_form = s.match_indices("YYYY-MM").any(|(i, _)| !s[i + 7..].starts_with("-DD"));
    assert!(month_form, "{PAGE}: the list of types shows a month as YYYY-MM");
}

/// The page's first publish-lines example: the lines of the first here-document to a `.jsonl` with a cell line.
fn publish_lines_example(text: &str) -> (usize, Vec<Value>) {
    for b in sh_blocks(text) {
        let mut i = 0;
        while i < b.lines.len() {
            let l = &b.lines[i];
            if l.contains(".jsonl <<") {
                let delim = l[l.find("<<").unwrap() + 2..].trim().trim_matches('\'').trim_matches('"').to_string();
                let body: Vec<&String> = b.lines[i + 1..].iter().take_while(|x| **x != delim).collect();
                let vals: Vec<Value> = body.iter().map(|x| json::parse(x.as_bytes()).unwrap()).collect();
                if vals.iter().any(|v| v.get("cell").is_some()) {
                    return (b.at, vals);
                }
                i += body.len();
            }
            i += 1;
        }
    }
    panic!("{PAGE}: a publish-lines example")
}

#[test]
fn p4_05_the_publish_lines_example_has_no_tx_or_asof_and_says_they_default_to_now() {
    let text = page();
    let (at, vals) = publish_lines_example(&text);
    for v in vals.iter().filter(|v| v.get("cell").is_some()) {
        assert!(v.get("tx").is_none() && v.get("asof").is_none(), "{PAGE}:{at}: a cell line with tx or asof");
    }
    let offset = text.lines().take(at - 1).map(|l| l.len() + 1).sum::<usize>();
    let s = section_at(&text, offset);
    for want in ["`tx`", "`asof`", "now", "default"] {
        assert!(s.contains(want), "{PAGE}:{at}: the example's section says {want:?} (tx and asof default to now)");
    }
}

#[test]
fn p4_05_the_publish_lines_example_publishes_and_takes_now() {
    let text = page();
    let (_, vals) = publish_lines_example(&text);
    let host = vals
        .iter()
        .find_map(|v| v.get("function").and_then(Value::as_str))
        .and_then(|f| f.split('/').next())
        .expect("a function line")
        .to_string();
    let dir = TempDir::new("p4-05-page-lines");
    let home = publisher_home(dir.path());
    let lines: Vec<String> = vals.iter().map(|v| String::from_utf8(v.to_jcs()).unwrap()).collect();
    let input = write_lines(dir.path(), "lines.jsonl", &lines);
    let site = dir.path().join("site");
    let before = now_instant();
    let (code, out, err) =
        run(&home, &sv(&["publish", "--to-folder", &path_str(&site), "--host", &host, "--own", &path_str(&input)]));
    let after = now_instant();
    assert_eq!(code, 0, "{PAGE}: its lines publish\nstdout: {out}\nstderr: {err}");
    let rs = receipts(&site);
    assert!(!rs.is_empty());
    for r in rs.values() {
        let tx = r.get("tx").and_then(Value::as_str).unwrap();
        assert_eq!(r.get("asof").and_then(Value::as_str), Some(tx));
        assert!(before.as_str() <= tx && tx <= after.as_str(), "tx is now: {tx}");
    }
}

#[test]
fn p4_05_the_page_says_where_the_key_lives_and_how_to_check_the_folder() {
    let text = page();
    assert!(text.contains("$DATUMESH_HOME/keys/"), "{PAGE}: where the key lives");
    assert!(text.contains("E_KEY_IN_FOLDER"), "{PAGE}: that a key inside the folder is refused, and its code");
    let bs = blocks(&text);
    let at = bs
        .iter()
        .position(|b| {
            b.info == "sh" && joined(&b.lines).iter().any(|l| l.trim_start().starts_with("datumesh check-folder "))
        })
        .unwrap_or_else(|| panic!("{PAGE}: a block that runs `datumesh check-folder <dir>`"));
    let next = bs.get(at + 1).filter(|b| b.info == "text");
    assert!(
        next.is_some_and(|b| b.lines.iter().any(|l| l.contains("receipts verify"))),
        "{PAGE}: the check's output is shown (`checked ...: <n> of <n> receipts verify ...`)"
    );
}

/// A fixture value of a column for row `i` (0..3): by its written type, else by its name.
fn fixture_value(column: &str, ty: Option<&str>, i: usize) -> String {
    let lower = column.to_ascii_lowercase();
    let ty = ty.unwrap_or(if lower == "year" || lower == "yr" || lower.ends_with("_year") {
        "year"
    } else if lower.contains("month") {
        "month"
    } else if lower.contains("date") || lower.contains("day") {
        "date"
    } else {
        "string"
    });
    match ty {
        "year" => format!("{}", 2020 + i),
        "month" => format!("2024-{:02}", i + 1),
        "date" => format!("2024-01-{:02}", i + 1),
        "integer" => format!("{}", i + 1),
        "boolean" => i.is_multiple_of(2).to_string(),
        _ => format!("R{i}"),
    }
}

/// Runs one of the page's import-table commands in `dir`, against fixture files made from its own flags (3 rows),
/// and returns (its folder, its host, the relayed-from name and url when given).
fn run_page_import(dir: &Path, at: usize, line: &str) -> (PathBuf, String, Option<(String, String)>) {
    let home = publisher_home(dir);
    let mut vars = BTreeMap::new();
    vars.insert("DATUMESH_HOME", path_str(&home));
    vars.insert("PWD", path_str(dir));
    let mut w = words(line, &vars);
    assert_eq!(&w[..2], &["datumesh", "import-table"], "{PAGE}:{at}");
    let abs = |p: &str| if Path::new(p).is_absolute() { p.to_string() } else { path_str(&dir.join(p)) };
    let value_of = |w: &[String], flag: &str| w.iter().position(|a| a == flag).map(|i| w[i + 1].clone());
    assert!(!w.iter().any(|a| a == "--map"), "{PAGE}:{at}: the page's examples use flags, not a --map file");
    // The columns: each --key's column and its type, then the value's column.
    let mut cols: Vec<(String, Option<String>)> = Vec::new();
    for (i, a) in w.iter().enumerate() {
        if a == "--key" {
            let (_, rest) = w[i + 1].split_once('=').unwrap_or_else(|| panic!("{PAGE}:{at}: --key {}", w[i + 1]));
            let (c, t) = match rest.split_once(':') {
                Some((c, t)) => (c.to_string(), Some(t.to_string())),
                None => (rest.to_string(), None),
            };
            cols.push((c, t));
        }
    }
    let value_col = value_of(&w, "--value").unwrap_or_else(|| panic!("{PAGE}:{at}: --value"));
    let value_col = value_col.split(':').next().unwrap().to_string();
    let rows: Vec<Vec<String>> = (0..3)
        .map(|i| {
            let mut r: Vec<String> = cols.iter().map(|(c, t)| fixture_value(c, t.as_deref(), i)).collect();
            r.push(format!("{}.5", i + 1));
            r
        })
        .collect();
    let source = w[2].clone();
    if let Some(p) = source.strip_prefix("sqlite:") {
        let path = abs(p);
        let query = value_of(&w, "--query").unwrap_or_else(|| panic!("{PAGE}:{at}: a SQLite source needs --query"));
        let upper = query.to_ascii_uppercase();
        let from = upper.find(" FROM ").unwrap_or_else(|| panic!("{PAGE}:{at}: FROM in {query}")) + 6;
        let table: String =
            query[from..].trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let c = rusqlite::Connection::open(&path).unwrap();
        let mut defs: Vec<String> = cols
            .iter()
            .map(|(n, t)| {
                let int = matches!(t.as_deref(), Some("year" | "integer"));
                format!("\"{n}\" {}", if int { "INTEGER" } else { "TEXT" })
            })
            .collect();
        defs.push(format!("\"{value_col}\" REAL"));
        c.execute_batch(&format!("CREATE TABLE \"{table}\" ({})", defs.join(", "))).unwrap();
        for r in &rows {
            let vals: Vec<String> = r.iter().map(|v| format!("'{v}'")).collect();
            c.execute_batch(&format!("INSERT INTO \"{table}\" VALUES ({})", vals.join(", "))).unwrap();
        }
        w[2] = format!("sqlite:{path}");
    } else {
        assert!(source.ends_with(".csv"), "{PAGE}:{at}: a CSV or SQLite source: {source}");
        let path = abs(&source);
        let mut csv: Vec<String> = cols.iter().map(|(c, _)| c.clone()).collect();
        csv.push(value_col);
        let mut text = csv.join(",") + "\n";
        for r in &rows {
            text.push_str(&(r.join(",") + "\n"));
        }
        std::fs::write(&path, text).unwrap();
        w[2] = path;
    }
    for flag in ["--to-folder", "--signing-key", "--out", "--password-file"] {
        if let Some(i) = w.iter().position(|a| a == flag) {
            w[i + 1] = abs(&w[i + 1]);
        }
    }
    if let Some(k) = value_of(&w, "--signing-key").filter(|k| !Path::new(k).exists()) {
        std::fs::create_dir_all(Path::new(&k).parent().unwrap()).unwrap();
        write_fixed_key(Path::new(&k));
    }
    let folder = PathBuf::from(value_of(&w, "--to-folder").unwrap_or_else(|| panic!("{PAGE}:{at}: --to-folder")));
    let host = value_of(&w, "--function").unwrap_or_else(|| panic!("{PAGE}:{at}: --function"));
    let host = host.split('/').next().unwrap().to_string();
    let relayed = w.iter().position(|a| a == "--relayed-from").map(|i| (w[i + 1].clone(), w[i + 2].clone()));
    let (code, out, err) = run(&home, &w[1..]);
    assert_eq!(code, 0, "{PAGE}:{at}: `{line}` exits {code}\nstdout: {out}\nstderr: {err}");
    assert_eq!(checked(&err), (3, 3), "{PAGE}:{at}: the import checks its folder: {err}");
    (folder, host, relayed)
}

#[test]
fn p4_05_the_pages_import_table_examples_run_and_their_folders_verify() {
    let text = page();
    let cmds = import_commands(&text);
    assert!(cmds.len() >= 2, "{PAGE}: an import-table example for CSV and for SQLite: {cmds:?}");
    for (n, (at, line)) in cmds.iter().enumerate() {
        let dir = TempDir::new(&format!("p4-05-page-import-{n}"));
        let (folder, host, relayed) = run_page_import(dir.path(), *at, line);
        let rs = receipts(&folder);
        assert_eq!(rs.len(), 3, "{PAGE}:{at}: one receipt a row");
        for r in rs.values() {
            match &relayed {
                Some((name, url)) => {
                    let s = r.get("source").unwrap_or_else(|| panic!("{PAGE}:{at}: a relayed receipt has a source"));
                    assert_eq!(s.get("name").and_then(Value::as_str), Some(name.as_str()));
                    assert_eq!(s.get("url").and_then(Value::as_str), Some(url.as_str()));
                }
                None => assert!(r.get("source").is_none(), "{PAGE}:{at}: own data has no source"),
            }
        }
        let reader = publisher_home(&dir.path().join("reader"));
        let (code, out, err) = check_folder(&reader, &folder, Some(&host));
        assert_eq!(code, 0, "{PAGE}:{at}: check-folder\nstdout: {out}\nstderr: {err}");
        assert_eq!(checked(&err), (3, 3), "{err}");
    }
}

/// The trial's two pre-check commands (P3/precheck/COMMANDS.md), with the fixture tables: both verify with
/// check-folder. (They pass today up to the check; the check is item 10.)
#[test]
fn p4_10_the_trials_precheck_imports_verify_with_check_folder() {
    let dir = TempDir::new("p4-10-precheck");
    let home = publisher_home(dir.path());
    let a = dir.path().join("a");
    let mut args = sv(&["import-table", &path_str(&data("co2.csv"))]);
    args.extend(trial_flags(CO2));
    args.extend(sv(&["--to-folder", &path_str(&a)]));
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let rs = receipts(&a);
    assert!(rs
        .values()
        .all(|r| r.get("source").and_then(|s| s.get("name")).and_then(Value::as_str) == Some(SOURCE_NAME)));
    assert!(rs
        .values()
        .all(|r| r.get("source").and_then(|s| s.get("url")).and_then(Value::as_str) == Some(SOURCE_URL)));
    let db = co2_sqlite(dir.path());
    let b = dir.path().join("b");
    let args = sv(&[
        "import-table",
        &sqlite_source(&db),
        "--query",
        CO2_QUERY,
        "--own",
        "--function",
        "example.org/co2/own",
        "--key",
        "country=country:string",
        "--key",
        "year=year:year",
        "--value",
        "co2_mt",
        "--unit",
        "Mt",
        "--licence",
        "CC-BY-4.0",
        "--summary",
        "Synthetic test data.",
        "--to-folder",
        &path_str(&b),
    ]);
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for f in [&a, &b] {
        let (code, out, err) = check_folder(&home, f, None);
        assert_eq!(code, 0, "{}\nstdout: {out}\nstderr: {err}", f.display());
        assert_eq!(checked(&err), (ROWS.len(), ROWS.len()), "{err}");
    }
}
