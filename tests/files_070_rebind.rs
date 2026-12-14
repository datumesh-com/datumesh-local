//! Route 2 follow-ups (datumesh-local 0.7.0; implementer's commit 7e830cd): rebinding a function on the files path, and
//! what a warm `calc` (or `get`) asks of a files peer. Written before the code is run against them.
//!
//! * A rebind line whose `bound` is later than the folder's last binding of the name, and earlier than the command
//!   clock, is published at that start: the binding file gains a second entry (`since` = the rebind's start), the
//!   members file starts again (the new `fn_hash`, the new function's cells only), the old cells' versions files and
//!   receipts stay byte for byte, and `check-folder` passes.
//! * A rebind whose `bound` is not later than the last binding is refused, and the folder is unchanged.
//! * `calc` re-reads a held files-host binding on every call (one GET of `bindings/<name>.json`), and answers from the
//!   home when the server is down.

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
use datumesh_core::json::{self, Value};
use files_host::*;

const FL: &str = "example.org/fl";
const N: &str = "example.org/n";
const DBL: &str = "example.org/dbl";
const SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}, "p": {"type": "string", "valid": false}}, "order": ["p", "k"], "returns": {"type": "number", "unit": "1"}}"#;
/// The same function with another unit: another descriptor, so another `fn_hash`: a rebind.
const SIG2: &str = r#"{"args": {"k": {"type": "string", "valid": false}, "p": {"type": "string", "valid": false}}, "order": ["p", "k"], "returns": {"type": "number", "unit": "m"}}"#;
const X_SIG: &str = r#"{"args": {"x": {"type": "string", "valid": false}}, "order": ["x"], "returns": {"type": "number", "unit": "1"}}"#;
/// The rebind's start: after the first binding (`BOUND`, 1 Sep), before the command clock.
const REBOUND: &str = "2026-11-01T00:00:00.000000Z";

fn fl_args(p: &str, k: &str) -> String {
    format!(r#"{{"k": {{"type": "string", "value": "{k}"}}, "p": {{"type": "string", "value": "{p}"}}}}"#)
}

fn x_args(x: &str) -> String {
    format!(r#"{{"x": {{"type": "string", "value": "{x}"}}}}"#)
}

fn fl_cell(p: &str, k: &str, v: usize, tx: &str) -> String {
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
        let (code, out, err) = w.try_publish(lines);
        assert_eq!(code, 0, "publish\nstdout: {out}\nstderr: {err}");
        w
    }

    fn try_publish(&self, lines: &[String]) -> (i32, String, String) {
        self.n.set(self.n.get() + 1);
        let file = write_lines(self.dir.path(), &format!("run{}.jsonl", self.n.get()), lines);
        publish_to_folder(&self.publisher, &self.folder, Some(&self.key), &[&file])
    }

    fn publish(&self, lines: &[String]) {
        let (code, out, err) = self.try_publish(lines);
        assert_eq!(code, 0, "publish\nstdout: {out}\nstderr: {err}");
    }

    fn check(&self) -> (i32, String, String) {
        let home = self.dir.path().join("checker-home");
        datumesh_local::Config::in_dir(&home).unwrap();
        dm(&home, &["check-folder", &self.folder.to_string_lossy()])
    }
}

fn doc(folder: &Path, rel: &str) -> Value {
    let bytes = snapshot(folder).remove(rel).unwrap_or_else(|| panic!("{rel} is in the folder"));
    json::parse(&bytes).unwrap()
}

fn array<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    match v.get(k) {
        Some(Value::Array(a)) => a,
        other => panic!("{k}: an array, not {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// 1. The folder after a rebind

/// Three positions of `fl` under SIG: (p, k) for p in 1..=2, k in 1..=3.
fn first_lines() -> Vec<String> {
    let tx = first_tx(&day(0));
    let mut lines = vec![function_line(FL, SIG)];
    for p in 1..=2 {
        for k in 1..=3 {
            lines.push(fl_cell(&p.to_string(), &k.to_string(), 100 * p + k, &tx));
        }
    }
    lines
}

fn rebind_lines(bound: &str) -> Vec<String> {
    let tx = second_tx(0);
    let mut lines = vec![format!(r#"{{"bound": "{bound}", "function": {}, "signature": {SIG2}}}"#, q(FL))];
    for k in 1..=2 {
        lines.push(fl_cell("3", &k.to_string(), 900 + k, &tx));
    }
    lines
}

#[test]
fn a_rebind_adds_a_binding_restarts_the_members_file_and_keeps_the_old_cells_byte_for_byte() {
    let w = World::new("rebind-folder", &first_lines());
    let before = snapshot(&w.folder);
    let old_binding = doc(&w.folder, &format!("bindings/{FL}.json"));
    let old_hash = st(&array(&old_binding, "bindings")[0], "fn_hash");
    assert_eq!(array(&doc(&w.folder, &format!("members/{FL}.json")), "members").len(), 6, "the premise: 6 members");

    w.publish(&rebind_lines(REBOUND));
    let after = snapshot(&w.folder);

    // The binding file: two entries; the second starts at the rebind's start.
    let b = doc(&w.folder, &format!("bindings/{FL}.json"));
    let list = array(&b, "bindings");
    assert_eq!(list.len(), 2, "the binding file gains a second entry: {list:?}");
    assert_eq!(st(&list[0], "fn_hash"), old_hash, "the first entry is kept");
    assert_eq!(st(&list[0], "since"), BOUND);
    assert_eq!(st(&list[1], "since"), REBOUND, "the second entry starts at the rebind's own start");
    let new_hash = st(&list[1], "fn_hash");
    assert_ne!(new_hash, old_hash, "another descriptor, another fn_hash");
    assert!(list[0].get("until").is_some() || list[1].get("until").is_none(), "the second entry is open: {list:?}");

    // The members file: the new fn_hash, the new function's cells only.
    let m = doc(&w.folder, &format!("members/{FL}.json"));
    assert_eq!(st(&m, "fn_hash"), new_hash, "the members file names the new fn_hash");
    let members = array(&m, "members");
    assert_eq!(members.len(), 2, "only the new function's two cells: {members:?}");
    let mut ids: Vec<String> = members.iter().map(|x| st(x, "cell_id")).collect();
    ids.sort();
    for x in members {
        let args = x.get("args").unwrap().as_object().unwrap();
        let p = args.iter().find(|(k, _)| k == "p").map(|(_, v)| st(v, "value")).unwrap();
        assert_eq!(p, "3", "a member of the new function: position 3");
    }
    // The old cells (positions 1 and 2) are not listed.
    for (rel, _) in before.iter().filter(|(r, _)| r.starts_with("versions/")) {
        let id = rel.trim_start_matches("versions/").trim_end_matches(".json");
        assert!(!ids.iter().any(|i| i == id), "the old cell {id} is not a member any more");
    }

    // The old cells: versions files and receipts byte for byte; the old descriptor stays.
    let mut kept = 0;
    for (rel, bytes) in &before {
        if rel.starts_with("versions/") || rel.starts_with("receipts/") || rel.starts_with("descriptors/") {
            assert_eq!(after.get(rel), Some(bytes), "{rel}: unchanged");
            kept += 1;
        }
    }
    assert!(kept >= 12, "6 versions files and 6 receipts at least: {kept}");
    assert!(after.contains_key(&format!("descriptors/{new_hash}.json")), "the new descriptor is in the folder");

    let (code, out, err) = w.check();
    assert_eq!(code, 0, "check-folder\nstdout: {out}\nstderr: {err}");
}

#[test]
fn a_rebind_whose_bound_is_not_later_than_the_last_binding_is_refused_and_the_folder_is_unchanged() {
    let w = World::new("rebind-refused", &first_lines());
    let before = snapshot(&w.folder);
    // `bound` equal to the last binding's start, and earlier than it.
    for bound in [BOUND, "2026-08-01T00:00:00.000000Z"] {
        let (code, out, err) = w.try_publish(&rebind_lines(bound));
        eprintln!("REFUSAL at {bound}: {err}");
        assert_eq!(code, 1, "a rebind bound at {bound} is refused\nstdout: {out}\nstderr: {err}");
        assert!(err.contains(FL), "the refusal names the function: {err}");
        assert_eq!(snapshot(&w.folder), before, "the folder is unchanged after the refusal at {bound}");
    }
    let (code, _, err) = w.check();
    assert_eq!(code, 0, "check-folder\n{err}");
}

// ---------------------------------------------------------------------------------------------------------------------
// 2-4. A warm calc (and get) through a files peer

/// `n` (stored: u = 10), `dbl = n * 2` (computed under the host's key).
fn chain_lines() -> Vec<String> {
    let tx = first_tx(&day(0));
    vec![
        function_line(N, X_SIG),
        cell_line(N, &x_args("u"), &number("10"), &tx, &tx),
        format!(
            r#"{{"bound": "{BOUND}", "formula": {}, "signature": {X_SIG}, "source": {}}}"#,
            q(DBL),
            q("example.org/n(x: x) * 2")
        ),
    ]
}

const CALLS: [(&str, &str); 2] = [(r#"example.org/dbl(x: "u") + 1"#, "21"), (r#"example.org/n(x: "u") + 1"#, "11")];

fn point_at_dead_port(home: &Path, origin: &str) {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}", l.local_addr().unwrap().port())
    };
    let path = home.join("config.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let moved = text.replace(origin, &dead);
    assert_ne!(moved, text);
    std::fs::write(&path, moved).unwrap();
}

fn calc_ok(home: &Path, args: &[&str], call: &str) -> String {
    let mut all: Vec<&str> = args.to_vec();
    all.extend(["calc", call]);
    let (code, out, err) = dm(home, &all);
    assert_eq!(code, 0, "{all:?}\nstdout: {out}\nstderr: {err}");
    out
}

/// The answer's value and lineage (the asof and the `source` note differ between runs).
fn same_answer(out: &str) -> (String, String) {
    let v = json::parse(out.as_bytes()).unwrap();
    (st(&v, "value"), v.get("lineage").map(jcs).unwrap_or_default())
}

#[test]
fn a_warm_calc_answers_from_the_home_with_the_server_down_and_with_offline() {
    for (call, want) in CALLS {
        let w = World::new("calc-server-down", &chain_lines());
        let server = StaticServer::start(&w.folder);
        let home = reader_home(w.dir.path(), "reader", &server.origin());
        let warm = calc_ok(&home, &[], call);
        assert!(warm.contains(want), "{call} with the server up: {want} in {warm}");
        point_at_dead_port(&home, &server.origin());
        let down = calc_ok(&home, &[], call);
        assert!(down.contains(want), "{call} with the server down: {want} in {down}");
        assert_eq!(same_answer(&down), same_answer(&warm), "{call}: the same answer from what the home holds");
        let offline = calc_ok(&home, &["--offline"], call);
        assert!(offline.contains(want), "{call} with --offline: {want} in {offline}");
        assert_eq!(same_answer(&offline), same_answer(&warm), "{call}: --offline gives the same answer");
    }
}

fn warm_calc_requests(call: &str, want: &str) {
    let w = World::new("calc-requests", &chain_lines());
    let server = CountingServer::start(&w.folder, Duration::from_millis(0));
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let warm = calc_ok(&home, &[], call);
    assert!(warm.contains(want), "{call}: {want} in {warm}");
    let seen = server.paths().len();
    let out = calc_ok(&home, &[], call);
    assert!(out.contains(want), "{call}: {want} in {out}");
    let asked: Vec<String> = server.paths().into_iter().skip(seen).collect();
    eprintln!("WARM CALC REQUESTS {call}: {} {asked:?}", asked.len());
    assert!(asked.len() <= 1, "{call}: a warm calc makes at most 1 request: {asked:?}");
    assert!(asked.iter().all(|p| p.starts_with("/bindings/")), "{call}: and that request is a binding: {asked:?}");
}

#[test]
fn a_warm_calc_over_a_computed_output_makes_at_most_one_request_and_it_is_the_binding() {
    warm_calc_requests(CALLS[0].0, CALLS[0].1);
}

#[test]
fn a_warm_calc_over_a_stored_cell_makes_at_most_one_request_and_it_is_the_binding() {
    warm_calc_requests(CALLS[1].0, CALLS[1].1);
}

#[test]
fn a_warm_get_of_a_computed_output_makes_at_most_one_request_and_reports_how_many() {
    let w = World::new("get-requests", &chain_lines());
    let server = CountingServer::start(&w.folder, Duration::from_millis(0));
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let call = r#"example.org/dbl(x: "u")"#;
    let (code, out, err) = dm(&home, &["get", call]);
    assert_eq!(code, 0, "cold get\nstdout: {out}\nstderr: {err}");
    let seen = server.paths().len();
    let (code, out, err) = dm(&home, &["get", call]);
    assert_eq!(code, 0, "warm get\nstdout: {out}\nstderr: {err}");
    assert_eq!(st(envelope(&out).get("receipt").unwrap(), "value"), "20");
    let asked: Vec<String> = server.paths().into_iter().skip(seen).collect();
    eprintln!("WARM GET REQUESTS: {} {asked:?}", asked.len());
    assert!(asked.len() <= 1, "a warm get makes at most 1 request (actual {}): {asked:?}", asked.len());
}

// ---------------------------------------------------------------------------------------------------------------------
// 5. Reads as of before a rebind, and the refusal's first line

/// Between the first run's cells (1 Oct, 16:00) and the rebind (`REBOUND`, 1 Nov).
const BEFORE_REBIND: &str = "2026-10-15T00:00:00.000000Z";

/// A world whose function `fl` was rebound (new body, new cells), served on loopback, and a fresh reader's home on it.
fn rebound_world(what: &str) -> (World, StaticServer, PathBuf) {
    let w = World::new(what, &first_lines());
    w.publish(&rebind_lines(REBOUND));
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    (w, server, home)
}

#[test]
fn a_single_old_cell_read_as_of_before_a_rebind_answers_its_old_value_from_its_own_receipt() {
    let (w, _server, home) = rebound_world("rebind-asof-cell");
    let request = format!(r#"{FL}(p: "1", k: "2")?asof={BEFORE_REBIND}"#);
    let (code, out, err) = dm(&home, &["get", &request]);
    eprintln!("OLD CELL: code {code}\nstdout: {out}\nstderr: {err}");
    assert_eq!(code, 0, "{request}\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    assert_eq!(st(&env, "outcome"), "ok", "{out}");
    let receipt = env.get("receipt").unwrap();
    assert_eq!(st(receipt, "value"), "102", "the old value (100 p + k): {out}");
    assert_eq!(st(receipt, "tx"), first_tx(&day(0)), "the old cell's own receipt");
    // The receipt is the one the folder holds for that cell.
    let (_, hash) = receipt_of(&env);
    assert!(w.folder.join(format!("receipts/{hash}.json")).is_file(), "{hash} is a receipt of the folder");
}

#[test]
fn a_slice_of_the_old_function_as_of_before_a_rebind_gives_the_old_sum_or_refuses_never_the_new_members() {
    let (_w, _server, home) = rebound_world("rebind-asof-slice");
    // As they stood then: p in 1..=2, k in 1..=3: 101+102+103+201+202+203 = 912. The new function's members (p = 3) sum to 1803.
    let formula = format!("sum({FL}(p: *, k: *))");
    let (code, out, err) = dm(&home, &["calc", &formula, "--asof", BEFORE_REBIND]);
    eprintln!("OLD SLICE: code {code}\nstdout: {out}\nstderr: {err}");
    let all = format!("{out}\n{err}");
    assert!(!all.contains("1803"), "the new function's members are never given under the old time: {all}");
    if code == 0 {
        let v = json::parse(out.lines().next().unwrap_or("").as_bytes()).unwrap_or_else(|e| panic!("{e}: {out}"));
        assert_eq!(st(&v, "value"), "912", "an answer is the old members' sum: {out}");
    } else {
        let lower = all.to_lowercase();
        assert!(
            lower.contains("as of") && lower.contains("rebound"),
            "a refusal says the slice as of that time cannot be read because the function was rebound: {all}"
        );
    }
}

#[test]
fn a_refused_rebind_prints_its_refusal_as_the_first_line_of_stderr() {
    let w = World::new("rebind-refused-first-line", &first_lines());
    // The rebind changes the unit (SIG2), so a unit note exists; the refusal still comes first.
    let (code, out, err) = w.try_publish(&rebind_lines(BOUND));
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    let first = err.lines().next().unwrap_or("");
    assert!(first.contains(FL) && first.contains("rebind must start later"), "the refusal is the first line: {err}");
    assert!(!first.starts_with("unit "), "not the unit note first: {err}");
}

// ---------------------------------------------------------------------------------------------------------------------
// 6. A stale home: it read `fl` before the rebind, then after it, then refreshed

/// After the rebind (`REBOUND`, 1 Nov), after the new cells' tx (1 Nov 10:00).
const AFTER_REBIND: &str = "2026-11-15T00:00:00.000000Z";

/// Home H, set up as a reader really would: it reads a cell and a slice of `fl` before the rebind; the folder is then
/// rebound through the publish path; H reads `fl` again (a new cell), and runs `refresh`.
fn stale_home(what: &str) -> (World, StaticServer, PathBuf) {
    let w = World::new(what, &first_lines());
    let server = StaticServer::start(&w.folder);
    let home = reader_home(w.dir.path(), "reader", &server.origin());
    let (code, out, err) = dm(&home, &["get", &format!(r#"{FL}(p: "1", k: "1")"#)]);
    assert_eq!(code, 0, "step 1, the cell\nstdout: {out}\nstderr: {err}");
    let out = calc_ok(&home, &[], &format!("sum({FL}(p: *, k: *))"));
    assert!(out.contains("912"), "step 1, the slice: {out}");
    w.publish(&rebind_lines(REBOUND));
    let b = doc(&w.folder, &format!("bindings/{FL}.json"));
    let hashes: Vec<String> = array(&b, "bindings").iter().map(|x| st(x, "fn_hash")).collect();
    eprintln!("FOLDER BINDINGS (old, new): {hashes:?}");
    let (code, out, err) = dm(&home, &["get", &format!(r#"{FL}(p: "3", k: "1")"#)]);
    // Today a read with no instant here is answered from the old binding H holds (not_covered), until `refresh`.
    eprintln!("STEP 3 (a new cell, no asof): code {code}\nstdout: {out}\nstderr: {err}");
    let (code, out, err) = dm(&home, &["refresh"]);
    assert_eq!(code, 0, "step 4, refresh\nstdout: {out}\nstderr: {err}");
    (w, server, home)
}

#[test]
fn a_stale_home_reads_a_single_old_cell_as_of_before_the_rebind_as_the_old_value_or_refuses_never_the_new() {
    let (w, _server, home) = stale_home("stale-asof-cell");
    for (p, k, want) in [("1", "2", "102"), ("2", "3", "203")] {
        let request = format!(r#"{FL}(p: "{p}", k: "{k}")?asof={BEFORE_REBIND}"#);
        let (code, out, err) = dm(&home, &["get", &request]);
        eprintln!("STALE OLD CELL {p},{k}: code {code}\nstdout: {out}\nstderr: {err}");
        let all = format!("{out}\n{err}");
        for new in ["901", "902"] {
            assert!(!all.contains(new), "the new function's value {new} is never given as of before the rebind: {all}");
        }
        if code == 0 {
            let env = envelope(&out);
            assert_eq!(st(&env, "outcome"), "ok", "{out}");
            let receipt = env.get("receipt").unwrap();
            assert_eq!(st(receipt, "value"), want, "the old value: {out}");
            assert_eq!(st(receipt, "tx"), first_tx(&day(0)), "the old cell's own receipt");
            let (_, hash) = receipt_of(&env);
            assert!(w.folder.join(format!("receipts/{hash}.json")).is_file(), "{hash} is a receipt of the folder");
        } else {
            assert!(code != 0);
            assert!(all.contains(FL), "a refusal names the function: {all}");
            assert!(all.to_lowercase().contains("as of"), "a refusal says what was asked as of: {all}");
        }
    }
}

#[test]
fn a_stale_home_reads_a_slice_of_the_old_function_as_of_before_the_rebind_as_the_old_sum_or_refuses() {
    let (_w, _server, home) = stale_home("stale-asof-slice");
    let formula = format!("sum({FL}(p: *, k: *))");
    let (code, out, err) = dm(&home, &["calc", &formula, "--asof", BEFORE_REBIND]);
    eprintln!("STALE OLD SLICE: code {code}\nstdout: {out}\nstderr: {err}");
    let all = format!("{out}\n{err}");
    assert!(!all.contains("1803"), "the new members' sum is never given as of before the rebind: {all}");
    if code == 0 {
        let v = json::parse(out.lines().next().unwrap_or("").as_bytes()).unwrap_or_else(|e| panic!("{e}: {out}"));
        assert_eq!(st(&v, "value"), "912", "an answer is the old members' sum: {out}");
    } else {
        assert!(all.to_lowercase().contains("as of"), "a refusal says what was asked as of: {all}");
    }
}

#[test]
fn a_stale_home_reads_the_new_function_as_of_after_the_rebind() {
    let (_w, _server, home) = stale_home("stale-asof-after");
    let request = format!(r#"{FL}(p: "3", k: "2")?asof={AFTER_REBIND}"#);
    let (code, out, err) = dm(&home, &["get", &request]);
    assert_eq!(code, 0, "{request}\nstdout: {out}\nstderr: {err}");
    assert_eq!(st(envelope(&out).get("receipt").unwrap(), "value"), "902", "the new function's cell: {out}");
    let out = calc_ok(&home, &["--offline"], &format!("sum({FL}(p: *, k: *))"));
    assert!(out.contains("1803"), "the slice now: the new members' sum: {out}");
    let (code, out, err) = dm(&home, &["calc", &format!("sum({FL}(p: *, k: *))"), "--asof", AFTER_REBIND]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let v = json::parse(out.lines().next().unwrap_or("").as_bytes()).unwrap_or_else(|e| panic!("{e}: {out}"));
    assert_eq!(st(&v, "value"), "1803", "as of after the rebind: {out}");
}

#[test]
fn a_stale_homes_store_after_the_reread_and_refresh_answers_old_cells_offline_as_of_before_the_rebind() {
    let (_w, _server, home) = stale_home("stale-store");
    // What H holds, shown by what it answers: offline (no network) the old function's cell as of before the rebind, and
    // online, after step 4, the new function's cell as of after it and with no instant.
    let (code, out, err) = dm(&home, &["--offline", "get", &format!(r#"{FL}(p: "1", k: "1")?asof={BEFORE_REBIND}"#)]);
    eprintln!("OFFLINE OLD CELL: code {code}\nstdout: {out}\nstderr: {err}");
    assert_eq!(
        code, 0,
        "H holds the old binding (step 1 bound it): an offline read as of before the rebind\n{out}\n{err}"
    );
    assert_eq!(st(envelope(&out).get("receipt").unwrap(), "value"), "101", "{out}");
    let (code, out, err) = dm(&home, &["get", &format!(r#"{FL}(p: "3", k: "1")"#)]);
    eprintln!("AFTER STEP 4, NEW CELL, NO ASOF: code {code}\nstdout: {out}\nstderr: {err}");
    assert_eq!(code, 0, "after refresh H holds the new binding\n{out}\n{err}");
    assert_eq!(st(envelope(&out).get("receipt").unwrap(), "value"), "901", "{out}");
    let (code, out, err) = dm(&home, &["--offline", "get", &format!(r#"{FL}(p: "3", k: "1")?asof={AFTER_REBIND}"#)]);
    eprintln!("OFFLINE NEW CELL AS OF AFTER: code {code}\nstdout: {out}\nstderr: {err}");
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(st(envelope(&out).get("receipt").unwrap(), "value"), "901", "{out}");
}
