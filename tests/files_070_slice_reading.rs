//! Two folder-reading fixes (datumesh-local 0.7.0; REPORT-folder-244k-timing.md, "Making it lazy all the way", fixes (a)
//! and (b)). Written before the code.
//!
//! * (a) The member pages of a files peer are kept in the home by the rule settled on 2 Dec: member pages are
//!   append-only and a full page (1,000 members) never changes. Full pages are kept; a cold read fetches the function's
//!   last page again (the partial one) and fetches a full page only when it is not yet kept. So a second position costs
//!   exactly one `/members/` request, and rows appended to the folder are found with no `refresh`. A rebind (the page
//!   names another `fn_hash`) fetches the pages again.
//! * (b) A slice's versions and receipts are fetched several at a time, at most `MAX_CONNECTIONS` to one host.

#![cfg(unix)]

mod common;
#[path = "support/counting_server.rs"]
mod counting_server;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::TempDir;
use counting_server::CountingServer;
use files_host::*;

const FL: &str = "example.org/fl";
const SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}, "p": {"type": "string", "valid": false}}, "order": ["p", "k"], "returns": {"type": "number", "unit": "1"}}"#;
/// The same function with another unit: another descriptor, so another `fn_hash`: a rebind.
const SIG2: &str = r#"{"args": {"k": {"type": "string", "valid": false}, "p": {"type": "string", "valid": false}}, "order": ["p", "k"], "returns": {"type": "number", "unit": "kg"}}"#;

/// The most connections a files reader opens to one host at a time (the report's "say 8"). One place for the number the
/// tests share: the reader may fetch a slice's versions and receipts that many at a time, never more.
const MAX_CONNECTIONS: usize = 8;

fn fl_args(p: &str, k: &str) -> String {
    format!(r#"{{"k": {{"type": "string", "value": "{k}"}}, "p": {{"type": "string", "value": "{p}"}}}}"#)
}

fn cell(p: &str, k: &str, v: usize, tx: &str) -> String {
    cell_line(FL, &fl_args(p, k), &number(&v.to_string()), tx, tx)
}

/// A filler position "0" of 2,000 members (so members pages 1 and 2 are full, 1,000 each), then positions 1, 2 and 3,
/// each with k = 1..=3 (page 3, partial): the value of (p, k) is 100 p + k.
fn first_run() -> Vec<String> {
    let tx = first_tx(&day(0));
    let mut lines = vec![function_line(FL, SIG)];
    for k in 1..=2000 {
        lines.push(cell("0", &k.to_string(), 1, &tx));
    }
    for p in 1..=3 {
        for k in 1..=3 {
            lines.push(cell(&p.to_string(), &k.to_string(), 100 * p + k, &tx));
        }
    }
    lines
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

fn sum_call(p: &str) -> String {
    format!(r#"sum({FL}(p: "{p}", k: *))"#)
}

fn calc(home: &Path, p: &str) -> String {
    let (code, out, err) = dm(home, &["calc", &sum_call(p)]);
    assert_eq!(code, 0, "calc {}\nstdout: {out}\nstderr: {err}", sum_call(p));
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// (a) Member pages are kept in the home

fn members_requests(server: &StaticServer) -> Vec<String> {
    server.paths().into_iter().filter(|p| p.starts_with("/members/")).collect()
}

#[test]
fn a_second_position_fetches_only_the_last_member_page() {
    let w = World::new("kept-pages", &first_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let out = calc(&home, "1");
    assert!(out.contains("306"), "the sum of position 1 is 101 + 102 + 103 = 306: {out}");
    assert_eq!(members_requests(&server).len(), 3, "the cold read fetched the 3 pages: {:?}", server.paths());
    server.clear_log();
    let out = calc(&home, "2");
    assert!(out.contains("606"), "the sum of position 2 is 606: {out}");
    let pages = members_requests(&server);
    assert_eq!(pages, vec!["/members/example.org/fl@3.json".to_string()], "only the last (partial) page: {pages:?}");
}

#[test]
fn rows_appended_to_the_folder_are_found_with_no_refresh() {
    let w = World::new("kept-pages-grow", &first_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    calc(&home, "1");
    // Appended: position 3 gains k = 4 (1000), and position 4 exists only in the new rows.
    let tx = second_tx(0);
    let mut more = vec![cell("3", "4", 1000, &tx)];
    for k in 1..=3 {
        more.push(cell("4", &k.to_string(), 400 + k, &tx));
    }
    w.publish(&more);
    server.clear_log();
    let out = calc(&home, "4");
    assert!(out.contains("1206"), "position 4, only in the new rows: 401 + 402 + 403 = 1206: {out}");
    assert_eq!(members_requests(&server).len(), 1, "one members request: {:?}", server.paths());
    let out = calc(&home, "3");
    assert!(out.contains("1906"), "position 3 with its new member: 301 + 302 + 303 + 1000 = 1906: {out}");
}

#[test]
fn a_kept_member_page_is_fetched_again_when_the_binding_changes() {
    let w = World::new("kept-pages-rebind", &first_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    calc(&home, "1");
    server.clear_log();
    calc(&home, "2");
    assert_eq!(members_requests(&server).len(), 1, "the full pages are kept (the premise): {:?}", server.paths());
    // The function is rebound to another descriptor, and position 3 has new cells under it (900 + k).
    let bound = "2026-11-01T00:00:00.000000Z";
    let tx = second_tx(0);
    let mut lines = vec![format!(r#"{{"bound": "{bound}", "function": {}, "signature": {SIG2}}}"#, q(FL))];
    for k in 1..=3 {
        lines.push(cell("3", &k.to_string(), 900 + k, &tx));
    }
    w.publish(&lines);
    server.clear_log();
    let out = calc(&home, "3");
    assert!(out.contains("2706"), "position 3 under the new binding: 901 + 902 + 903 = 2706: {out}");
    assert!(
        !members_requests(&server).is_empty(),
        "the binding changed: member pages are fetched: {:?}",
        server.paths()
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// (b) A slice's versions and receipts are fetched several at a time

fn fifty_members() -> Vec<String> {
    let tx = first_tx(&day(0));
    let mut lines = vec![function_line(FL, SIG)];
    for k in 1..=50 {
        lines.push(cell("5", &k.to_string(), k, &tx));
    }
    lines
}

#[test]
fn a_slice_of_50_members_is_fetched_several_at_a_time_and_never_over_the_cap() {
    let w = World::new("concurrent-slice", &fifty_members());
    let server = CountingServer::start(&w.folder, Duration::from_millis(40));
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let out = calc(&home, "5");
    assert!(out.contains("1275"), "the sum of 1..=50 is 1275: {out}");
    let paths = server.paths();
    assert_eq!(paths.iter().filter(|p| p.starts_with("/versions/")).count(), 50, "50 versions files: {}", paths.len());
    assert_eq!(paths.iter().filter(|p| p.starts_with("/receipts/")).count(), 50, "50 receipts");
    let most = server.max_open();
    assert!(most > 1, "requests run together: at most {most} were open at once");
    assert!(most <= MAX_CONNECTIONS, "never more than {MAX_CONNECTIONS} at once to one host: {most} were open");
}
