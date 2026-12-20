//! datumesh-local 0.7.1, item 1: the stale read. Written before the fix.
//!
//! One home, a stored cell `dfc(k: 1) = 10` and a formula `total = dfc(k: 1) * 2`. A long-lived process (`serve`, `mcp`)
//! has read `dfc`; another process publishes `dfc(k: 1) = 20`; the long-lived process then reads `total` and answered 20
//! (right: 40) and stored that result, so a fresh process answered 20 too while `dfc` gave 20.
//!
//! Two opens of the same home in one test process stand for two processes: each `Resolver::open` has its own engine memo
//! and its own store connection, and they share nothing in memory. The fix these tests pin:
//!   1. each request first asks the store whether another process has written, and clears its memo if so (T1, T2, T5);
//!   2. a result is not stored if an input it read is no longer that input's latest version (T4: not testable, see there);
//!   3. a stored computed result whose input receipt is no longer that input's latest version is stale on read, whatever
//!      the times say (T3).
//!
//! T1 to T3 read through the resolver (`Resolver::get`); T5 reads through the MCP server's `get` tool.

mod common;
#[path = "support/tools.rs"]
mod tools;

use std::path::Path;
use std::sync::Arc;

use common::{cell_id_of, jsonl, receipt_bytes, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_core::Receipt;
use datumesh_engine::Clock;
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use tools::{everything, structured, tool};

const DFC_SIG: &str = r#"{"args": {"k": {"type": "integer", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;
const TOTAL_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
const TOTAL_SRC: &str = "local/dfc(k: 1) * 2";
const DFC: &str = "local.invalid/dfc(k: 1)";
const TOTAL: &str = "local.invalid/total()";
const T1: &str = "2026-12-01T10:00:00.000000Z";
const T2: &str = "2026-12-02T10:00:00.000000Z";

fn dfc_line(v: &str, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/dfc", "args": {{"k": {{"type": "integer", "value": "1"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A test cell."}}"#
    )
}

/// A new open of the home: a new "process".
fn open(dir: &TempDir) -> Resolver {
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    Resolver::open(c).unwrap()
}

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

/// The first open of a home, on a clock before the cells' times, so the definitions are bound before them.
fn open_early(dir: &TempDir) -> Resolver {
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    Resolver::open_with_clock(c, ManualClock::new("2026-11-15T10:00:00.000000Z")).unwrap()
}

/// What the other process does: opens the home, publishes `dfc(k: 1) = v` at `tx`, closes.
fn publish_dfc(dir: &TempDir, v: &str, tx: &str) {
    let r = open(dir);
    let tmp = TempDir::new("stale-pub");
    let f = jsonl(&tmp, "dfc.jsonl", &[&dfc_line(v, tx)]);
    r.publish(&f).unwrap();
}

/// A home holding `dfc(k: 1) = 10` (at T1) and the formula `total`.
fn home() -> TempDir {
    let dir = TempDir::new("stale-read");
    let r = open_early(&dir);
    r.define_stored("local/dfc", &sig(DFC_SIG)).unwrap();
    r.define_formula("local/total", TOTAL_SRC, &sig(TOTAL_SIG)).unwrap();
    drop(r);
    publish_dfc(&dir, "10", T1);
    dir
}

/// The value of the answer to `request`, as text.
fn value(r: &Resolver, request: &str) -> String {
    let reply = r.get(request).unwrap();
    let env = reply.envelope().unwrap_or_else(|| panic!("an envelope: {}", String::from_utf8_lossy(&reply.body)));
    let v = env
        .get("receipt")
        .and_then(|r| r.get("value"))
        .map(|v| Value::Object(vec![("value".to_string(), v.clone())]))
        .unwrap_or_else(|| panic!("a value in {}", String::from_utf8_lossy(&reply.body)));
    v.get("value").and_then(Value::as_str).unwrap().to_string()
}

#[test]
fn t1_a_formula_first_read_after_another_process_published_is_not_stale() {
    let dir = home();
    let a = open(&dir);
    assert_eq!(value(&a, DFC), "10");
    publish_dfc(&dir, "20", T2); // process B
    assert_eq!(value(&a, TOTAL), "40", "A reads total for the first time after B's publish: dfc is 20");
    // C: a fresh process.
    let c = open(&dir);
    assert_eq!(value(&c, TOTAL), "40", "a fresh process, first read");
    assert_eq!(value(&c, TOTAL), "40", "a fresh process, second read");
    assert_eq!(value(&c, DFC), "20");
}

#[test]
fn t2_a_formula_already_answered_follows_another_process_publish() {
    let dir = home();
    let a = open(&dir);
    assert_eq!(value(&a, DFC), "10");
    assert_eq!(value(&a, TOTAL), "20");
    publish_dfc(&dir, "20", T2); // process B
    assert_eq!(value(&a, DFC), "20", "A sees B's publish");
    assert_eq!(value(&a, TOTAL), "40", "and total follows it");
    let c = open(&dir);
    assert_eq!(value(&c, TOTAL), "40");
}

/// The MCP server (the path of `mcp` and of `serve`'s tools), T1's sequence.
#[test]
fn t5_the_mcp_get_tool_is_not_stale_after_another_process_published() {
    let dir = home();
    let srv = McpServer::new(Arc::new(open(&dir)));
    let get = |request: &str| {
        let v = tool(&srv, "get", &format!(r#"{{"request":"{request}"}}"#));
        let shown = everything(&v);
        let value =
            structured(&v).get("value").and_then(|x| x.get("value")).and_then(Value::as_str).map(str::to_string);
        (value.unwrap_or_else(|| panic!("a value in {shown}")), shown)
    };
    assert_eq!(get(DFC).0, "10");
    publish_dfc(&dir, "20", T2);
    let (total, shown) = get(TOTAL);
    assert_eq!(total, "40", "total after the publish: {shown}");
    let fresh = open(&dir);
    assert_eq!(value(&fresh, TOTAL), "40");
}

fn copy_key(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    std::fs::copy(from.join("machine.key"), to.join("machine.key")).unwrap();
}

/// T3. A home that holds what 0.7.0 stored: a computed `total` whose receipt cites the OLD `dfc` version, recorded after
/// the new `dfc` version. Built through the store's public API: the receipt of `total` over `dfc = 10` is made in a
/// scratch home with the same machine key and the same definitions (the receipt is signed and valid), then put into the
/// real home AFTER `dfc = 20` is published there (`put_receipt`, `put_computed`).
#[test]
fn t3_a_stale_stored_result_is_repaired_on_read() {
    let dir = home(); // dfc = 10 at T1
                      // The scratch home: same key, same definitions, same dfc = 10; total is read there, at dfc = 10.
    let scratch = TempDir::new("stale-scratch");
    drop(open(&dir));
    copy_key(dir.path(), scratch.path());
    let s = open_early(&scratch);
    s.define_stored("local/dfc", &sig(DFC_SIG)).unwrap();
    s.define_formula("local/total", TOTAL_SRC, &sig(TOTAL_SIG)).unwrap();
    drop(s);
    publish_dfc(&scratch, "10", T1);
    let s = open(&scratch);
    let reply = s.get(TOTAL).unwrap();
    let receipt: Receipt = reply
        .receipt()
        .unwrap_or_else(|| panic!("a receipt for total = 20 in {}", String::from_utf8_lossy(&reply.body)));
    let bytes = receipt_bytes(&receipt);
    let payload = json::parse(receipt.payload()).unwrap();
    let fn_hash = payload.get("cell").and_then(|c| c.get("fn_hash")).and_then(Value::as_str).unwrap().to_string();
    let cell_id = cell_id_of("local.invalid", "total", &fn_hash, "{}");
    let tx = receipt.tx().to_string();
    // The lineage check the engine wrote with that result in the scratch store (store 0.7.4's `held_check`).
    let (_, check) = s.store().held_check(&cell_id, &tx).unwrap().expect("the computed version of total");
    let lineage = check.expect("a lineage check written with the result").lineage;

    // The real home: dfc becomes 20, THEN the stale result is stored (so it is recorded after the new dfc version).
    publish_dfc(&dir, "20", T2);
    {
        let r = open(&dir);
        let h = r.store().put_receipt(&bytes).unwrap();
        // As the engine stores a result: with the lineage, born at the store's horizon NOW (after dfc = 20), as a
        // process that computed it after the publish would write it.
        let born = r.store().seq_horizon().unwrap();
        let now = datumesh_engine::SystemClock.now();
        r.store().put_computed_checked(&cell_id, &tx, &h, &lineage, (born, &now)).unwrap();
    }
    // A fresh process: the stale stored total must not be answered.
    let c = open(&dir);
    assert_eq!(value(&c, DFC), "20");
    assert_eq!(value(&c, TOTAL), "40", "the stored total cites dfc = 10, which is no longer dfc's latest version");
    assert_eq!(value(&c, TOTAL), "40", "and again");
}

// T4 (part 2: a result computed from an input replaced while it is being computed is not stored) is not written: the
// replacement must land between the engine's read of the input and the store of the result, inside one `get`, and the
// public API has no hook between the two; a test would need a race or a store wrapper that publishes during `get`
// (`Resolver::open` takes no store). Part 3 (T3) pins the same outcome from the read side.
