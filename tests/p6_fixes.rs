//! The P6 fixes: the owner's orders of 7 Dec (/root/datumesh-libs/CONTRACT-p4-trial-fixes.md, "Round 5: P6 (7 Dec)").
//! Written before the implementation.
//!
//! * P6-1, the examples match no trial table: the page, `import-table --help`, the top-level help, every hint and
//!   every string of `src/` name none of the trial tables' traits; the relay example is one invented example (a body
//!   under `.example`, its data on an invented code-hosting site), pinned here, and it runs.
//! * P6-3, the tool's own rule that `retrieved` may not be later than a cell's `asof` is gone; only the spec's
//!   `retrieved <= issued` stays (8.1, 8.2), refused `E_TIME_ORDER` when `--retrieved` is later than the run.
//! * P6-4, the top-level help's import-table line shows `--retrieved`.
//! * P6-5, `--attribution` is labelled in the summary: `<summary> Attribution: <text>`.
//! * P6-6, `get` through a `peers` entry names the origin it read, and the entry.
//! * P6-7, `datumesh peers add|remove|list`, so nobody edits config.json by hand.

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
    cell_line, dm, envelope, first_tx, function_line, number, publisher_home, rate_args, rate_call, reader_home,
    snapshot, st, write_fixed_key, write_lines, StaticServer, FILES_HOST, RATE, RATE_SIG,
};
use table_import::{cells, import, path_str, read_lines, str_of, with_out, write_csv};

fn sv(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn run(home: &Path, args: &[String]) -> (i32, String, String) {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    dm(home, &a)
}

/// Text with every run of whitespace made one space (help and the page are wrapped).
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The page the tool ships: `docs/publish-to-folder.md`.
fn page() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/publish-to-folder.md")).unwrap()
}

/// `datumesh <args>` from a fresh home, which must exit 0: its stdout.
fn help_of(what: &str, args: &[&str]) -> String {
    let dir = TempDir::new(what);
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, args);
    assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
    out
}

fn import_help() -> String {
    help_of("p6-import-help", &["import-table", "--help"])
}

fn top_help() -> String {
    help_of("p6-top-help", &["--help"])
}

// =====================================================================================================================
// The pinned example (P6-1)

/// The trial tables' traits, compared with the text lowercased: A is Our World in Data's CO2 (`ourworldindata.org`,
/// `https://github.com/owid/co2-data`, `co2`/`co2_mt`, fetched 2026-11-28, `publisher.example/co2/annual_emissions`),
/// B the publisher's own monthly TWh.
const FORBIDDEN: &[&str] = &["ourworldindata", "owid", "co2", "annual_emissions", "2026-11-28", "twh"];

/// The relay example: an invented body under `.example`, its data on an invented code-hosting site.
const BODY: &str = "tidewater-survey.example";
const ADDRESS: &str = "https://forge.example/tidewater/harbour-levels";
const RELAY: &str = "--relayed-from tidewater-survey.example https://forge.example/tidewater/harbour-levels";
const RETRIEVED_DATE: &str = "2025-03-14";
const RETRIEVED_WRITTEN: &str = "2025-03-14T00:00:00.000000Z";
/// The instant form the help and the refusals show for `--retrieved`.
const HINT_INSTANT: &str = "2025-03-14T09:30:00Z";
const FUNCTION: &str = "quayside.example/harbour/mean_level";
const FUNCTION_HOST: &str = "quayside.example";
/// The function-name rule's case (E_CANON_NAME): the pinned function with a `-`.
const BAD_FUNCTION: &str = "quayside.example/harbour/mean-level";
const CSV_HEADER: &str = "station,obs_month,level_mm";
const KEY_STATION: &str = "station=station:string";
const KEY_MONTH: &str = "month=obs_month:month";
const VALUE: &str = "level_mm";
const UNIT: &str = "mm";

/// The own-data example: woodland planted a year, in hectares (not monthly TWh).
const OWN_FUNCTION: &str = "data.example.org/woodland/planted_area";
const OWN_UNIT: &str = "ha";

/// Every forbidden trait found in `text` (lowercased), with `what` named.
fn assert_no_trial_trait(what: &str, text: &str) {
    let low = text.to_lowercase();
    let found: Vec<&&str> = FORBIDDEN.iter().filter(|f| low.contains(**f)).collect();
    assert!(found.is_empty(), "{what} names a trial table's traits {found:?}:\n{text}");
    assert!(!text.contains("--unit Mt"), "{what}: no example with the trial's unit `--unit Mt`:\n{text}");
}

/// The page's `datumesh import-table ...` command lines (in any block).
fn page_import_lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| l.starts_with("datumesh import-table ")).map(str::to_string).collect()
}

#[test]
fn p6_1_the_page_names_no_trial_table() {
    assert_no_trial_trait("docs/publish-to-folder.md", &page());
}

#[test]
fn p6_1_import_table_help_names_no_trial_table() {
    assert_no_trial_trait("import-table --help", &import_help());
}

#[test]
fn p6_1_the_top_level_help_names_no_trial_table() {
    assert_no_trial_trait("datumesh --help", &top_help());
}

/// Every `.rs` file under `src/`, recursively.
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

#[test]
fn p6_1_no_string_of_the_source_names_a_trial_table() {
    // Every hint, refusal and example of the tool is in src/: none names a trial table (comments included).
    let mut files = Vec::new();
    rs_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut hits = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        for (i, l) in text.lines().enumerate() {
            let low = l.to_lowercase();
            if FORBIDDEN.iter().any(|w| low.contains(w)) {
                hits.push(format!("{}:{}: {}", f.display(), i + 1, l.trim()));
            }
        }
    }
    assert!(hits.is_empty(), "src/ names a trial table's traits:\n{}", hits.join("\n"));
}

#[test]
fn p6_1_the_page_gives_the_pinned_relay_example_on_one_command() {
    let text = page();
    let lines = page_import_lines(&text);
    let relay = lines
        .iter()
        .find(|l| l.contains(" --relayed-from "))
        .unwrap_or_else(|| panic!("a relayed import-table command on the page: {lines:?}"));
    for want in [
        RELAY.to_string(),
        format!("--retrieved {RETRIEVED_DATE}"),
        format!("--function {FUNCTION}"),
        format!("--key {KEY_STATION}"),
        format!("--key {KEY_MONTH}"),
        format!("--value {VALUE}"),
        format!("--unit {UNIT}"),
        "--to-folder ".to_string(),
    ] {
        assert!(relay.contains(&want), "the relay example has `{want}`: {relay}");
    }
    assert!(text.lines().any(|l| l.trim() == CSV_HEADER), "the example's table has the header `{CSV_HEADER}`");
    // The value's column is not named as the value (the function's last segment).
    assert_ne!(VALUE, FUNCTION.rsplit('/').next().unwrap());
}

#[test]
fn p6_1_the_page_gives_an_own_data_example_that_is_not_monthly_energy() {
    let lines = page_import_lines(&page());
    let own = lines
        .iter()
        .find(|l| l.contains(" --own"))
        .unwrap_or_else(|| panic!("an --own import-table command on the page: {lines:?}"));
    for want in [format!("--function {OWN_FUNCTION}"), format!("--unit {OWN_UNIT}"), ":year".to_string()] {
        assert!(own.contains(&want), "the own-data example has `{want}`: {own}");
    }
}

#[test]
fn p6_1_the_page_states_the_function_name_rule_with_the_pinned_case() {
    let page = flat(&page());
    assert!(page.contains(BAD_FUNCTION), "the page's case for the rule: {BAD_FUNCTION}");
    assert!(page.contains("\"mean-level\""), "names the segment at fault");
    assert!(page.contains(&format!("write `{FUNCTION}`")), "and the name that would do: write `{FUNCTION}`");
    assert!(page.contains("E_CANON_NAME"), "and the code");
}

#[test]
fn p6_1_import_table_help_gives_the_pinned_relay_example_and_retrieved_forms() {
    let help = flat(&import_help());
    assert!(help.contains(RELAY), "the relay example `{RELAY}`: {help}");
    assert!(help.contains("the DNS name of the body that publishes the data"), "the body's rule stays: {help}");
    assert!(help.contains(&format!("an instant ({HINT_INSTANT})")), "the instant form {HINT_INSTANT}: {help}");
    assert!(help.contains(&format!("a date ({RETRIEVED_DATE},")), "the date form {RETRIEVED_DATE}: {help}");
}

/// The pinned example's table: three rows.
fn harbour_csv(dir: &Path) -> PathBuf {
    write_csv(
        dir,
        "harbour-levels.csv",
        &format!("{CSV_HEADER}\nnorth-quay,2024-01,1532\nnorth-quay,2024-02,1498\nsouth-pier,2024-01,1207\n"),
    )
}

/// The pinned relay example's flags, without the target.
fn harbour_flags(retrieved: &str) -> Vec<String> {
    sv(&[
        "--relayed-from",
        BODY,
        ADDRESS,
        "--retrieved",
        retrieved,
        "--function",
        FUNCTION,
        "--key",
        KEY_STATION,
        "--key",
        KEY_MONTH,
        "--value",
        VALUE,
        "--unit",
        UNIT,
        "--licence",
        "CC-BY-4.0",
        "--summary",
        "Monthly mean sea level at harbour stations, in mm, as relayed from the Tidewater Survey.",
    ])
}

/// The folder's receipts, by path.
fn receipts(folder: &Path) -> BTreeMap<String, Value> {
    snapshot(folder)
        .into_iter()
        .filter(|(k, _)| k.starts_with("receipts/") && k.ends_with(".json"))
        .map(|(k, v)| (k, json::parse(&v).unwrap()))
        .collect()
}

/// `check-folder <folder>` verifies `n` receipts of `n`.
fn assert_folder_verifies(home: &Path, folder: &Path, n: usize) {
    let (code, out, err) = dm(home, &["check-folder", &path_str(folder)]);
    assert_eq!(code, 0, "check-folder\nstdout: {out}\nstderr: {err}");
    let line = out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("a JSON line: {out}"));
    let v = json::parse(line.as_bytes()).unwrap();
    assert_eq!((st(&v, "receipts"), st(&v, "verified")), (n.to_string(), n.to_string()), "{out}");
}

#[test]
fn p6_1_the_pinned_relay_example_runs_and_its_folder_verifies() {
    // The control for the page's example (files_agent_example and p4_05 run the page itself).
    let dir = TempDir::new("p6-1-runs");
    let home = publisher_home(dir.path());
    let site = dir.path().join("data-site");
    let mut flags = harbour_flags(RETRIEVED_DATE);
    flags.extend(["--to-folder".to_string(), path_str(&site)]);
    let (code, out, err) = import(&home, &path_str(&harbour_csv(dir.path())), &flags);
    assert_eq!(code, 0, "the example runs\nstdout: {out}\nstderr: {err}");
    assert!(!err.contains("is the host of the address"), "the body is not the address's host: no note: {err}");
    assert_folder_verifies(&home, &site, 3);
    for (path, rc) in receipts(&site) {
        let src = rc.get("source").unwrap_or_else(|| panic!("{path}: a source"));
        assert_eq!(
            (str_of(src, "name"), str_of(src, "url"), str_of(src, "retrieved")),
            (BODY.to_string(), ADDRESS.to_string(), RETRIEVED_WRITTEN.to_string()),
            "{path}"
        );
    }
}

/// The `--to-folder` flags with the fixed key (outside the folder).
fn folder_flags(dir: &Path) -> (PathBuf, Vec<String>) {
    let site = dir.join("site");
    let key = dir.join("publisher.example.key");
    write_fixed_key(&key);
    (site.clone(), vec!["--to-folder".into(), path_str(&site), "--signing-key".into(), path_str(&key)])
}

#[test]
fn p6_1_refusals_and_hints_name_no_trial_table() {
    let dir = TempDir::new("p6-1-hints");
    let home = publisher_home(dir.path());
    let src = path_str(&harbour_csv(dir.path()));
    let out = dir.path().join("out.jsonl");

    // E_RETRIEVED_MISSING: the forms of --retrieved, with the pinned date.
    let mut flags = harbour_flags(RETRIEVED_DATE);
    let at = flags.iter().position(|a| a == "--retrieved").unwrap();
    flags.drain(at..at + 2);
    let (code, _, err) = import(&home, &src, &with_out(&flags, &out));
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_RETRIEVED_MISSING"), "{err}");
    assert!(err.contains(HINT_INSTANT) && err.contains(&format!("({RETRIEVED_DATE},")), "the pinned forms: {err}");
    assert_no_trial_trait("E_RETRIEVED_MISSING", &err);

    // A bad --retrieved (E_CANON_INSTANT).
    let (code, _, err) = import(&home, &src, &with_out(&harbour_flags("yesterday"), &out));
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_CANON_INSTANT") && err.contains(HINT_INSTANT), "{err}");
    assert_no_trial_trait("E_CANON_INSTANT of --retrieved", &err);

    // A --relayed-from name that is not a DNS name: the example is the pinned body.
    let mut flags = harbour_flags(RETRIEVED_DATE);
    flags[1] = "Tidewater Survey".into();
    let (code, _, err) = import(&home, &src, &with_out(&flags, &out));
    assert_ne!(code, 0, "{err}");
    assert!(err.contains("not a DNS name") && err.contains(BODY), "the example names {BODY}: {err}");
    assert_no_trial_trait("--relayed-from not a DNS name", &err);

    // Whose data (usage).
    let mut flags = harbour_flags(RETRIEVED_DATE);
    flags.drain(0..5);
    let (code, _, err) = import(&home, &src, &with_out(&flags, &out));
    assert_eq!(code, 2, "{err}");
    assert_no_trial_trait("the whose-data usage error", &err);

    // E_CANON_NAME, for the page's case.
    let mut flags = harbour_flags(RETRIEVED_DATE);
    let at = flags.iter().position(|a| a == "--function").unwrap();
    flags[at + 1] = BAD_FUNCTION.into();
    let (code, _, err) = import(&home, &src, &with_out(&flags, &out));
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_CANON_NAME") && err.contains("(here: mean_level)"), "{err}");
    assert_no_trial_trait("E_CANON_NAME", &err);
    assert!(!out.exists(), "nothing written by any refusal");

    // E_CANON_NUMBER: its import-table example is the page's own-data example, not the trial's.
    let d = files_host::day(0);
    let bad = cell_line(
        RATE,
        &rate_args("EUR", "USD", &d),
        r#"{"type": "number", "value": "12.0"}"#,
        &first_tx(&d),
        &first_tx(&d),
    );
    let input = write_lines(dir.path(), "bad.jsonl", &[function_line(RATE, RATE_SIG), bad]);
    let site = dir.path().join("bad-site");
    let (code, _, err) = run(
        &home,
        &sv(&["publish", "--to-folder", &path_str(&site), "--host", FILES_HOST, "--own", &path_str(&input)]),
    );
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_CANON_NUMBER"), "{err}");
    let example = err.lines().find(|l| l.contains("datumesh import-table ")).unwrap_or_else(|| panic!("{err}"));
    assert!(example.contains(&format!("--unit {OWN_UNIT}")), "the hint's example is the own-data one: {example}");
    assert_no_trial_trait("the E_CANON_NUMBER hint", &err);
}

// =====================================================================================================================
// P6-3: retrieved later than a cell's asof is taken; later than the run is refused

/// The pinned table with an as-of column of old instants (1990, 2000, 2010).
fn harbour_csv_with_asof(dir: &Path) -> PathBuf {
    write_csv(
        dir,
        "harbour-asof.csv",
        &format!(
            "{CSV_HEADER},as_of\nnorth-quay,1990-01,1532,1990-01-01T00:00:00.000000Z\nnorth-quay,2000-01,1498,2000-01-01T00:00:00.000000Z\nsouth-pier,2010-01,1207,2010-01-01T00:00:00.000000Z\n"
        ),
    )
}

#[test]
fn p6_3_retrieved_later_than_every_asof_imports_and_the_folder_verifies() {
    let dir = TempDir::new("p6-3-old-asof");
    let home = publisher_home(dir.path());
    let (site, target) = folder_flags(dir.path());
    let mut flags = harbour_flags(RETRIEVED_DATE);
    flags.extend(sv(&["--asof", "as_of"]));
    flags.extend(target);
    let (code, out, err) = import(&home, &path_str(&harbour_csv_with_asof(dir.path())), &flags);
    assert_eq!(code, 0, "retrieved later than the cells' asof is no longer refused\nstdout: {out}\nstderr: {err}");
    assert_folder_verifies(&home, &site, 3);
    let rs = receipts(&site);
    assert_eq!(rs.len(), 3, "one receipt per row");
    let mut asofs = Vec::new();
    for (path, rc) in &rs {
        let r = str_of(rc.get("source").unwrap_or_else(|| panic!("{path}: a source")), "retrieved");
        assert_eq!(r, RETRIEVED_WRITTEN, "{path}: the true retrieved time");
        let (tx, asof, issued) = (str_of(rc, "tx"), str_of(rc, "asof"), str_of(rc, "issued"));
        assert_eq!(tx, asof, "{path}: tx = asof = the row's column");
        assert!(r > asof, "{path}: retrieved is later than the asof (the point of the test)");
        assert!(r <= issued, "{path}: retrieved <= issued (SPEC 8.2)");
        asofs.push(asof);
    }
    asofs.sort();
    assert_eq!(
        asofs,
        ["1990-01-01T00:00:00.000000Z", "2000-01-01T00:00:00.000000Z", "2010-01-01T00:00:00.000000Z"],
        "the as-of column's instants"
    );
}

const LATER_THAN_THE_RUN: &str = "2099-01-01T00:00:00.000000Z";

#[test]
fn p6_3_retrieved_later_than_the_run_is_refused_e_time_order() {
    for with_asof in [true, false] {
        let dir = TempDir::new(&format!("p6-3-future-{with_asof}"));
        let home = publisher_home(dir.path());
        let site = dir.path().join("site");
        let mut flags = harbour_flags(LATER_THAN_THE_RUN);
        let src = if with_asof {
            flags.extend(sv(&["--asof", "as_of"]));
            harbour_csv_with_asof(dir.path())
        } else {
            harbour_csv(dir.path())
        };
        flags.extend(["--to-folder".to_string(), path_str(&site)]);
        let (code, out, err) = import(&home, &path_str(&src), &flags);
        assert_eq!(code, 1, "asof column {with_asof}: a refusal (exit 1)\nstdout: {out}\nstderr: {err}");
        assert!(err.contains("E_TIME_ORDER"), "asof column {with_asof}: the spec's code (8.2): {err}");
        assert!(err.contains("--retrieved") && err.contains(LATER_THAN_THE_RUN), "names the flag and value: {err}");
        assert!(!err.lines().any(|l| l.starts_with("see: ")), "a refusal, no see: line: {err}");
        assert!(!out.contains("\"written\""), "no report: {out}");
        assert!(!site.exists() || snapshot(&site).is_empty(), "nothing written in the folder");
        assert!(!home.join("keys").join(format!("{FUNCTION_HOST}.key")).exists(), "no key is made");
    }
}

// =====================================================================================================================
// P6-4: the top-level help's import-table line shows --retrieved

#[test]
fn p6_4_the_top_level_import_table_line_shows_retrieved() {
    let help = top_help();
    let line = help
        .lines()
        .find(|l| l.starts_with("  import-table "))
        .unwrap_or_else(|| panic!("a line `  import-table ...`: {help}"));
    assert!(
        line.contains("--relayed-from <name> <url> --retrieved <instant|date|now>"),
        "the import-table line shows --retrieved with --relayed-from: {line}"
    );
}

// =====================================================================================================================
// P6-5: --attribution is labelled in the summary

const SUMMARY_TEXT: &str = "Monthly mean sea level at harbour stations, in mm.";
const ATTRIBUTION_TEXT: &str = "Tidewater Survey, harbour gauge network.";

fn summaries(dir: &Path, summary: Option<&str>) -> Vec<String> {
    let home = publisher_home(dir);
    let out = dir.join("out.jsonl");
    let mut flags = harbour_flags(RETRIEVED_DATE);
    let at = flags.iter().position(|a| a == "--summary").unwrap();
    flags.drain(at..at + 2);
    if let Some(s) = summary {
        flags.extend(["--summary".to_string(), s.to_string()]);
    }
    flags.extend(["--attribution".to_string(), ATTRIBUTION_TEXT.to_string()]);
    let (code, o, e) = import(&home, &path_str(&harbour_csv(dir)), &with_out(&flags, &out));
    assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
    let lines = read_lines(&out);
    cells(&lines).iter().map(|c| str_of(c, "summary")).collect()
}

#[test]
fn p6_5_the_attribution_is_labelled_in_the_summary() {
    let dir = TempDir::new("p6-5-both");
    for s in summaries(dir.path(), Some(SUMMARY_TEXT)) {
        assert_eq!(s, format!("{SUMMARY_TEXT} Attribution: {ATTRIBUTION_TEXT}"), "summary, then the labelled credit");
    }
    let dir = TempDir::new("p6-5-alone");
    for s in summaries(dir.path(), None) {
        assert_eq!(s, format!("Attribution: {ATTRIBUTION_TEXT}"), "the attribution alone, labelled");
    }
}

#[test]
fn p6_5_import_table_help_says_where_the_attribution_goes() {
    let help = import_help();
    let line = help
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("--attribution <text>:"))
        .unwrap_or_else(|| panic!("a line `--attribution <text>: ...` in import-table --help: {help}"));
    let said = flat(&help[help.find(line).unwrap()..]);
    assert!(said.contains("summary"), "it says the text goes in the summary: {said}");
    assert!(said.contains("\"Attribution: <text>\""), "and how: \"Attribution: <text>\": {said}");
}

// =====================================================================================================================
// P6-6: get through a peers entry names the origin it read

/// A folder of example.org (fixed key, outside it) with one cell, served on loopback.
fn served_folder(dir: &Path) -> (PathBuf, StaticServer) {
    let home = publisher_home(dir);
    let key = dir.join("example.org.key");
    write_fixed_key(&key);
    let d = files_host::day(0);
    let cell = cell_line(RATE, &rate_args("EUR", "USD", &d), &number("1.1695"), &first_tx(&d), &first_tx(&d));
    let input = write_lines(dir, "lines.jsonl", &[function_line(RATE, RATE_SIG), cell]);
    let site = dir.join("site");
    let args = sv(&[
        "publish",
        "--to-folder",
        &path_str(&site),
        "--host",
        FILES_HOST,
        "--signing-key",
        &path_str(&key),
        "--own",
        &path_str(&input),
    ]);
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "the folder is written\nstdout: {out}\nstderr: {err}");
    let server = StaticServer::start(&site);
    (site, server)
}

fn the_call() -> String {
    rate_call("EUR", "USD", &files_host::day(0))
}

/// The `get` line of stderr.
fn get_line(err: &str) -> String {
    err.lines()
        .find(|l| l.starts_with("error") || l.starts_with("not_covered") || l.starts_with("ok"))
        .unwrap_or_else(|| panic!("a get line on stderr: {err}"))
        .to_string()
}

/// What the get line says of a read through the peers entry of example.org at `origin`.
fn read_through(origin: &str) -> String {
    format!("read from the files at {origin}/ (peers entry for {FILES_HOST}, as published)")
}

#[test]
fn p6_6_get_through_a_peers_entry_names_the_origin_it_read() {
    let dir = TempDir::new("p6-6-origin");
    let (_, server) = served_folder(dir.path());
    let reader = reader_home(dir.path(), "reader", &server.origin());
    let (code, out, err) = dm(&reader, &["get", &the_call()]);
    assert_eq!(code, 0, "the cell reads\nstdout: {out}\nstderr: {err}");
    assert_eq!(st(&envelope(&out), "outcome"), "ok");
    let line = get_line(&err);
    let want = read_through(&server.origin());
    assert!(line.contains(&want), "the line names the origin actually read and the entry (`{want}`): {line}");
    assert!(!line.contains("https://example.org/"), "not the https origin it did not read: {line}");
}

// =====================================================================================================================
// P6-7: datumesh peers add|remove|list

/// A home whose allowlist holds example.org (by `allow add`) and whose peers are the default (none).
fn allowed_home(dir: &Path, name: &str) -> PathBuf {
    let home = dir.join(name);
    datumesh_local::Config::in_dir(&home).unwrap();
    let (code, out, err) = dm(&home, &["allow", "add", FILES_HOST]);
    assert_eq!(code, 0, "allow add\nstdout: {out}\nstderr: {err}");
    home
}

fn config_text(home: &Path) -> String {
    std::fs::read_to_string(home.join("config.json")).unwrap()
}

fn peers_of(home: &Path) -> BTreeMap<String, String> {
    datumesh_local::Config::in_dir(home).unwrap().peers
}

#[test]
fn p6_7_peers_help_shows_the_three_forms() {
    let help = flat(&help_of("p6-7-help", &["peers", "--help"]));
    for form in ["datumesh peers add <host> <origin>", "datumesh peers remove <host>", "datumesh peers list"] {
        assert!(help.contains(form), "peers --help shows `{form}`: {help}");
    }
    assert_no_trial_trait("peers --help", &help);
    let top = top_help();
    assert!(top.lines().next().unwrap_or_default().contains("|peers|"), "the command list names peers: {top}");
    assert!(
        top.lines().any(|l| l.starts_with("  peers <add|list|remove>")),
        "a `  peers <add|list|remove>` line: {top}"
    );
}

#[test]
fn p6_7_add_writes_the_entry_and_get_uses_it_then_remove_takes_it_out() {
    let dir = TempDir::new("p6-7-add");
    let (_, server) = served_folder(dir.path());
    let home = allowed_home(dir.path(), "reader");
    let before = config_text(&home);
    let origin = server.origin();

    let (code, out, err) = dm(&home, &["peers", "add", FILES_HOST, &origin]);
    assert_eq!(code, 0, "peers add\nstdout: {out}\nstderr: {err}");
    assert_eq!(out.trim_end(), format!("added {FILES_HOST} to peers: {origin}"), "what add says");
    assert_eq!(peers_of(&home), BTreeMap::from([(FILES_HOST.to_string(), origin.clone())]), "the entry is written");

    let (code, out, err) = dm(&home, &["peers", "list"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, format!("{FILES_HOST} {origin}\n"), "list shows the entry, one line `<host> <origin>`");

    let (code, out, err) = dm(&home, &["get", &the_call()]);
    assert_eq!(code, 0, "get reads through the entry\nstdout: {out}\nstderr: {err}");
    assert!(get_line(&err).contains(&read_through(&origin)), "{err}");

    let (code, out, err) = dm(&home, &["peers", "remove", FILES_HOST]);
    assert_eq!(code, 0, "peers remove\nstdout: {out}\nstderr: {err}");
    assert_eq!(out.trim_end(), format!("removed {FILES_HOST} from peers"), "what remove says");
    assert!(peers_of(&home).is_empty(), "the entry is gone");
    let (code, out, _) = dm(&home, &["peers", "list"]);
    assert_eq!((code, out.as_str()), (0, ""), "list shows nothing");
    assert_eq!(config_text(&home), before, "add then remove leaves config.json as it was");

    let (code, out, err) = dm(&home, &["peers", "remove", FILES_HOST]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out.trim_end(), format!("{FILES_HOST} is not in peers"), "removing an absent entry says so");
}

#[test]
fn p6_7_other_members_and_comments_are_kept() {
    let dir = TempDir::new("p6-7-kept");
    let home = allowed_home(dir.path(), "reader");
    let text = config_text(&home)
        .replace(r#""peers": {}"#, r#""peers": {"other.example": "http://127.0.0.1:9"}"#)
        .replace(r#""timeout_seconds": 10"#, "// my own note, kept\n  \"timeout_seconds\": 33");
    assert!(text.contains("\"timeout_seconds\": 33") && text.contains("other.example"), "the custom config");
    std::fs::write(home.join("config.json"), &text).unwrap();
    let was = datumesh_local::Config::in_dir(&home).unwrap();

    let (code, out, err) = dm(&home, &["peers", "add", FILES_HOST, "http://127.0.0.1:8000"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let now = datumesh_local::Config::in_dir(&home).unwrap();
    assert_eq!(
        now.peers,
        BTreeMap::from([
            ("other.example".to_string(), "http://127.0.0.1:9".to_string()),
            (FILES_HOST.to_string(), "http://127.0.0.1:8000".to_string()),
        ]),
        "the entry is added beside the other"
    );
    assert_eq!(now.timeout, was.timeout, "timeout_seconds kept");
    assert_eq!(now.allowlist, was.allowlist, "allowlist kept");
    assert_eq!(now.forward_mesh, was.forward_mesh, "forward_mesh kept");
    assert_eq!(now.licence, was.licence, "licence kept");
    let after = config_text(&home);
    let others = |t: &str| t.lines().filter(|l| !l.contains("\"peers\"")).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(others(&after), others(&text), "every line but the peers member's is unchanged (comments kept)");

    let (code, _, err) = dm(&home, &["peers", "remove", FILES_HOST]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(config_text(&home), text, "remove gives back the file as it was");
}

#[test]
fn p6_7_a_bad_origin_is_refused_with_a_code_and_nothing_changes() {
    let dir = TempDir::new("p6-7-bad");
    let home = allowed_home(dir.path(), "reader");
    let before = config_text(&home);
    for bad in ["127.0.0.1:8000", "ftp://127.0.0.1:8000", "http://", "example.org"] {
        let (code, out, err) = dm(&home, &["peers", "add", FILES_HOST, bad]);
        assert_eq!(code, 1, "{bad}: refused (exit 1)\nstdout: {out}\nstderr: {err}");
        assert!(err.contains("E_PEERS_ORIGIN"), "{bad}: the code: {err}");
        assert!(err.contains(bad), "{bad}: names the value: {err}");
        assert!(err.contains("http://") && err.contains("https://"), "{bad}: says what an origin is: {err}");
        assert!(!err.lines().any(|l| l.starts_with("see: ")), "{bad}: a refusal, no see: line: {err}");
        assert_eq!(config_text(&home), before, "{bad}: config.json unchanged");
    }
    // A host that is not a domain, or a wrong number of words: usage errors.
    for args in [
        vec!["peers", "add", "Example.org/x", "http://127.0.0.1:8000"],
        vec!["peers", "add", FILES_HOST],
        vec!["peers"],
    ] {
        let (code, out, err) = dm(&home, &args);
        assert_eq!(code, 2, "{args:?}: a usage error\nstdout: {out}\nstderr: {err}");
        assert!(err.contains("see: datumesh peers --help"), "{args:?}: {err}");
        assert_eq!(config_text(&home), before, "{args:?}: config.json unchanged");
    }
}

#[test]
fn p6_7_a_failed_https_read_names_the_peers_command() {
    let dir = TempDir::new("p6-7-hint");
    // Bound and never listening, held to the end of the test: a connection is refused, and no other test can take
    // the port meanwhile.
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = held.local_addr().unwrap().port();
    // https to the host is refused (a peers origin over https on a closed loopback port), as in files_trial2.
    let home = reader_home(dir.path(), "reader", &format!("https://127.0.0.1:{port}"));
    let (code, out, err) = dm(&home, &["get", &the_call()]);
    assert_eq!(code, 3, "no answer\nstdout: {out}\nstderr: {err}");
    let line = get_line(&err);
    let want = format!("datumesh peers add {FILES_HOST} http://127.0.0.1:8000");
    assert!(line.contains(&want), "the line names the command `{want}`: {line}");
    assert_no_trial_trait("the get line's peers hint", &line);
}

#[test]
fn p6_7_the_page_uses_the_peers_command_not_sed() {
    let text = page();
    assert!(
        text.contains("datumesh peers add example.org http://127.0.0.1:8000"),
        "step 7 adds the entry with the command"
    );
    assert!(text.contains("datumesh peers remove example.org"), "step 10 takes it out with the command");
    assert!(!text.contains("sed -i") && !text.contains("config.json.bak"), "nobody edits config.json by hand");
}
