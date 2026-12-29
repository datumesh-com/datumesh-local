//! `POST /whatif` with `cells` over lists of recorded rows (BRIEF-whatif-lists.md, 29 December 2026; provisional; the test writer's; not
//! compiled or run when written): without an `asof`, twice on a fresh home, the figures are the same and the lists stay in memory for the
//! second; with an `asof` the figures are right and nothing is held.
//!
//! What tells that a list is held is the engine's `MemoStats::bytes`, the only counter in reach: a what-if keeps no answer, so what grows is
//! the lists, and it does not grow again when the second request uses the same ones. No counter of the store's reads is in reach here; that
//! a held list is not read again is counted in datumesh-engine's tests/whatif_kept_lists.rs.

#![cfg(unix)]

mod common;
#[path = "support/tools.rs"]
mod tools;

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::serve::Server;
use datumesh_local::Resolver;
use tools::{jcs, q, sig};

const NOW: &str = "2026-11-15T12:00:00.000000Z";
const ROWS_TX: &str = "2026-11-15T11:00:00.000000Z";
/// When the row c has its second value.
const LATER_TX: &str = "2026-11-15T11:30:00.000000Z";
const LINE_SIG: &str = r#"{"args": {"line": {"type": "string", "valid": false}}, "order": ["line"], "returns": {"type": "number", "unit": "1"}}"#;
const NO_ARGS_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
/// A `count` is in the unit `count`.
const COUNT_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "count"}}"#;
const CELLS: [&str; 3] = ["local/total()", "local/rows()", "local/twice()"];

fn publish(r: &Resolver, rows: &[(&str, &str)], tx: &str) {
    let tmp = TempDir::new("whatif-kept-rows");
    let lines: Vec<String> = rows
        .iter()
        .map(|(line, v)| {
            format!(
                r#"{{"cell": {{"fn": "local/item", "args": {{"line": {{"type": "string", "value": "{line}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A test cell."}}"#
            )
        })
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
}

/// A home with item(a) = 1, item(b) = 2, item(c) = 3 and then 4, their total, their number and twice the total; nothing asked yet.
fn home() -> (TempDir, Arc<Resolver>) {
    let up = upstream();
    let dir = TempDir::new("whatif-kept");
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Arc::new(resolver_at(&dir, &up, &clock));
    r.define_stored("local/item", &sig(LINE_SIG)).unwrap();
    for (name, formula, signature) in [
        ("local/total", "sum(local.invalid/item(line: *))", NO_ARGS_SIG),
        ("local/rows", "count(local.invalid/item(line: *))", COUNT_SIG),
        ("local/twice", "2 * local.invalid/total()", NO_ARGS_SIG),
    ] {
        r.define_formula(name, formula, &sig(signature)).unwrap();
    }
    clock.set(ROWS_TX);
    publish(&r, &[("a", "1"), ("b", "2"), ("c", "3")], ROWS_TX);
    clock.set(LATER_TX);
    publish(&r, &[("c", "4")], LATER_TX);
    clock.set(NOW);
    (dir, r)
}

/// POST over HTTP/1.0 to `serve`: status and body.
fn post(addr: SocketAddr, body: &str) -> (u16, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "POST /whatif HTTP/1.0\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let status =
        String::from_utf8_lossy(&buf[..split]).lines().next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    (status, buf[split + 4..].to_vec())
}

/// The figures of [`CELLS`] with item(`line`) = `v`, as of `asof` when there is one.
fn asked(addr: SocketAddr, line: &str, v: &str, asof: Option<&str>) -> Vec<String> {
    let cells: Vec<String> = CELLS.iter().map(|c| q(c)).collect();
    let asof = asof.map_or(String::new(), |a| format!(r#","asof":{}"#, q(a)));
    let cell = q(&format!(r#"local/item(line: "{line}")"#));
    let body = format!(
        r#"{{"cells":[{}],"overrides":[{{"cell":{cell},"value":{{"type":"number","value":"{v}"}}}}]{asof}}}"#,
        cells.join(",")
    );
    let (status, answer) = post(addr, &body);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&answer));
    let all = json::parse(&answer).unwrap();
    let Value::Array(items) = &all else { panic!("an array: {}", jcs(&all)) };
    let figure = |item: &Value| {
        let scenario = item.get("envelope").and_then(|e| e.get("scenario"));
        s(scenario.unwrap_or_else(|| panic!("a scenario: {}", jcs(item))), "value")
    };
    items.iter().map(figure).collect()
}

fn serving(r: &Arc<Resolver>, f: impl FnOnce(SocketAddr)) {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(r.clone(), "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    f(addr);
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
}

fn held(r: &Resolver) -> usize {
    r.mesh().engine().memo_stats().bytes
}

fn real(r: &Resolver, call: &str) -> String {
    s(&receipt(&r.get(call).unwrap().body), "value")
}

#[test]
fn several_cells_without_an_asof_keep_the_lists_for_the_next_what_if() {
    let (_dir, r) = home();
    serving(&r, |addr| {
        let before = held(&r);
        let first = asked(addr, "c", "10", None);
        assert_eq!(first, ["13", "3", "26"]);
        let kept = held(&r);
        assert!(kept > before, "the list is held: {before} bytes, then {kept}");
        assert_eq!(asked(addr, "c", "10", None), first, "the same again");
        assert_eq!(held(&r), kept, "from the list held: nothing more");
        // Another change, and a row that is not recorded: over the same list.
        assert_eq!(asked(addr, "a", "0", None), ["6", "3", "12"]);
        assert_eq!(asked(addr, "d", "5", None), ["12", "4", "24"]);
        assert_eq!(held(&r), kept, "a list changed in a what-if is not kept");
    });
    assert_eq!(CELLS.map(|c| real(&r, c)), ["7", "3", "14"], "the real figures");
}

#[test]
fn several_cells_with_an_asof_are_right_and_keep_nothing() {
    let (_dir, r) = home();
    serving(&r, |addr| {
        let before = held(&r);
        for turn in ["first", "again"] {
            assert_eq!(asked(addr, "a", "100", Some(NOW)), ["106", "3", "212"], "{turn}: now, named");
            assert_eq!(asked(addr, "a", "100", Some(ROWS_TX)), ["105", "3", "210"], "{turn}: when c was 3");
            assert_eq!(held(&r), before, "{turn}: nothing held");
        }
        // With the lists of now held, one of the past does not use them.
        assert_eq!(asked(addr, "a", "100", None), ["106", "3", "212"]);
        assert_eq!(asked(addr, "a", "100", Some(ROWS_TX)), ["105", "3", "210"]);
        assert_eq!(asked(addr, "a", "100", Some(NOW)), ["106", "3", "212"]);
    });
    assert_eq!(CELLS.map(|c| real(&r, c)), ["7", "3", "14"], "the real figures");
}
