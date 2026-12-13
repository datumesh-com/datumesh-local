//! `import-table` refuses a table that will not fit in memory (datumesh-local 0.6.1; planner 2026-12-13-10, build's
//! ESTIMATE-streaming-import.md, "The refusal"). Written before the code.
//!
//! `--publish` and `--to-folder` hold the whole table in memory while publishing (about 7.7 KB a row, measured: 2.3 GiB
//! at 300,000 rows). Once the loader has written the body file the accepted row count is known; the estimated need is
//! rows x 8 KB, the free memory is the container's limit minus its use (cgroup v2 `memory.max` and `memory.current`, or
//! v1 `memory.limit_in_bytes` and `memory.usage_in_bytes`), else `MemAvailable`. A table that needs more than is free is
//! REFUSED under the existing refusal path (exit 1, `import-table: ...` on stderr, no new code, flag or variable):
//! the text says the GB needed, the GB free, and to split the table. Nothing is published, the run's files are removed.
//! `--out` streams and is never refused.
//!
//! The heavy test is `#[ignore]`d and needs a container with a memory limit:
//!
//! ```text
//! NOPG=1 MEM=3g IMAGE=fi-rust-tools:1.99 /root/datumesh-libs/cargo-fi.sh /root/datumesh-libs/datumesh-local-fi \
//!     test --all-features --test import_table_061_memory -- --ignored --nocapture
//! ```
//!
//! Without the code, that run is killed by the operating system (the table needs about 1.5 times the container's free
//! memory); with it, the run exits 1 with the refusal. With no container limit the test says so and returns: it will not
//! load a table that could take the host down.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/fx_table.rs"]
mod fx_table;
#[path = "support/table_import.rs"]
mod table_import;

use std::path::{Path, PathBuf};

use common::TempDir;
use files_host::publisher_home;
use fx_table::write_fx_csv;
use table_import::{count, import, import_report, path_str};

/// The estimate's constant: bytes a row needs while it is published (measured 7.7 KB, with a margin).
const BYTES_A_ROW: u64 = 8 * 1024;
/// The rows a run reads when no `--limit` is given.
const DEFAULT_MAX_ROWS: u64 = 1_000_000;
const FN: &str = "local/fx/memory";
const FN_FULL: &str = "local.invalid/fx/memory";
/// For the folder route: a function of a rooted namespace (the folder is for the host of the function's namespace).
const FN_FOLDER: &str = "example.org/fx/memory";

/// The description of the table, the publisher's own, times left to the run (as in piece3_fast_import.rs).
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

/// A home of its own with the default configuration.
fn fresh(dir: &Path, name: &str) -> PathBuf {
    let d = dir.join(name);
    std::fs::create_dir_all(&d).unwrap();
    publisher_home(&d)
}

/// The number of stored versions in a home (0 when there is no store yet, or no versions table).
fn versions_count(home: &Path) -> i64 {
    let p = home.join("store.sqlite");
    if !p.exists() {
        return 0;
    }
    let c = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    c.query_row("SELECT count(*) FROM versions", [], |r| r.get(0)).unwrap_or(0)
}

/// Files a run leaves behind in a directory tree (its `import-table-<pid>.body` and `.jsonl`, any `.partial`).
fn leftovers(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                stack.push(p);
            } else if name.starts_with("import-table-") || name.ends_with(".partial") {
                found.push(p);
            }
        }
    }
    found
}

// ---------------------------------------------------------------------------------------------------------------------
// What the container allows, read as the code reads it

fn number(path: &str) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// (limit, free) in bytes of the container's memory limit: cgroup v2, else v1. None when there is no limit.
fn container_free() -> Option<(u64, u64)> {
    let v2 = number("/sys/fs/cgroup/memory.max").zip(number("/sys/fs/cgroup/memory.current"));
    let v1 = number("/sys/fs/cgroup/memory/memory.limit_in_bytes")
        .zip(number("/sys/fs/cgroup/memory/memory.usage_in_bytes"));
    // v1 reports "no limit" as a huge number (about 2^63); take it as none.
    let (limit, used) = v2.or(v1.filter(|(l, _)| *l < (1u64 << 60)))?;
    Some((limit, limit.saturating_sub(used)))
}

/// The count of the container's out-of-memory kills (cgroup v2 `memory.events`), when readable.
fn oom_kills() -> Option<u64> {
    let text = std::fs::read_to_string("/sys/fs/cgroup/memory.events").ok()?;
    text.lines().find_map(|l| l.strip_prefix("oom_kill ")?.trim().parse().ok())
}

/// Every "<number> GB" figure of a text, in order (the number may carry a decimal point).
fn gb_figures(text: &str) -> Vec<f64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut found = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let (num, unit_here) = match w.strip_suffix("GB").or_else(|| w.strip_suffix("GiB")) {
            Some(n) if !n.is_empty() => (n.to_string(), true),
            _ => (String::new(), false),
        };
        if unit_here {
            if let Ok(x) = num.trim_matches(|c: char| !c.is_ascii_digit() && c != '.').parse() {
                found.push(x);
            }
        } else if i > 0 && (*w == "GB" || *w == "GiB" || w.starts_with("GB") || w.starts_with("GiB")) {
            if let Ok(x) = words[i - 1].trim_matches(|c: char| !c.is_ascii_digit() && c != '.').parse() {
                found.push(x);
            }
        }
    }
    found
}

// =====================================================================================================================

#[test]
#[ignore = "heavy: needs a container with a memory limit; see the module comment for the command"]
fn a_table_that_will_not_fit_is_refused_on_publish_and_to_folder_not_killed_and_out_still_works() {
    let Some((limit, free)) = container_free() else {
        println!("no container memory limit can be read (cgroup memory.max / memory.limit_in_bytes): not run");
        return;
    };
    let rows = (free as f64 * 1.5 / BYTES_A_ROW as f64).ceil() as u64;
    println!("container limit {limit} B, free {free} B: {rows} rows at {BYTES_A_ROW} B each");
    assert!(rows > 1_000, "the container has too little memory to size a table from ({free} B free)");
    let oom_before = oom_kills();

    let dir = TempDir::new("mem-refusal");
    let csv = write_fx_csv(dir.path(), "fx.csv", rows as usize, &[]);
    let limit_flag: Vec<&str> =
        if rows > DEFAULT_MAX_ROWS { vec!["--limit", Box::leak(rows.to_string().into_boxed_str())] } else { vec![] };

    // The two routes that publish the whole lines file in one call.
    let publish_home = fresh(dir.path(), "publish");
    let folder_home = fresh(dir.path(), "folder");
    let folder = dir.path().join("site");
    let folder_arg = path_str(&folder);
    let routes: Vec<(&str, &Path, Vec<String>)> = vec![
        ("--publish", &publish_home, with(&with(&flags(FN), &["--publish"]), &limit_flag)),
        (
            "--to-folder",
            &folder_home,
            with(&with(&flags(FN_FOLDER), &["--to-folder", folder_arg.as_str()]), &limit_flag),
        ),
    ];
    for (route, home, args) in &routes {
        let (code, out, err) = import(home, &path_str(&csv), args);
        // The process was not killed: we are here, and the container's kill counter did not move.
        assert_ne!(
            code,
            0,
            "{route}: a table of {rows} rows needs about {} B, {free} B are free\nstdout: {out}",
            rows * BYTES_A_ROW
        );
        assert_eq!(code, 1, "{route}: the existing refusal path exits 1\nstdout: {out}\nstderr: {err}");
        assert!(err.starts_with("import-table: "), "{route}: under the existing refusal path: {err}");
        let figures = gb_figures(&err);
        assert!(figures.len() >= 2, "{route}: the GB needed and the GB free, as figures: {err}");
        let needed_gb = (rows * BYTES_A_ROW) as f64 / 1e9;
        let free_gb = free as f64 / 1e9;
        // Needed is the larger figure and about rows x 8 KB (a GB of 10^9 or 2^30 bytes, to one decimal); free is about the free memory.
        let near = |x: f64, want: f64| x >= want * 0.85 / 1.074 - 0.1 && x <= want * 1.15 + 0.1;
        assert!(figures.iter().any(|x| near(*x, needed_gb)), "{route}: GB needed ~ {needed_gb:.1}: {err}");
        assert!(figures.iter().any(|x| near(*x, free_gb)), "{route}: GB free ~ {free_gb:.1}: {err}");
        let lower = err.to_lowercase();
        assert!(lower.contains("need"), "{route}: says what is needed: {err}");
        assert!(lower.contains("free"), "{route}: says what is free: {err}");
        assert!(lower.contains("split the table"), "{route}: says to split the table: {err}");
        assert!(out.trim().is_empty() || !out.contains("\"written\""), "{route}: no report of a write: {out}");
        // Nothing is published, nothing is left behind.
        assert_eq!(versions_count(home), 0, "{route}: the store has no cells of {FN_FULL}");
        assert!(leftovers(home).is_empty(), "{route}: files left in the home: {:?}", leftovers(home));
        if *route == "--to-folder" {
            assert!(!folder.exists() || leftovers(&folder).is_empty(), "{route}: files left in the folder");
            let published = std::fs::read_dir(&folder).map(|d| d.count()).unwrap_or(0);
            assert_eq!(published, 0, "{route}: the folder has nothing in it");
        }
    }
    assert_eq!(oom_kills(), oom_before, "the container's kernel killed nothing");

    // `--out` streams: the same table, the same flags, is not refused, and the file has its rows.
    let out_home = fresh(dir.path(), "out");
    let lines = dir.path().join("fx.jsonl");
    let args = with(&with(&flags(FN), &["--out", path_str(&lines).as_str()]), &limit_flag);
    let (code, out, err) = import(&out_home, &path_str(&csv), &args);
    assert_eq!(code, 0, "--out is not refused\nstdout: {out}\nstderr: {err}");
    assert_eq!(count(&import_report(&out), "written"), rows as usize, "--out wrote every row");
    assert_eq!(oom_kills(), oom_before, "the container's kernel killed nothing");
}

/// A small table, far under any limit, still publishes on both routes that publish (the refusal must not
/// misfire: free memory is read as the code reads it, and 2,000 rows need about 16 MB).
#[test]
fn a_small_table_still_publishes_on_publish_and_to_folder() {
    let dir = TempDir::new("mem-small");
    let n = 2_000;
    let csv = write_fx_csv(dir.path(), "fx.csv", n, &[]);

    let home = fresh(dir.path(), "publish");
    let (code, out, err) = import(&home, &path_str(&csv), &with(&flags(FN), &["--publish"]));
    assert_eq!(code, 0, "--publish\nstdout: {out}\nstderr: {err}");
    assert_eq!(count(&import_report(&out), "written"), n);
    assert_eq!(versions_count(&home), n as i64, "one version a row");
    assert!(leftovers(&home).is_empty(), "files left in the home: {:?}", leftovers(&home));

    let home = fresh(dir.path(), "folder");
    let folder = dir.path().join("site");
    let (code, out, err) =
        import(&home, &path_str(&csv), &with(&flags(FN_FOLDER), &["--to-folder", path_str(&folder).as_str()]));
    assert_eq!(code, 0, "--to-folder\nstdout: {out}\nstderr: {err}");
    assert_eq!(count(&import_report(&out), "written"), n);
    assert!(folder.exists(), "the folder was written");
}
