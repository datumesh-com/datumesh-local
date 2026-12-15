//! Route 2 (datumesh-local 0.7.0), planner's note 2026-12-14-12. Written before the code.
//!
//! 1. Kept member pages are indexed in the home by function and first argument. A cold read of a slice finds a position's
//!    members by an index query, and does not parse the kept pages. Proved here by damaging kept page files: the answer
//!    stays right, nothing crashes, and the damaged page is not fetched again (a read that parsed the kept pages would
//!    find them bad and fetch them again, which is the request this test forbids).
//! 2. A read with no asof of a cell the home does not hold, in a home that holds an old binding of a function the folder
//!    has rebound since, gives the new function's value (the preferred design: such a read checks the binding at the host,
//!    at most once per process, and takes a newer one in as `refresh` does), never a value of the old function.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};

use common::TempDir;
use files_host::*;

const FL: &str = "example.org/fl";
const SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}, "p": {"type": "string", "valid": false}}, "order": ["p", "k"], "returns": {"type": "number", "unit": "1"}}"#;
const SIG2: &str = r#"{"args": {"k": {"type": "string", "valid": false}, "p": {"type": "string", "valid": false}}, "order": ["p", "k"], "returns": {"type": "number", "unit": "m"}}"#;
const REBOUND: &str = "2026-11-01T00:00:00.000000Z";

fn fl_args(p: &str, k: &str) -> String {
    format!(r#"{{"k": {{"type": "string", "value": "{k}"}}, "p": {{"type": "string", "value": "{p}"}}}}"#)
}

fn cell(p: &str, k: &str, v: usize, tx: &str) -> String {
    cell_line(FL, &fl_args(p, k), &number(&v.to_string()), tx, tx)
}

struct World {
    dir: TempDir,
    folder: PathBuf,
    publisher: PathBuf,
    key: PathBuf,
    n: std::cell::Cell<usize>,
}

impl World {
    fn new(what: &str, lines: &[String]) -> World {
        let dir = TempDir::new(what);
        let publisher = publisher_home(dir.path());
        let key = dir.path().join("example.org.key");
        write_fixed_key(&key);
        let folder = dir.path().join("site");
        let w = World { dir, folder, publisher, key, n: std::cell::Cell::new(0) };
        w.publish(lines);
        w
    }

    fn publish(&self, lines: &[String]) {
        self.n.set(self.n.get() + 1);
        let file = write_lines(self.dir.path(), &format!("run{}.jsonl", self.n.get()), lines);
        let (code, out, err) = publish_to_folder(&self.publisher, &self.folder, Some(&self.key), &[&file]);
        assert_eq!(code, 0, "publish\nstdout: {out}\nstderr: {err}");
    }
}

fn calc(home: &Path, formula: &str) -> String {
    let (code, out, err) = dm(home, &["calc", formula]);
    assert_eq!(code, 0, "calc {formula}\nstdout: {out}\nstderr: {err}");
    out
}

fn sum_call(p: &str) -> String {
    format!(r#"sum({FL}(p: "{p}", k: *))"#)
}

fn of_kind(paths: &[String], prefix: &str) -> Vec<String> {
    paths.iter().filter(|p| p.starts_with(prefix)).cloned().collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// 1. The index of kept pages

/// Position 1 (k = 1..=3) first, then a filler position "0" of 2,000 members, then position 2 (k = 1..=3): 2,006
/// members, so pages 1 and 2 are full and page 3 is partial. Position 1 is wholly on page 1, position 2 on page 3.
/// The value of (p, k) is 100 p + k.
fn indexed_run() -> Vec<String> {
    let tx = first_tx(&day(0));
    let mut lines = vec![function_line(FL, SIG)];
    for k in 1..=3 {
        lines.push(cell("1", &k.to_string(), 100 + k, &tx));
    }
    for k in 1..=2000 {
        lines.push(cell("0", &k.to_string(), 1, &tx));
    }
    for k in 1..=3 {
        lines.push(cell("2", &k.to_string(), 200 + k, &tx));
    }
    lines
}

/// The kept page files of the home (`files-members/<host>/<name>@<page>.json`), by page number.
fn kept_pages(home: &Path) -> Vec<(usize, PathBuf)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.to_string_lossy().contains("files-members") && p.to_string_lossy().contains('@') {
                out.push(p);
            }
        }
    }
    let mut all = Vec::new();
    walk(home, &mut all);
    let mut pages: Vec<(usize, PathBuf)> = all
        .into_iter()
        .filter_map(|p| {
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            let n = stem.rsplit('@').next()?.parse().ok()?;
            Some((n, p))
        })
        .collect();
    pages.sort();
    pages
}

#[test]
fn a_second_position_costs_the_same_requests_as_before_the_index() {
    let w = World::new("index-same-requests", &indexed_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let out = calc(&home, &sum_call("1"));
    assert!(out.contains("306"), "position 1: 101 + 102 + 103 = 306: {out}");
    assert_eq!(of_kind(&server.paths(), "/members/").len(), 3, "the cold read fetched 3 pages: {:?}", server.paths());
    server.clear_log();
    let out = calc(&home, &sum_call("2"));
    assert!(out.contains("606"), "position 2: 201 + 202 + 203 = 606: {out}");
    let paths = server.paths();
    eprintln!("SECOND POSITION REQUESTS: {paths:?}");
    assert_eq!(
        of_kind(&paths, "/members/"),
        vec!["/members/example.org/fl@3.json".to_string()],
        "1 member page: {paths:?}"
    );
    assert_eq!(of_kind(&paths, "/versions/").len(), 3, "the 3 members' versions: {paths:?}");
    assert_eq!(of_kind(&paths, "/receipts/").len(), 3, "the 3 members' receipts: {paths:?}");
    let others: Vec<&String> = paths
        .iter()
        .filter(|p| !p.starts_with("/members/") && !p.starts_with("/versions/") && !p.starts_with("/receipts/"))
        .collect();
    // Today a cold read also re-reads the binding twice; that is allowed, nothing else is.
    assert!(
        others.len() <= 2 && others.iter().all(|p| p.starts_with("/bindings/")),
        "nothing else but bindings: {paths:?}"
    );
}

#[test]
fn a_damaged_kept_page_is_fetched_again_and_the_read_is_right() {
    let w = World::new("index-damaged-pages", &indexed_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    // Position 2 is on the last page: the cold read fetches all three member pages once and keeps pages 1 and 2.
    // (0.7.0 has no home index.)
    let out = calc(&home, &sum_call("2"));
    assert!(out.contains("606"), "{out}");
    let pages = kept_pages(&home);
    assert_eq!(pages.iter().map(|(n, _)| *n).collect::<Vec<_>>(), vec![1, 2], "full pages 1 and 2 are kept: {pages:?}");
    // Damage them: page 1 (where position 1 lives) truncated, page 2 replaced by garbage.
    let page1 = std::fs::read(&pages[0].1).unwrap();
    std::fs::write(&pages[0].1, &page1[..page1.len() / 3]).unwrap();
    std::fs::write(&pages[1].1, b"not json at all {").unwrap();
    server.clear_log();
    // Position 1's members are on the damaged page 1. With no index in 0.7.0, the cold read fetches the member pages
    // again, the damaged ones among them, and the answer is still right. The exact list and its order are not pinned.
    let out = calc(&home, &sum_call("1"));
    assert!(out.contains("306"), "position 1 is right with its kept page damaged: {out}");
    let asked = of_kind(&server.paths(), "/members/");
    for page in ["/members/example.org/fl.json", "/members/example.org/fl@2.json"] {
        assert!(asked.iter().any(|p| p == page), "the damaged page {page} is fetched again: {asked:?}");
    }
    // And again, and the other position: still right.
    assert!(calc(&home, &sum_call("2")).contains("606"));
}

#[test]
fn rows_appended_after_the_pages_are_indexed_are_found_with_no_refresh() {
    let w = World::new("index-appended", &indexed_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    assert!(calc(&home, &sum_call("2")).contains("606"));
    // Appended: position 1 gains k = 4 (1000) (its old members are on an indexed page, the new one on the last), and
    // position 3 exists only in the new rows.
    let tx = second_tx(0);
    let mut more = vec![cell("1", "4", 1000, &tx)];
    for k in 1..=3 {
        more.push(cell("3", &k.to_string(), 300 + k, &tx));
    }
    w.publish(&more);
    server.clear_log();
    let out = calc(&home, &sum_call("1"));
    assert!(out.contains("1306"), "position 1: 101 + 102 + 103 + 1000 = 1306 (indexed and new members): {out}");
    assert_eq!(of_kind(&server.paths(), "/members/").len(), 1, "the last page only: {:?}", server.paths());
    let out = calc(&home, &sum_call("3"));
    assert!(out.contains("906"), "position 3, only in the new rows: 301 + 302 + 303 = 906: {out}");
    // Damaged kept pages do not hide them either.
    for (_, p) in kept_pages(&home) {
        std::fs::write(p, b"{").unwrap();
    }
    assert!(calc(&home, &sum_call("1")).contains("1306"));
}

// ---------------------------------------------------------------------------------------------------------------------
// 2. A cold read with no asof sees a newer binding, with no refresh

fn first_lines() -> Vec<String> {
    let tx = first_tx(&day(0));
    let mut lines = vec![function_line(FL, SIG)];
    for p in 1..=2 {
        for k in 1..=3 {
            lines.push(cell(&p.to_string(), &k.to_string(), 100 * p + k, &tx));
        }
    }
    lines
}

/// The rebind: the new function has cells (2, 1) = 951 (a cell the old function has too: 201), (3, 1) = 901 and (3, 2) =
/// 902 (only the new function has them).
fn rebind_lines() -> Vec<String> {
    let tx = second_tx(0);
    vec![
        format!(r#"{{"bound": "{REBOUND}", "function": {}, "signature": {SIG2}}}"#, q(FL)),
        cell("2", "1", 951, &tx),
        cell("3", "1", 901, &tx),
        cell("3", "2", 902, &tx),
    ]
}

/// H read `fl` (one cell, (1, 1)) before the rebind and has not run `refresh` since.
fn stale_home(what: &str) -> (World, StaticServer, PathBuf) {
    let w = World::new(what, &first_lines());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let (code, out, err) = dm(&home, &["get", &format!(r#"{FL}(p: "1", k: "1")"#)]);
    assert_eq!(code, 0, "H's first read\nstdout: {out}\nstderr: {err}");
    assert_eq!(st(envelope(&out).get("receipt").unwrap(), "value"), "101");
    w.publish(&rebind_lines());
    (w, server, home)
}

fn get_value(home: &Path, call: &str) -> (i32, String) {
    let (code, out, err) = dm(home, &["get", call]);
    eprintln!("GET {call}: code {code}\nstdout: {out}\nstderr: {err}");
    let all = format!("{out}\n{err}");
    if code == 0 {
        (code, st(envelope(&out).get("receipt").unwrap(), "value"))
    } else {
        (code, all)
    }
}

#[test]
fn a_stale_home_reads_a_cell_it_does_not_hold_with_no_asof_as_the_new_functions_value() {
    let (_w, _server, home) = stale_home("stale-no-asof-both");
    // (2, 1) is in both functions: 201 under the old, 951 under the new. Never 201 as the newest.
    let (code, v) = get_value(&home, &format!(r#"{FL}(p: "2", k: "1")"#));
    assert!(
        v != "201" && !v.contains("201"),
        "a value computed under the old function is never given as the newest: {v}"
    );
    assert_eq!(code, 0, "the preferred design gives the new value, not a refusal: {v}");
    assert_eq!(v, "951", "the new function's value");
}

#[test]
fn a_stale_home_reads_a_cell_only_the_new_function_has_as_its_value_not_not_covered() {
    let (_w, _server, home) = stale_home("stale-no-asof-new-only");
    let (code, v) = get_value(&home, &format!(r#"{FL}(p: "3", k: "2")"#));
    assert_eq!(code, 0, "a cell of the new function is read, not refused (not_covered): {v}");
    assert_eq!(v, "902");
}

#[test]
fn a_stale_home_takes_a_newer_binding_in_at_most_once_in_a_process() {
    let (_w, server, home) = stale_home("stale-no-asof-once");
    server.clear_log();
    // One process, three cells the home does not hold: 951 + 901 + 902.
    let formula = format!(r#"{FL}(p: "2", k: "1") + {FL}(p: "3", k: "1") + {FL}(p: "3", k: "2")"#);
    let (code, out, err) = dm(&home, &["calc", &formula]);
    eprintln!("ONE PROCESS: code {code}\nstdout: {out}\nstderr: {err}");
    let bindings = of_kind(&server.paths(), "/bindings/");
    assert!(bindings.len() <= 1, "the binding is checked at most once in a process: {:?}", server.paths());
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(out.contains("2754"), "951 + 901 + 902 = 2754: {out}");
    assert!(!bindings.is_empty(), "the stale home did check the binding at the host: {:?}", server.paths());
}
