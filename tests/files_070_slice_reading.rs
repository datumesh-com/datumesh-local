//! Two folder-reading fixes (datumesh-local 0.7.0; REPORT-folder-244k-timing.md, "Making it lazy all the way", fixes (a)
//! and (b)). Written before the code.
//!
//! * (a) The member pages of a files peer are kept in the home. After a cold read of one position's slice, a read of a
//!   second position fetches no `/members/` page. Freshness, as the home decides it today: what a read fetched is held
//!   until `datumesh refresh` reads it again (a held slice answers with no request, 0.6.2's "the same get again: 0
//!   requests"), and a name's binding is read at each read. The rule that fits: a kept member page is used until the
//!   binding of the function changes (a page names its `fn_hash`) or `refresh` runs; then it is fetched again.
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

/// Positions 1, 2 and 3, each with k = 1..=3: the value of (p, k) is 100 p + k.
fn first_run() -> Vec<String> {
    let tx = first_tx(&day(0));
    let mut lines = vec![function_line(FL, SIG)];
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

fn member_pages(paths: &[String]) -> usize {
    paths.iter().filter(|p| p.starts_with("/members/")).count()
}

// ---------------------------------------------------------------------------------------------------------------------
// (a) Member pages are kept in the home

#[test]
fn a_second_position_fetches_no_member_pages() {
    let w = World::new("kept-pages", &first_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let out = calc(&home, "1");
    assert!(out.contains("306"), "the sum of position 1 is 101 + 102 + 103 = 306: {out}");
    assert!(member_pages(&server.paths()) >= 1, "the cold read fetched the member page: {:?}", server.paths());
    server.clear_log();
    let out = calc(&home, "2");
    assert!(out.contains("606"), "the sum of position 2 is 606: {out}");
    let paths = server.paths();
    assert_eq!(member_pages(&paths), 0, "no member page for the second position: {paths:?}");
    assert!(paths.iter().any(|p| p.starts_with("/receipts/")), "its own receipts were fetched: {paths:?}");
}

#[test]
fn a_kept_member_page_is_fetched_again_when_the_binding_changes() {
    let w = World::new("kept-pages-rebind", &first_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    calc(&home, "1");
    server.clear_log();
    calc(&home, "2");
    assert_eq!(member_pages(&server.paths()), 0, "the page is kept (the premise of this test): {:?}", server.paths());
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
    let paths = server.paths();
    assert!(member_pages(&paths) >= 1, "the binding changed: the member page is fetched again: {paths:?}");
    assert!(out.contains("2706"), "position 3 under the new binding: 901 + 902 + 903 = 2706: {out}");
}

#[test]
fn a_kept_member_page_is_fetched_again_when_the_members_change_and_refresh_runs() {
    let w = World::new("kept-pages-grow", &first_run());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    calc(&home, "1");
    server.clear_log();
    calc(&home, "2");
    assert_eq!(member_pages(&server.paths()), 0, "the page is kept (the premise of this test): {:?}", server.paths());
    // The same binding; position 3 gains a member (k = 4, value 1000).
    w.publish(&[cell("3", "4", 1000, &second_tx(0))]);
    server.clear_log();
    let (code, out, err) = dm(&home, &["refresh"]);
    assert_eq!(code, 0, "refresh\nstdout: {out}\nstderr: {err}");
    assert!(member_pages(&server.paths()) >= 1, "refresh reads the member pages again: {:?}", server.paths());
    let out = calc(&home, "3");
    assert!(out.contains("1906"), "position 3 with its new member: 301 + 302 + 303 + 1000 = 1906: {out}");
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
