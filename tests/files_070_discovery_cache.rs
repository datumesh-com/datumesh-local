//! Route 2 (datumesh-local 0.7.0), the discovery documents of a files host (planner's note 2026-12-14-09, point ii).
//! Written before the code is run against them.
//!
//! The documents of a files host (`/.well-known/datumesh.json`, `datumesh-mesh.json` with its 404 verdict,
//! `datumesh-files.json`, and the key document, which is `datumesh.json`) are kept in the home for one hour. They are
//! checked again on load, fetched only when expired or missing, and used with no limit under `--offline`. `refresh`
//! fetches them at once.
//!
//! One process per call: a "call" here is a fresh `Resolver` on the same home, on a clock the test sets
//! (`Resolver::open_with_clock`; `cli::run_with_clock` is not in this branch, and the CLI of one call is that resolver).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};

use common::{ManualClock, TempDir};
use files_host::*;

const N: &str = "example.org/n";
const X_SIG: &str = r#"{"args": {"x": {"type": "string", "valid": false}}, "order": ["x"], "returns": {"type": "number", "unit": "1"}}"#;

const KEY_DOC: &str = "/.well-known/datumesh.json";
const MESH_DOC: &str = "/.well-known/datumesh-mesh.json";
const FILES_DOC: &str = "/.well-known/datumesh-files.json";

/// The first call's instant: after every cell and binding of the folder.
const T0: &str = "2026-12-01T10:00:00.000000Z";
const T0_PLUS_59M: &str = "2026-12-01T10:59:00.000000Z";
const T0_PLUS_61M: &str = "2026-12-01T11:01:00.000000Z";
const T0_PLUS_2H: &str = "2026-12-01T12:00:00.000000Z";

fn x_args(x: &str) -> String {
    format!(r#"{{"x": {{"type": "string", "value": "{x}"}}}}"#)
}

fn call(x: &str) -> String {
    format!(r#"{N}(x: "{x}")"#)
}

struct World {
    _dir: TempDir,
    server: StaticServer,
    home: PathBuf,
}

impl World {
    /// A folder of `n` with three stored cells (u, v, w), served on loopback, and a reader's home on it.
    fn new(what: &str) -> World {
        let dir = TempDir::new(what);
        let publisher = publisher_home(dir.path());
        let key = dir.path().join("example.org.key");
        write_fixed_key(&key);
        let folder = dir.path().join("site");
        let tx = first_tx(&day(0));
        let mut lines = vec![function_line(N, X_SIG)];
        for (x, v) in [("u", "10"), ("v", "20"), ("w", "30")] {
            lines.push(cell_line(N, &x_args(x), &number(v), &tx, &tx));
        }
        let file = write_lines(dir.path(), "lines.jsonl", &lines);
        let (code, out, err) = publish_to_folder(&publisher, &folder, Some(&key), &[&file]);
        assert_eq!(code, 0, "publish\nstdout: {out}\nstderr: {err}");
        let server = StaticServer::start(&folder);
        let home = reader_home(dir.path(), "reader", &server.origin());
        World { _dir: dir, server, home }
    }

    /// One call of the command: a fresh process (a new resolver) on the same home, at `now`.
    fn process(&self, now: &str) -> datumesh_local::Resolver {
        process(&self.home, now)
    }

    fn discovery(&self) -> Vec<String> {
        self.server.paths().into_iter().filter(|p| p.starts_with("/.well-known/")).collect()
    }

    /// Reads `x` in a fresh process at `now` and returns the outcome and the discovery paths that call asked for.
    fn read_at(&self, now: &str, x: &str, offline: bool) -> (Option<String>, String, Vec<String>) {
        let r = self.process(now);
        r.set_offline(offline);
        self.server.clear_log();
        let reply = r.get(&call(x));
        let (outcome, text) = match &reply {
            Ok(reply) => (reply.outcome(), String::from_utf8_lossy(&reply.body).into_owned()),
            Err(e) => (None, e.to_string()),
        };
        (outcome, text, self.discovery())
    }
}

fn process(home: &Path, now: &str) -> datumesh_local::Resolver {
    let config = datumesh_local::Config::in_dir(home).unwrap();
    datumesh_local::Resolver::open_with_clock(config, ManualClock::new(now)).unwrap()
}

fn count(paths: &[String], p: &str) -> usize {
    paths.iter().filter(|x| *x == p).count()
}

fn assert_asked_once_or_more(paths: &[String], what: &str) {
    for p in [KEY_DOC, MESH_DOC, FILES_DOC] {
        assert!(count(paths, p) >= 1, "{what}: {p} is fetched: {paths:?}");
    }
}

#[test]
fn a_second_call_within_the_hour_makes_no_discovery_request() {
    let w = World::new("disc-within-hour");
    let (outcome, text, first) = w.read_at(T0, "u", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    assert_asked_once_or_more(&first, "the cold call");
    // A different cell, so that the call is not answered by the held one: the files are asked for, the documents are not.
    let (outcome, text, second) = w.read_at(T0_PLUS_59M, "v", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    assert!(second.is_empty(), "no discovery request 59 minutes later: {second:?}");
    assert!(
        w.server.paths().iter().any(|p| p.starts_with("/bindings/") || p.starts_with("/versions/")),
        "the second call did read the folder's files: {:?}",
        w.server.paths()
    );
}

#[test]
fn a_call_more_than_one_hour_later_fetches_the_documents_again() {
    let w = World::new("disc-after-hour");
    let (outcome, text, _) = w.read_at(T0, "u", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    let (outcome, text, later) = w.read_at(T0_PLUS_61M, "v", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    assert_asked_once_or_more(&later, "61 minutes later");
}

#[test]
fn refresh_fetches_the_documents_at_once() {
    let w = World::new("disc-refresh");
    let (outcome, text, _) = w.read_at(T0, "u", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    let r = w.process("2026-12-01T10:05:00.000000Z");
    w.server.clear_log();
    let refreshed = r.refresh().unwrap();
    assert_asked_once_or_more(&w.discovery(), "refresh, 5 minutes after the cold call");
    assert!(refreshed.failed.is_empty(), "refresh: {:?}", refreshed.failed);
}

#[test]
fn offline_two_hours_later_still_answers_from_the_kept_documents() {
    let w = World::new("disc-offline");
    let (outcome, text, _) = w.read_at(T0, "u", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    // The held cell, offline, 2 hours on: answered, and nothing is asked of the host.
    let (outcome, text, asked) = w.read_at(T0_PLUS_2H, "u", true);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    assert!(w.server.paths().is_empty(), "offline asks for nothing: {:?}", w.server.paths());
    assert!(asked.is_empty());
    // A cell not held: still nothing asked; and the refusal is about being offline, not about the documents having expired.
    let (outcome, text, asked) = w.read_at(T0_PLUS_2H, "v", true);
    assert_ne!(outcome.as_deref(), Some("ok"), "{text}");
    assert!(w.server.paths().is_empty(), "offline asks for nothing: {:?}", w.server.paths());
    assert!(asked.is_empty());
    for code in ["E_MESH_DOC", "E_KEY_UNAVAILABLE", "E_FILES_DOC", "E_KEY_DOC"] {
        assert!(!text.contains(code), "offline, the kept documents are used with no limit; got {code}: {text}");
    }
}

/// A key document of another key for the same host.
fn other_key_doc() -> Vec<u8> {
    let other = datumesh_core::SigningKey::from_seed(&[9u8; 32]);
    datumesh_http::keydoc::with_key(FILES_HOST, None, &other, KEY_FROM).unwrap()
}

#[test]
fn a_key_document_that_changed_on_the_host_is_seen_after_the_hour() {
    let w = World::new("disc-key-hour");
    let (outcome, text, _) = w.read_at(T0, "u", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    w.server.answer(KEY_DOC, 200, &other_key_doc());
    // Within the hour the kept key document is the one in use: the unheld cell's receipt verifies with it.
    let (outcome, text, asked) = w.read_at(T0_PLUS_59M, "v", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "within the hour the kept key document serves: {text}");
    assert!(asked.is_empty(), "{asked:?}");
    // After the hour the key document is fetched again, and the changed one is seen: w's receipt, signed by the old key,
    // no longer verifies, so no answer is given.
    let (outcome, text, asked) = w.read_at(T0_PLUS_61M, "w", false);
    assert!(count(&asked, KEY_DOC) >= 1, "the key document is fetched again after the hour: {asked:?}");
    assert_ne!(outcome.as_deref(), Some("ok"), "the changed key document is seen: {text}");
}

#[test]
fn a_key_document_that_changed_on_the_host_is_seen_at_once_with_refresh() {
    let w = World::new("disc-key-refresh");
    let (outcome, text, _) = w.read_at(T0, "u", false);
    assert_eq!(outcome.as_deref(), Some("ok"), "{text}");
    w.server.answer(KEY_DOC, 200, &other_key_doc());
    let r = w.process(T0_PLUS_59M);
    w.server.clear_log();
    let _ = r.refresh();
    assert!(count(&w.discovery(), KEY_DOC) >= 1, "refresh fetches the key document: {:?}", w.discovery());
    // A new process, 59 minutes after the first call: the changed document is the kept one now.
    let (outcome, text, asked) = w.read_at("2026-12-01T10:59:30.000000Z", "w", false);
    assert!(asked.is_empty(), "{asked:?}");
    assert_ne!(outcome.as_deref(), Some("ok"), "the changed key document is seen at once: {text}");
}
