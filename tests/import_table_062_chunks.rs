//! `import-table --allow-chunks` (datumesh-local 0.6.2, first part; build's ESTIMATE-streaming-import.md, "What
//! streaming would change"; the three texts of NAMES-for-owner.md section 4). Written before the code.
//!
//! With the flag, `--publish` and `--to-folder` publish the table in chunks of 1,000 rows, so memory stays small, and
//! the memory refusal of 0.6.1 is skipped. A load that fails part way leaves the chunks already published; the same
//! command run again finishes it (the loader's "unchanged" rule: rows already written are not written twice).
//!
//! Two seams, both environment variables read by the command (as `DATUMESH_TEST_RATE_PATIENCE_MS` already is), named
//! here for the implementer. They are read when the command runs, so the tests that set them hold `ENV` first.
//!
//! * `DATUMESH_TEST_FREE_MEMORY=<bytes>`: the free memory the refusal sees (instead of the cgroup / `MemAvailable`
//!   reading). Lets a small table meet the refusal without a container limit.
//! * `DATUMESH_TEST_FAIL_CHUNK=<n>`: the n-th chunk (1-based) of a chunked load fails before it is published, with a
//!   cause whose text contains `injected fault`; the chunks before it stay published. Read only by chunked loads.
//!
//! Today `--allow-chunks` is an unknown option (exit 2), so every test that passes it fails there, and the refusal text
//! has no tail.

#![cfg(unix)]
// Without `test-switches` only the help-line test is compiled; the helpers of the gated tests stay unused.
#![cfg_attr(not(feature = "test-switches"), allow(dead_code, unused_imports))]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/fx_table.rs"]
mod fx_table;
#[path = "support/table_import.rs"]
mod table_import;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::{dm, publisher_home, snapshot, write_fixed_key};
use fx_table::write_fx_csv;
use table_import::{count, import, import_report, path_str};

/// Held by every test: the seams are process-wide environment variables.
static ENV: Mutex<()> = Mutex::new(());

const FREE: &str = "DATUMESH_TEST_FREE_MEMORY";
const FAIL: &str = "DATUMESH_TEST_FAIL_CHUNK";
const FN: &str = "local/fx/chunks";
const FN_FULL: &str = "local.invalid/fx/chunks";
const FN_FOLDER: &str = "example.org/fx/chunks";
const ROWS: usize = 2_500;

/// The exact help line of NAMES-for-owner.md section 4.
const HELP_LINE: &str = "--allow-chunks  Publish the table 1,000 rows at a time, so memory stays small. If the load fails part way, the rows already published stay; run the same command again to finish.";

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    let g = ENV.lock().unwrap_or_else(|p| p.into_inner());
    std::env::remove_var(FREE);
    std::env::remove_var(FAIL);
    g
}

fn flags(function: &str) -> Vec<String> {
    [
        "--function",
        function,
        "--key",
        "currency=currency:string",
        "--key",
        "date=date:date",
        "--value",
        "rate:number",
        "--unit",
        "1",
        "--licence",
        "CC-BY-4.0",
        "--summary",
        "Euro foreign exchange reference rates (a generated test table).",
        "--label",
        "fx reference",
        "--description",
        "Units of a currency per euro on a business day (a generated test table).",
        "--own",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn with(args: &[String], more: &[&str]) -> Vec<String> {
    let mut v = args.to_vec();
    v.extend(more.iter().map(|s| s.to_string()));
    v
}

fn fresh(dir: &Path, name: &str) -> PathBuf {
    let d = dir.join(name);
    std::fs::create_dir_all(&d).unwrap();
    publisher_home(&d)
}

fn store(home: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(home.join("store.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
}

fn versions_count(home: &Path) -> i64 {
    if !home.join("store.sqlite").exists() {
        return 0;
    }
    store(home).query_row("SELECT count(*) FROM versions", [], |r| r.get(0)).unwrap_or(0)
}

/// The time-free content of a store: each cell's id, arguments, value and licence, in a set.
fn cells_of(home: &Path) -> BTreeSet<String> {
    let c = store(home);
    let mut st = c.prepare("SELECT r.bytes FROM versions v JOIN receipts r ON r.hash = v.receipt_hash").unwrap();
    st.query_map([], |r| r.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|b| {
            let r = json::parse(&b.unwrap()).unwrap();
            let keep: Vec<(String, Value)> = ["cell", "value", "type", "licence"]
                .iter()
                .filter_map(|k| r.get(k).map(|v| (k.to_string(), v.clone())))
                .collect();
            String::from_utf8(Value::Object(keep).to_jcs()).unwrap()
        })
        .collect()
}

/// The receipts of a folder.
fn folder_receipts(folder: &Path) -> usize {
    snapshot(folder).keys().filter(|k| k.starts_with("receipts/") && k.ends_with(".json")).count()
}

/// The time-free cells of a folder's receipts.
fn folder_cells(folder: &Path) -> BTreeSet<String> {
    snapshot(folder)
        .into_iter()
        .filter(|(k, _)| k.starts_with("receipts/") && k.ends_with(".json"))
        .map(|(_, b)| {
            let r = json::parse(&b).unwrap();
            let keep: Vec<(String, Value)> = ["cell", "value", "type", "licence"]
                .iter()
                .filter_map(|k| r.get(k).map(|v| (k.to_string(), v.clone())))
                .collect();
            String::from_utf8(Value::Object(keep).to_jcs()).unwrap()
        })
        .collect()
}

fn stopped_prefix(done: usize, of: usize) -> String {
    format!(
        "import-table: stopped after {done} of {of} rows were published (chunks of 1,000); run the same command again to publish the rest. "
    )
}

// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn the_help_has_the_allow_chunks_line_as_the_owner_gave_it() {
    let _g = env_lock();
    let dir = TempDir::new("chunks-help");
    let home = fresh(dir.path(), "h");
    let (code, out, err) = dm(&home, &["import-table", "--help"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.lines().any(|l| l.trim() == HELP_LINE), "the help line, exactly: {out}");
    let usage_flags = out.lines().take(10).collect::<Vec<_>>().join("\n");
    assert!(usage_flags.contains("--allow-chunks"), "the usage synopsis names the flag: {usage_flags}");
}

#[test]
#[cfg(feature = "test-switches")]
fn the_memory_refusal_ends_with_the_allow_chunks_tail_on_publish_and_to_folder() {
    let _g = env_lock();
    let dir = TempDir::new("chunks-refusal");
    let csv = write_fx_csv(dir.path(), "fx.csv", 2_000, &[]);
    std::env::set_var(FREE, "1000000");
    let folder = dir.path().join("site");
    let routes: Vec<(&str, PathBuf, Vec<String>)> = vec![
        ("--publish", fresh(dir.path(), "p"), with(&flags(FN), &["--publish"])),
        ("--to-folder", fresh(dir.path(), "f"), with(&flags(FN_FOLDER), &["--to-folder", &path_str(&folder)])),
    ];
    for (route, home, args) in routes {
        let (code, out, err) = import(&home, &path_str(&csv), &args);
        assert_eq!(code, 1, "{route}\nstdout: {out}\nstderr: {err}");
        assert_eq!(
            err.trim_end(),
            "import-table: 2000 rows need about 0.0 GB of memory, 0.0 GB is free; split the table, or load it in chunks with --allow-chunks",
            "{route}"
        );
        assert_eq!(versions_count(&home), 0, "{route}: nothing published");
    }
    assert!(!folder.exists() || snapshot(&folder).is_empty(), "nothing in the folder");
}

#[test]
#[cfg(feature = "test-switches")]
fn allow_chunks_skips_the_refusal_and_loads_a_table_that_crosses_chunk_boundaries() {
    let _g = env_lock();
    let dir = TempDir::new("chunks-cross");
    let csv = write_fx_csv(dir.path(), "fx.csv", ROWS, &[]);
    // The reference: the same table without the flag (memory seam unset), and the same with the flag, memory "full".
    let plain = fresh(dir.path(), "plain");
    let (code, out, err) = import(&plain, &path_str(&csv), &with(&flags(FN), &["--publish"]));
    assert_eq!(code, 0, "plain\nstdout: {out}\nstderr: {err}");
    assert_eq!(versions_count(&plain), ROWS as i64);

    std::env::set_var(FREE, "1000000");
    let chunked = fresh(dir.path(), "chunked");
    let (code, out, err) = import(&chunked, &path_str(&csv), &with(&flags(FN), &["--publish", "--allow-chunks"]));
    assert_eq!(code, 0, "--publish --allow-chunks\nstdout: {out}\nstderr: {err}");
    let report = import_report(&out);
    assert_eq!(count(&report, "written"), ROWS, "the counts are added up across the three chunks");
    assert_eq!(count(&report, "unchanged"), 0);
    assert_eq!(versions_count(&chunked), ROWS as i64, "one version a row");
    assert_eq!(cells_of(&chunked), cells_of(&plain), "the cells equal those of a load without the flag");
    let bound = |h: &Path| -> Vec<(String, String)> {
        let c = store(h);
        let mut st = c.prepare("SELECT fn_name, fn_hash FROM name_bindings ORDER BY fn_name").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(bound(&chunked), bound(&plain), "one binding, the same function");
    assert!(bound(&chunked).iter().any(|(n, _)| n == FN_FULL), "{:?}", bound(&chunked));

    // The folder route, with the same flag.
    std::env::remove_var(FREE);
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let site_plain = dir.path().join("site-plain");
    let args = with(&flags(FN_FOLDER), &["--signing-key", &path_str(&key)]);
    let (code, out, err) =
        import(&fresh(dir.path(), "fp"), &path_str(&csv), &with(&args, &["--to-folder", &path_str(&site_plain)]));
    assert_eq!(code, 0, "folder plain\nstdout: {out}\nstderr: {err}");
    std::env::set_var(FREE, "1000000");
    let site = dir.path().join("site-chunked");
    let (code, out, err) = import(
        &fresh(dir.path(), "fc"),
        &path_str(&csv),
        &with(&args, &["--to-folder", &path_str(&site), "--allow-chunks"]),
    );
    assert_eq!(code, 0, "--to-folder --allow-chunks\nstdout: {out}\nstderr: {err}");
    assert_eq!(count(&import_report(&out), "written"), ROWS);
    assert_eq!(folder_receipts(&site), ROWS);
    assert_eq!(folder_cells(&site), folder_cells(&site_plain), "the folder's cells equal those without the flag");
    let (code, _, err) = dm(&fresh(dir.path(), "chk"), &["check-folder", &path_str(&site)]);
    assert_eq!(code, 0, "the chunked folder verifies: {err}");
}

#[test]
#[cfg(feature = "test-switches")]
fn a_failure_part_way_leaves_the_published_chunks_and_a_rerun_finishes_without_duplicates() {
    let _g = env_lock();
    let dir = TempDir::new("chunks-fail");
    let csv = write_fx_csv(dir.path(), "fx.csv", ROWS, &[]);
    let plain = fresh(dir.path(), "plain");
    let (code, out, err) = import(&plain, &path_str(&csv), &with(&flags(FN), &["--publish"]));
    assert_eq!(code, 0, "{out}{err}");

    // --publish: the third chunk fails, so 2,000 rows are published.
    let home = fresh(dir.path(), "chunked");
    let args = with(&flags(FN), &["--publish", "--allow-chunks"]);
    std::env::set_var(FAIL, "3");
    let (code, out, err) = import(&home, &path_str(&csv), &args);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    let prefix = stopped_prefix(2_000, ROWS);
    let line = err.trim_end();
    assert!(line.starts_with(&prefix), "the owner's text:\nwant: {prefix}<cause>\n got: {line}");
    let cause = &line[prefix.len()..];
    assert!(cause.contains("injected fault"), "the cause follows: {cause}");
    assert!(!out.contains("\"written\""), "no report of a finished load: {out}");
    assert_eq!(versions_count(&home), 2_000, "the rows already published stay");
    assert!(
        std::fs::read_dir(&home)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with("import-table-")),
        "the run's own files are removed"
    );

    // The same command again finishes it.
    std::env::remove_var(FAIL);
    let (code, out, err) = import(&home, &path_str(&csv), &args);
    assert_eq!(code, 0, "rerun\nstdout: {out}\nstderr: {err}");
    let report = import_report(&out);
    assert_eq!((count(&report, "written"), count(&report, "unchanged")), (500, 2_000), "{out}");
    assert_eq!(versions_count(&home), ROWS as i64, "no duplicates");
    assert_eq!(cells_of(&home), cells_of(&plain), "the final cells equal those of a load without the flag");
    // And a third run changes nothing.
    let (code, out, err) = import(&home, &path_str(&csv), &args);
    assert_eq!(code, 0, "{err}");
    assert_eq!(count(&import_report(&out), "written"), 0);
    assert_eq!(versions_count(&home), ROWS as i64);

    // A failure of the second chunk: exactly one chunk of 1,000 stays (the chunk size is 1,000).
    let home2 = fresh(dir.path(), "chunked2");
    std::env::set_var(FAIL, "2");
    let (code, _, err) = import(&home2, &path_str(&csv), &args);
    assert_eq!(code, 1, "{err}");
    assert!(err.trim_end().starts_with(&stopped_prefix(1_000, ROWS)), "{err}");
    assert_eq!(versions_count(&home2), 1_000);
}

#[test]
#[cfg(feature = "test-switches")]
fn a_failure_part_way_on_to_folder_leaves_the_chunks_and_a_rerun_finishes() {
    let _g = env_lock();
    let dir = TempDir::new("chunks-fail-folder");
    let csv = write_fx_csv(dir.path(), "fx.csv", ROWS, &[]);
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let base = with(&flags(FN_FOLDER), &["--signing-key", &path_str(&key)]);
    let plain_site = dir.path().join("plain");
    let (code, out, err) =
        import(&fresh(dir.path(), "a"), &path_str(&csv), &with(&base, &["--to-folder", &path_str(&plain_site)]));
    assert_eq!(code, 0, "{out}{err}");

    let site = dir.path().join("site");
    let args = with(&base, &["--to-folder", &path_str(&site), "--allow-chunks"]);
    let home = fresh(dir.path(), "b");
    std::env::set_var(FAIL, "3");
    let (code, out, err) = import(&home, &path_str(&csv), &args);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    let prefix = stopped_prefix(2_000, ROWS);
    assert!(err.trim_end().starts_with(&prefix) && err.contains("injected fault"), "{err}");
    assert_eq!(folder_receipts(&site), 2_000, "the rows already published stay");
    let (code, _, err) = dm(&home, &["check-folder", &path_str(&site)]);
    assert_eq!(code, 0, "what stayed is a folder that verifies: {err}");

    std::env::remove_var(FAIL);
    let (code, out, err) = import(&home, &path_str(&csv), &args);
    assert_eq!(code, 0, "rerun\nstdout: {out}\nstderr: {err}");
    let report = import_report(&out);
    assert_eq!((count(&report, "written"), count(&report, "unchanged")), (500, 2_000), "{out}");
    assert_eq!(folder_receipts(&site), ROWS, "no duplicates");
    assert_eq!(folder_cells(&site), folder_cells(&plain_site), "the final cells equal those without the flag");
}
