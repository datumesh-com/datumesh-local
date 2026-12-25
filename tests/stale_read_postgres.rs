//! datumesh-local, the stale read on PostgreSQL when the horizon reads 0 (track 1, 25 Dec). `seq_horizon` is 0 on
//! PostgreSQL while a writer of versions is in flight, that is while another connection holds the store's advisory lock
//! (`VERSION_SEQ_LOCK` 7412030007, `pg_advisory_xact_lock` in an open transaction). `Resolver::catch_up` took two zeros in a
//! row for "nothing moved", so a long-lived process that read the horizon as 0, was then told nothing of a version another
//! process published, and read the horizon as 0 again, kept its memo and answered the old value. A horizon of 0 must always
//! clear the memo and forget what was seen.
//!
//! Steps, a formula over one stored cell (10), A the long-lived resolver:
//!   1. another connection takes the lock; on a thread A asks the formula (it reads the horizon, 0, then waits in the store's
//!      barrier); the lock is released after about 300 ms: A answers 10;
//!   2. another resolver on the same home publishes 20;
//!   3. the lock again, A asked on a thread, released after about 300 ms: 20 is right (the old answer was 10).
//!
//! The control is the same without the locks. A precondition says so when the horizon is not 0 with the lock held.
//!
//! Needs a PostgreSQL server: `DATUMESH_TEST_PG` (a URL with a user that may create databases; the password is part of
//! it); without it each test says so on stderr and returns. Each test makes a database of its own and drops it.

#![cfg(unix)]

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::{Config, Resolver};

const DFC_SIG: &str = r#"{"args": {"k": {"type": "integer", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;
const TOTAL_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
const TOTAL_SRC: &str = "local/dfc(k: 1) + 0";
const TOTAL: &str = "local.invalid/total()";
const T1: &str = "2026-12-01T10:00:00.000000Z";
const T2: &str = "2026-12-02T10:00:00.000000Z";
const LOCK: i64 = 7412030007;

/// A database of this test on the server of `DATUMESH_TEST_PG`, dropped when it goes.
struct Db {
    admin: String,
    name: String,
    url: String,
}

fn db(what: &str) -> Option<Db> {
    let Ok(admin) = std::env::var("DATUMESH_TEST_PG") else {
        eprintln!("DATUMESH_TEST_PG is not set: {what} needs a PostgreSQL server");
        return None;
    };
    static N: AtomicU64 = AtomicU64::new(0);
    let name = format!("sr_{}_{}_{}", what, std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    postgres::Client::connect(&admin, postgres::NoTls)
        .expect("connect")
        .batch_execute(&format!("CREATE DATABASE {name}"))
        .unwrap();
    let (path, query) = match admin.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (admin.clone(), None),
    };
    let (base, _) = path.rsplit_once('/').unwrap();
    let url = match query {
        Some(q) => format!("{base}/{name}?{q}"),
        None => format!("{base}/{name}"),
    };
    Some(Db { admin, name, url })
}

impl Drop for Db {
    fn drop(&mut self) {
        if let Ok(mut c) = postgres::Client::connect(&self.admin, postgres::NoTls) {
            let _ = c.batch_execute(&format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.name));
        }
    }
}

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

fn config(dir: &TempDir, db: &Db) -> Config {
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.store = Some(db.url.clone());
    c.offline = true;
    c
}

/// A new open of the home: a new "process".
fn open(dir: &TempDir, db: &Db) -> Resolver {
    Resolver::open(config(dir, db)).unwrap()
}

fn dfc_line(v: &str, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/dfc", "args": {{"k": {{"type": "integer", "value": "1"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A test cell."}}"#
    )
}

/// What the other process does: opens the home, publishes dfc(k: 1) = v at tx, closes.
fn publish_dfc(dir: &TempDir, db: &Db, v: &str, tx: &str) {
    let r = open(dir, db);
    let tmp = TempDir::new("stale-pg-pub");
    r.publish(&jsonl(&tmp, "dfc.jsonl", &[&dfc_line(v, tx)])).unwrap();
}

/// A home on `db` holding dfc(k: 1) = 10 (at T1) and the formula `total` = dfc + 0.
fn home(db: &Db) -> TempDir {
    let dir = TempDir::new("stale-read-pg");
    let r = Resolver::open_with_clock(config(&dir, db), ManualClock::new("2026-11-15T10:00:00.000000Z")).unwrap();
    r.define_stored("local/dfc", &sig(DFC_SIG)).unwrap();
    r.define_formula("local/total", TOTAL_SRC, &sig(TOTAL_SIG)).unwrap();
    drop(r);
    publish_dfc(&dir, db, "10", T1);
    dir
}

fn value(r: &Resolver, request: &str) -> String {
    let reply = r.get(request).unwrap();
    let env = reply.envelope().unwrap_or_else(|| panic!("an envelope: {}", String::from_utf8_lossy(&reply.body)));
    let v = env.get("receipt").and_then(|r| r.get("value")).and_then(|v| v.get("value")).and_then(Value::as_str);
    v.unwrap_or_else(|| panic!("a value in {}", String::from_utf8_lossy(&reply.body))).to_string()
}

/// A connection that holds the store's writers' lock until `release`.
struct Locked(postgres::Client);

fn lock(db: &Db) -> Locked {
    let mut c = postgres::Client::connect(&db.url, postgres::NoTls).unwrap();
    c.batch_execute("BEGIN").unwrap();
    c.execute("SELECT pg_advisory_xact_lock($1)", &[&LOCK]).unwrap();
    Locked(c)
}

impl Locked {
    fn release(mut self) {
        self.0.batch_execute("COMMIT").unwrap();
    }
}

/// Asks A on a thread while the lock is held; releases it after about 300 ms; A's answer.
fn ask_during_a_write(a: &Arc<Resolver>, db: &Db) -> String {
    let held = lock(db);
    assert_eq!(
        a.store().seq_horizon().unwrap(),
        0,
        "precondition: with a writer of versions in flight the horizon reads 0 (else this test does not test the fault)"
    );
    let asker = {
        let a = a.clone();
        std::thread::spawn(move || value(&a, TOTAL))
    };
    std::thread::sleep(Duration::from_millis(300));
    held.release();
    asker.join().unwrap()
}

#[test]
fn a_horizon_of_zero_twice_does_not_keep_a_stale_answer() {
    let Some(db) = db("zero") else { return };
    let dir = home(&db);
    let a = Arc::new(open(&dir, &db));
    assert_eq!(ask_during_a_write(&a, &db), "10", "step 1");
    publish_dfc(&dir, &db, "20", T2);
    assert_eq!(ask_during_a_write(&a, &db), "20", "step 3: the horizon reads 0 again, and 20 was published meanwhile");
    // Without the lock: the new value too.
    assert_eq!(value(&a, TOTAL), "20");
}

/// The control: the same without the locks.
#[test]
fn the_control_without_the_locks() {
    let Some(db) = db("control") else { return };
    let dir = home(&db);
    let a = Arc::new(open(&dir, &db));
    assert_eq!(value(&a, TOTAL), "10", "step 1");
    publish_dfc(&dir, &db, "20", T2);
    assert_eq!(value(&a, TOTAL), "20", "step 3");
}
