//! Piece 3: a fast `import-table --publish` into the local mesh (CONTRACT-piece3-store-batch.md; the planner's ruling
//! of 13 Dec, section 1). Local opens the store's write batch around its own import, in groups of up to 10,000 cells,
//! and keeps calling the http crate's publish code (`Resolver::publish_cells`, `publish_stored_with`) unchanged. No new
//! flag, no new name; the command's flags and output are unchanged.
//!
//! * **The equality check.** One 10,000-row table (fx_reference-shaped: two keys and a unit), the same key: the new
//!   path (`import-table --publish`) against the old one, run here with the crates that do not change: the same lines
//!   published by `datumesh_http::publish::publish_stored_with` into a plain store, one call per put, at the new run's
//!   instant (a fixed clock). Every receipt byte for byte, every version (cell, tx, recorded time, order number) in the
//!   file's order, the binding, the descriptor; every receipt verifies; every value reads back. The time-free part (the
//!   cells and values in order, and the printed reports) is also pinned by golden files made from v0.6.0 (13b6daf)
//!   before the change (`DATUMESH_FI_BLESS=1` rewrites them; only ever on v0.6.0).
//! * **Whole groups.** A reader in another process during an import of 25,000 rows sees 0, 10,000, 20,000 or 25,000
//!   cells (receipts and versions alike), never a count in between, and the binding only with the first group.
//! * **Crash safety.** An import killed after its first group leaves whole groups only, every cell present verifies,
//!   and a rerun of the same file writes the rest and reports the others as unchanged.
//! * **The binding case.** A file that binds the function and then publishes its cells, in one group: all or nothing.
//! * **The measure** (`#[ignore]`): cells per second at `DATUMESH_FI_ROWS` rows (100,000 by default), in a release build.
//!
//! Before the change (v0.6.0): the equality check and the unchanged output pass (they pin today's behaviour); whole
//! groups, crash safety and the binding case fail (each cell is its own transaction).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/fx_table.rs"]
mod fx_table;
#[path = "support/table_import.rs"]
mod table_import;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use common::{ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_core::{Keys, Receipt};
use datumesh_http::publish::{publish_stored_with, PublishOptions};
use datumesh_store::SqliteStore;
use files_host::{dm, envelope, fixed_key, write_fixed_key};
use fx_table::{row, write_fx_csv};
use table_import::{count, import, import_report, path_str, scalar, str_of};

/// The function, as a user names it, and in full.
const FN: &str = "local/fx/reference";
const FN_FULL: &str = "local.invalid/fx/reference";
/// The group size of the ruling (a constant of local, not a setting).
const GROUP: usize = 10_000;

// ---------------------------------------------------------------------------------------------------------------------
// Homes, flags and the store as another program reads it

/// A home of its own with the fixed key (the same key in every home), its store and key document made.
fn home(dir: &Path, name: &str) -> PathBuf {
    let home = dir.join(name);
    datumesh_local::Config::in_dir(&home).unwrap();
    write_fixed_key(&home.join("machine.key"));
    drop(datumesh_local::Resolver::open(datumesh_local::Config::in_dir(&home).unwrap()).unwrap());
    home
}

fn store_path(home: &Path) -> PathBuf {
    home.join("store.sqlite")
}

/// The description of the table, without a target: the publisher's own data, times left to the run.
fn flags() -> Vec<String> {
    [
        "--function",
        FN,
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

fn publish_args() -> Vec<String> {
    let mut v = flags();
    v.push("--publish".into());
    v
}

/// A read-only connection to a home's store, as another program opens it.
fn reader(home: &Path) -> rusqlite::Connection {
    let c = rusqlite::Connection::open_with_flags(store_path(home), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    c.busy_timeout(Duration::from_secs(30)).unwrap();
    c
}

/// (receipts, versions, bindings of the function) in one read.
fn state(c: &rusqlite::Connection) -> (i64, i64, i64) {
    c.query_row(
        "SELECT (SELECT count(*) FROM receipts), (SELECT count(*) FROM versions),
                (SELECT count(*) FROM name_bindings WHERE fn_name = ?1)",
        [FN_FULL],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

/// A version as stored, with its receipt's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stored {
    seq: i64,
    cell_id: String,
    tx: String,
    recorded: Option<String>,
    receipt_hash: String,
    bytes: Vec<u8>,
}

/// Every version of a home's store, in insertion order.
fn versions(home: &Path) -> Vec<Stored> {
    let c = reader(home);
    let mut st = c
        .prepare(
            "SELECT v.seq, v.cell_id, v.tx, v.recorded, v.receipt_hash, r.bytes
             FROM versions v JOIN receipts r ON r.hash = v.receipt_hash ORDER BY v.seq",
        )
        .unwrap();
    st.query_map([], |r| {
        Ok(Stored {
            seq: r.get(0)?,
            cell_id: r.get(1)?,
            tx: r.get(2)?,
            recorded: r.get(3)?,
            receipt_hash: r.get(4)?,
            bytes: r.get(5)?,
        })
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// The rows of a query, each column as text (NULL as the empty text).
fn texts(home: &Path, sql: &str) -> Vec<Vec<String>> {
    let c = reader(home);
    let mut st = c.prepare(sql).unwrap();
    let n = st.column_count();
    st.query_map([], |r| {
        (0..n)
            .map(|i| {
                r.get::<_, rusqlite::types::Value>(i).map(|v| match v {
                    rusqlite::types::Value::Text(t) => t,
                    rusqlite::types::Value::Integer(i) => i.to_string(),
                    rusqlite::types::Value::Blob(b) => String::from_utf8_lossy(&b).into_owned(),
                    rusqlite::types::Value::Real(f) => f.to_string(),
                    rusqlite::types::Value::Null => String::new(),
                })
            })
            .collect::<rusqlite::Result<Vec<String>>>()
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// The keys of local.invalid as the home's store holds them (SPEC 10.1 verification).
fn local_keys(home: &Path) -> Keys {
    let doc: Vec<u8> = reader(home)
        .query_row("SELECT keydoc FROM namespaces WHERE host = ?1", [datumesh_local::LOCAL_HOST], |r| r.get(0))
        .unwrap();
    let mut keys = Keys::new();
    keys.insert_response(datumesh_local::LOCAL_HOST, 200, Some(&doc));
    keys
}

/// Every stored receipt verifies against the home's key document.
fn assert_all_verify(home: &Path, stored: &[Stored]) {
    let keys = local_keys(home);
    for s in stored {
        let out = datumesh_core::verify(&s.bytes, &keys, None, None);
        assert!(out.ok, "version {} ({}): the receipt verifies: {:?}", s.seq, s.cell_id, out.error());
    }
}

/// (currency, date, value) of a stored receipt.
fn row_of(bytes: &[u8]) -> (String, String, String) {
    let r = Receipt::from_json(bytes).unwrap();
    let arg = |k: &str| {
        r.cell().args.iter().find(|(n, _)| n.as_str() == k).and_then(|(_, a)| a.scalar()).unwrap().lexical().to_string()
    };
    (arg("currency"), arg("date"), r.value().lexical().to_string())
}

/// The versions are the table's rows `0..n`, in the file's order, one each.
fn assert_rows_in_order(stored: &[Stored], n: usize) {
    assert_eq!(stored.len(), n, "one version a row");
    for (i, s) in stored.iter().enumerate() {
        assert_eq!(row_of(&s.bytes), row(i, 0), "version {} is row {i} of the file", s.seq);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Golden files made from v0.6.0

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/piece3").join(name)
}

/// Compares `text` with the golden file `name`; with `DATUMESH_FI_BLESS=1`, writes it instead (v0.6.0 only).
fn golden(name: &str, text: &str) {
    let path = golden_path(name);
    if std::env::var("DATUMESH_FI_BLESS").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(text, want, "as v0.6.0 gave it ({})", path.display());
}

/// A command's output with the home's path written `<home>`.
fn printed(home: &Path, code: i32, out: &str, err: &str) -> String {
    let h = home.display().to_string();
    format!("exit {code}\n--- stdout\n{}--- stderr\n{}", out.replace(&h, "<home>"), err.replace(&h, "<home>"))
}

/// The time-free content of a store: each version's cell id and value, in order; and its digest.
fn listing_digest(stored: &[Stored]) -> String {
    let mut text = String::new();
    for s in stored {
        let (c, d, v) = row_of(&s.bytes);
        text.push_str(&format!("{} {c} {d} {v}\n", s.cell_id));
    }
    let digest: String = datumesh_core::sha256(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    format!("versions {}\nsha256 {digest}\n", stored.len())
}

// ---------------------------------------------------------------------------------------------------------------------
// The old path, run here with the crates that do not change

/// The lines `import-table --publish` hands to `publish_cells` for this table at `at` (the run's instant), with the
/// names in full (as `publish_cells` expands them), from `--out` with `--asof at --bound at`.
fn lines_at(dir: &Path, csv: &Path, at: &str) -> PathBuf {
    let out = dir.join("old-path-lines.jsonl");
    let maker = home(dir, "lines-maker");
    // `--out` takes the full name (only `--publish` expands `local/`): the lines are the same.
    let mut args = flags();
    table_import::set_flag(&mut args, "--function", FN_FULL);
    args.extend(["--asof".into(), at.into(), "--bound".into(), at.into(), "--out".into(), path_str(&out)]);
    let (code, o, e) = import(&maker, &path_str(csv), &args);
    assert_eq!(code, 0, "the lines\nstdout: {o}\nstderr: {e}");
    let text = std::fs::read_to_string(&out).unwrap();
    let full: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let expanded = l.replace(&format!("\"{FN}\""), &format!("\"{FN_FULL}\""));
            String::from_utf8(json::parse(expanded.as_bytes()).unwrap().to_jcs()).unwrap()
        })
        .collect();
    std::fs::write(&out, full.join("\n") + "\n").unwrap();
    out
}

/// Publishes `lines` into `home`'s store as v0.6.0 did after writing them: `publish_stored_with` on the store, no
/// batch, one transaction a put, the clock fixed at `at`.
fn old_path_publish(home: &Path, lines: &Path, at: &str) {
    let store = SqliteStore::open(store_path(home)).unwrap();
    let opts = PublishOptions { clock: ManualClock::new(at), backfill: None };
    let host = datumesh_local::LOCAL_HOST;
    publish_stored_with(&store, &fixed_key(), host, &[host.to_string()], lines, &opts).unwrap();
}

/// Names the first member of two receipts that differs, for a failure message.
fn first_difference(a: &[u8], b: &[u8]) -> String {
    let (va, vb) = (json::parse(a).unwrap(), json::parse(b).unwrap());
    if let (Value::Object(ma), Value::Object(mb)) = (&va, &vb) {
        for (k, x) in ma {
            let y = mb.iter().find(|(kb, _)| kb == k).map(|(_, y)| y);
            if y != Some(x) {
                let new = y.map_or("absent".into(), |y| String::from_utf8_lossy(&y.to_jcs()).into_owned());
                return format!("member {k}: old {} new {new}", String::from_utf8_lossy(&x.to_jcs()));
            }
        }
        for (k, _) in mb {
            if !ma.iter().any(|(ka, _)| ka == k) {
                return format!("member {k}: only in the new receipt");
            }
        }
    }
    "the bytes differ, no member does (the canonical form)".into()
}

// ---------------------------------------------------------------------------------------------------------------------
// The equality check, and the unchanged output

#[test]
fn ten_thousand_rows_by_the_new_path_equal_the_old_path_byte_for_byte() {
    let dir = TempDir::new("p3-equal");
    let csv = write_fx_csv(dir.path(), "fx.csv", GROUP, &[]);

    // The new path: the command as a user runs it.
    let new = home(dir.path(), "new");
    let (code, out, err) = import(&new, &path_str(&csv), &publish_args());
    assert_eq!(code, 0, "the import\nstdout: {out}\nstderr: {err}");
    golden("fx10000-first.txt", &printed(&new, code, &out, &err));
    let r = import_report(&out);
    assert_eq!((count(&r, "written"), count(&r, "unchanged")), (GROUP, 0));
    let got = versions(&new);
    assert_rows_in_order(&got, GROUP);
    golden("fx10000-versions.txt", &listing_digest(&got));
    let at = got[0].tx.clone();
    assert!(got.iter().all(|s| s.tx == at), "one instant for the run's cells");
    assert_all_verify(&new, &got);

    // The old path: the same lines at the same instant, with the same key, into a fresh store.
    let old = home(dir.path(), "old");
    let lines = lines_at(dir.path(), &csv, &at);
    old_path_publish(&old, &lines, &at);
    let want = versions(&old);
    assert_eq!(want.len(), got.len(), "as many versions");
    for (w, g) in want.iter().zip(&got) {
        assert_eq!(
            (&w.seq, &w.cell_id, &w.tx, &w.recorded, &w.receipt_hash),
            (&g.seq, &g.cell_id, &g.tx, &g.recorded, &g.receipt_hash),
            "the version: order number, cell, tx, recorded time and receipt"
        );
        assert!(w.bytes == g.bytes, "version {}: the receipt bytes: {}", w.seq, first_difference(&w.bytes, &g.bytes));
    }
    for (what, sql) in [
        ("the binding", "SELECT fn_name, tx, fn_hash FROM name_bindings ORDER BY fn_name, tx"),
        ("the descriptors", "SELECT fn_hash, bytes FROM descriptors ORDER BY fn_hash"),
        ("the cells", "SELECT cell_id, fn_hash FROM cells ORDER BY cell_id"),
        ("the receipts' asof", "SELECT hash, asof, tx FROM receipts ORDER BY hash"),
    ] {
        assert_eq!(texts(&new, sql), texts(&old, sql), "{what}");
    }

    // Every value reads back, through the command.
    for i in [0, 1, 29, 30, 4_999, GROUP - 1] {
        let (c, d, v) = row(i, 0);
        let call = format!(r#"{FN}(currency: "{c}", date: {d})"#);
        let (code, out, err) = dm(&new, &["get", &call]);
        assert_eq!(code, 0, "{call}\nstdout: {out}\nstderr: {err}");
        let env = envelope(&out);
        assert_eq!(str_of(&env, "outcome"), "ok", "{out}");
        assert_eq!(scalar(env.get("receipt").unwrap()).1, v, "{call}");
    }

    // A rerun with three values changed: three written, the rest unchanged, printed as before.
    let changed = write_fx_csv(dir.path(), "fx-changed.csv", GROUP, &[7, 5_000, GROUP - 1]);
    let (code, out, err) = import(&new, &path_str(&changed), &publish_args());
    assert_eq!(code, 0, "the rerun\nstdout: {out}\nstderr: {err}");
    golden("fx10000-changed.txt", &printed(&new, code, &out, &err));
    let r = import_report(&out);
    assert_eq!((count(&r, "written"), count(&r, "unchanged")), (3, GROUP - 3));
    assert_eq!(versions(&new).len(), GROUP + 3);
}

// ---------------------------------------------------------------------------------------------------------------------
// Another process: the reader, and the importer that is killed

const READER_HOME: &str = "DATUMESH_FI_READER_HOME";
const IMPORT_HOME: &str = "DATUMESH_FI_IMPORT_HOME";
const IMPORT_CSV: &str = "DATUMESH_FI_IMPORT_CSV";

/// The reader process: reads (receipts, versions, bindings) in one read, as fast as it can, until the stop file
/// appears; writes every distinct state it saw. A no-op in an ordinary run.
#[test]
fn piece3_child_reader() {
    let Ok(home) = std::env::var(READER_HOME) else { return };
    let home = PathBuf::from(home);
    let c = reader(&home);
    std::fs::write(home.join("reader-ready"), "").unwrap();
    let mut seen = BTreeSet::new();
    loop {
        let stop = home.join("reader-stop").exists();
        seen.insert(state(&c));
        if stop {
            break;
        }
    }
    let text: Vec<String> = seen.iter().map(|(r, v, b)| format!("{r} {v} {b}")).collect();
    std::fs::write(home.join("reader-seen.txt"), text.join("\n")).unwrap();
}

/// The importer process: `import-table <csv> ... --publish` into the home. A no-op in an ordinary run.
#[test]
fn piece3_child_import() {
    let (Ok(home), Ok(csv)) = (std::env::var(IMPORT_HOME), std::env::var(IMPORT_CSV)) else { return };
    let (code, out, err) = import(Path::new(&home), &csv, &publish_args());
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
}

fn child(test: &str, envs: &[(&str, &Path)]) -> std::process::Child {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", test, "--nocapture", "--test-threads=1"]);
    for (k, v) in envs {
        c.env(k, v);
    }
    c.spawn().unwrap()
}

/// Runs `import-table --publish` of `csv` into `home` here, with a reader process watching the store; the states it
/// saw and the command's output.
fn import_watched(home: &Path, csv: &Path) -> (Vec<(i64, i64, i64)>, (i32, String, String)) {
    let mut watcher = child("piece3_child_reader", &[(READER_HOME, home)]);
    let t = Instant::now();
    while !home.join("reader-ready").exists() {
        assert!(t.elapsed() < Duration::from_secs(60), "the reader started");
        std::thread::sleep(Duration::from_millis(10));
    }
    let result = import(home, &path_str(csv), &publish_args());
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(home.join("reader-stop"), "").unwrap();
    assert!(watcher.wait().unwrap().success(), "the reader ran");
    let text = std::fs::read_to_string(home.join("reader-seen.txt")).unwrap();
    let seen = text
        .lines()
        .map(|l| {
            let n: Vec<i64> = l.split(' ').map(|x| x.parse().unwrap()).collect();
            (n[0], n[1], n[2])
        })
        .collect();
    (seen, result)
}

#[test]
fn a_reader_in_another_process_sees_whole_groups_only() {
    let dir = TempDir::new("p3-groups");
    let csv = write_fx_csv(dir.path(), "fx.csv", 25_000, &[]);
    let h = home(dir.path(), "home");
    let (seen, (code, out, err)) = import_watched(&h, &csv);
    assert_eq!(code, 0, "the import\nstdout: {out}\nstderr: {err}");
    golden("fx25000-first.txt", &printed(&h, code, &out, &err));
    let allowed = [(0, 0, 0), (10_000, 10_000, 1), (20_000, 20_000, 1), (25_000, 25_000, 1)];
    for s in &seen {
        assert!(allowed.contains(s), "the reader saw {s:?}: only whole groups, the binding with the first; all: {seen:?}");
    }
    assert!(seen.contains(&(25_000, 25_000, 1)), "the reader saw the end: {seen:?}");
    let stored = versions(&h);
    assert_rows_in_order(&stored, 25_000);
    assert_all_verify(&h, &stored);
}

#[test]
fn a_file_that_binds_the_function_and_publishes_its_cells_is_one_group() {
    let dir = TempDir::new("p3-binding");
    let n = 2_500;
    let csv = write_fx_csv(dir.path(), "fx.csv", n, &[]);
    let h = home(dir.path(), "home");
    let (seen, (code, out, err)) = import_watched(&h, &csv);
    assert_eq!(code, 0, "the import\nstdout: {out}\nstderr: {err}");
    let r = import_report(&out);
    assert_eq!(count(&r, "written"), n);
    let all = (n as i64, n as i64, 1);
    for s in &seen {
        assert!(*s == (0, 0, 0) || *s == all, "the binding and its cells together, or nothing: {s:?}; all: {seen:?}");
    }
    assert!(seen.contains(&all), "the reader saw the end: {seen:?}");
    let (c, d, v) = row(n - 1, 0);
    let (code, out, err) = dm(&h, &["get", &format!(r#"{FN}(currency: "{c}", date: {d})"#)]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(scalar(envelope(&out).get("receipt").unwrap()).1, v);
}

#[test]
fn an_import_killed_midway_leaves_whole_groups_and_a_rerun_writes_the_rest() {
    let dir = TempDir::new("p3-crash");
    let n = 25_000usize;
    let csv = write_fx_csv(dir.path(), "fx.csv", n, &[]);
    let h = home(dir.path(), "home");
    let watch = reader(&h);
    let mut importer = child("piece3_child_import", &[(IMPORT_HOME, &h), (IMPORT_CSV, &csv)]);
    // Killed as soon as anything is committed.
    let t = Instant::now();
    loop {
        if state(&watch).1 > 0 {
            importer.kill().unwrap();
            break;
        }
        if let Some(status) = importer.try_wait().unwrap() {
            panic!("the importer ended ({status}) before anything was seen: nothing to test");
        }
        assert!(t.elapsed() < Duration::from_secs(600), "something committed within 10 minutes");
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = importer.wait();
    drop(watch);
    let (receipts, kept, bindings) = state(&reader(&h));
    assert!(kept < n as i64, "killed mid-way: the import had not finished ({kept} of {n})");
    assert_eq!(kept % GROUP as i64, 0, "whole groups only: {kept} versions");
    assert_eq!((receipts, bindings), (kept, 1), "receipts with their versions, the binding with the first group");
    let stored = versions(&h);
    assert_rows_in_order(&stored, kept as usize);
    assert_all_verify(&h, &stored);

    // The rerun of the same file writes the rest; the others are unchanged.
    let (code, out, err) = import(&h, &path_str(&csv), &publish_args());
    assert_eq!(code, 0, "the rerun\nstdout: {out}\nstderr: {err}");
    let r = import_report(&out);
    assert_eq!((count(&r, "written"), count(&r, "unchanged")), (n - kept as usize, kept as usize));
    let stored = versions(&h);
    assert_rows_in_order(&stored, n);
    assert_all_verify(&h, &stored);
}

// ---------------------------------------------------------------------------------------------------------------------
// The measure (not in the normal suite)

/// Cells per second of `import-table --publish` into a fresh home: `DATUMESH_FI_ROWS` rows (default 100,000). Run in a
/// release build, alone: `cargo test --release --test piece3_fast_import -- --ignored --nocapture piece3_measure`.
#[test]
#[ignore]
fn piece3_measure_cells_per_second() {
    let n: usize = std::env::var("DATUMESH_FI_ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(100_000);
    let dir = TempDir::new("p3-measure");
    let csv = write_fx_csv(dir.path(), "fx.csv", n, &[]);
    let h = home(dir.path(), "home");
    let t = Instant::now();
    let (code, out, err) = import(&h, &path_str(&csv), &publish_args());
    let secs = t.elapsed().as_secs_f64();
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(count(&import_report(&out), "written"), n);
    println!("piece3 measure: {n} cells in {secs:.1} s: {:.0} cells/s", n as f64 / secs);
}
