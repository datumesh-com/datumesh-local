//! datumesh-local, kept lists across a process's own writes (track 1, 25 Dec). Each new question stores versions of its
//! own, so `catch_up` used to see the store's horizon move and call `clear_memo`, dropping the engine's kept lists and all
//! answers. The change under test: kept lists survive `clear_memo`; the memo survives versions this process issued
//! itself; another writer's few versions are told one by one, many clear. What these tests pin is the contract that must
//! hold either way: after ANOTHER process wrote, the next answer is right at once.
//!
//! Two opens of one home stand for two processes (as tests/stale_read_071.rs does): A is the long-lived process, the
//! foreign writes are made by fresh opens. A is asked through the resolver's `get` and through the MCP server's `get` and
//! `calc` tools (the handlers `serve` and `mcp` share); the HTTP `serve` loop itself is not driven here.
//!
//! "The list is read once" cannot be counted: the local store is sealed, a resolver's store is SQLite, and local offers
//! no statement or row counter. The only measure left is time, so that test is `#[ignore]` and uses a wide margin; the
//! engine's counted tests (datumesh-engine tests/kept_lists.rs, kept_across_clear.rs) count the statements.
//!
//! LEFT OUT, said plainly: a foreign withdrawal (a withdrawal receipt needs a publisher's key; no local command signs one:
//! the engine's tests cover it), a class defined again (needs class descriptors with method hashes; the engine's clear
//! tests cover the lists), and a files peer's members arriving (needs the peer fixtures of tests/files_*.rs).
//! Nothing here uses new API. The foreign binding is `define_formula` under a new name, and the same name again when
//! the home lets it rebind (the expected value follows `Defined::bound`).

mod common;
#[path = "support/tools.rs"]
mod tools;

use std::sync::Arc;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use tools::{is_error, q, structured, tool};

const NET_SIG: &str = r#"{"args": {"row": {"type": "string", "valid": false}}, "order": ["row"], "returns": {"type": "number", "unit": "1"}}"#;
const TOT_SIG: &str = r#"{"args": {"k": {"type": "integer", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;
const TOT_SRC: &str = "sum(local/net(row: *)) + k";
const MEMBERS: usize = 300;

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

fn tx(n: usize) -> String {
    format!("2026-12-{:02}T{:02}:{:02}:00.000000Z", 2 + n / 3600, (n / 60) % 60, n % 60)
}

fn net_line(row: usize, v: i64, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/net", "args": {{"row": {{"type": "string", "value": "R{row:05}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A made-up row."}}"#
    )
}

fn open(dir: &TempDir) -> Resolver {
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    Resolver::open(c).unwrap()
}

/// What the stored list holds: the model the answers are checked against.
struct Model {
    nets: Vec<i64>,
    /// The next transaction number for a foreign write.
    n: usize,
}

impl Model {
    fn total(&self) -> i64 {
        self.nets.iter().sum()
    }
}

fn home() -> (TempDir, Model) {
    let dir = TempDir::new("own-writes");
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    let r = Resolver::open_with_clock(c, ManualClock::new("2026-11-15T10:00:00.000000Z")).unwrap();
    r.define_stored("local/net", &sig(NET_SIG)).unwrap();
    r.define_formula("local/tot", TOT_SRC, &sig(TOT_SIG)).unwrap();
    drop(r);
    let nets: Vec<i64> = (0..MEMBERS).map(|i| 10 + (i as i64 * 7) % 91).collect();
    let lines: Vec<String> = nets.iter().enumerate().map(|(i, v)| net_line(i + 1, *v, &tx(0))).collect();
    let tmp = TempDir::new("own-writes-rows");
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    open(&dir).publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    (dir, Model { nets, n: 1 })
}

/// Another process: opens the home, runs `f`, closes.
fn foreign(dir: &TempDir, f: impl FnOnce(&Resolver)) {
    let r = open(dir);
    f(&r);
}

fn publish_nets(dir: &TempDir, m: &mut Model, changes: &[(usize, i64)]) {
    let t = tx(m.n);
    m.n += 1;
    let lines: Vec<String> = changes.iter().map(|(i, v)| net_line(i + 1, *v, &t)).collect();
    for (i, v) in changes {
        if *i < m.nets.len() {
            m.nets[*i] = *v;
        } else {
            m.nets.resize(*i + 1, 0);
            m.nets[*i] = *v;
        }
    }
    let tmp = TempDir::new("own-writes-foreign");
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    foreign(dir, |r| {
        r.publish(&jsonl(&tmp, "f.jsonl", &refs)).unwrap();
    });
}

/// How A is asked: the resolver's get, the MCP server's get tool, its calc tool.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Get,
    McpGet,
    McpCalc,
}

struct A {
    r: Arc<Resolver>,
    srv: McpServer,
    way: Way,
}

impl A {
    fn new(dir: &TempDir, way: Way) -> A {
        let r = Arc::new(open(dir));
        A { srv: McpServer::new(r.clone()), r, way }
    }

    /// The value of the question number `k` (a new one each time): total + k, by the way A is asked.
    fn ask(&self, name: &str, k: i64) -> f64 {
        let text = match self.way {
            Way::Get => {
                let reply = self.r.get(&format!("local.invalid/{name}(k: {k})")).unwrap();
                let env = reply.envelope().unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&reply.body)));
                env.get("receipt")
                    .and_then(|r| r.get("value"))
                    .and_then(|v| v.get("value"))
                    .and_then(Value::as_str)
                    .unwrap()
                    .to_string()
            }
            Way::McpGet => {
                let v = tool(&self.srv, "get", &format!(r#"{{"request":"local.invalid/{name}(k: {k})"}}"#));
                assert!(!is_error(&v), "{k}: {}", tools::everything(&v));
                structured(&v).get("value").and_then(|x| x.get("value")).and_then(Value::as_str).unwrap().to_string()
            }
            Way::McpCalc => {
                let v = tool(
                    &self.srv,
                    "calc",
                    &format!(r#"{{"formula":{}}}"#, q(&format!("sum(local/net(row: *)) + {k}"))),
                );
                assert!(!is_error(&v), "{k}: {}", tools::everything(&v));
                structured(&v).get("value").and_then(Value::as_str).unwrap().to_string()
            }
        };
        text.parse().unwrap()
    }

    fn check(&self, m: &Model, k: i64, what: &str) {
        assert_eq!(self.ask("tot", k), (m.total() + k) as f64, "{what}: {:?} question {k}", self.way);
    }
}

const WAYS: [Way; 3] = [Way::Get, Way::McpGet, Way::McpCalc];

/// Every question new, A warm: each is right (A's own questions store versions of their own).
#[test]
fn every_own_question_is_new_and_right() {
    for way in WAYS {
        let (dir, m) = home();
        let a = A::new(&dir, way);
        for k in 1..=30 {
            a.check(&m, k, "own");
        }
    }
}

/// A new member, stored by another process between two questions: the next answer is right at once.
#[test]
fn a_foreign_member_is_in_the_next_answer() {
    for way in WAYS {
        let (dir, mut m) = home();
        let a = A::new(&dir, way);
        for k in 1..=10 {
            a.check(&m, k, "before");
        }
        publish_nets(&dir, &mut m, &[(MEMBERS + 5, 1000)]);
        a.check(&m, 11, "after the new member");
        a.check(&m, 3, "an old question after the new member");
    }
}

/// A correction of a member.
#[test]
fn a_foreign_correction_is_in_the_next_answer() {
    for way in WAYS {
        let (dir, mut m) = home();
        let a = A::new(&dir, way);
        for k in 1..=10 {
            a.check(&m, k, "before");
        }
        publish_nets(&dir, &mut m, &[(7, 5000)]);
        a.check(&m, 11, "after the correction");
        publish_nets(&dir, &mut m, &[(7, 6000)]);
        a.check(&m, 12, "after the second correction");
    }
}

/// A new binding: a function another process defined, and the same name defined again (the expected value follows
/// whether the home rebound it).
#[test]
fn a_foreign_binding_is_in_the_next_answer() {
    for way in [Way::Get, Way::McpGet] {
        let (dir, m) = home();
        let a = A::new(&dir, way);
        for k in 1..=10 {
            a.check(&m, k, "before");
        }
        foreign(&dir, |r| {
            r.define_formula("local/tot2", "sum(local/net(row: *)) + k + 1000", &sig(TOT_SIG)).unwrap();
        });
        assert_eq!(a.ask("tot2", 4), (m.total() + 4 + 1000) as f64, "{way:?}: a function defined by another process");
        let mut rebound = false;
        foreign(&dir, |r| {
            rebound = r
                .define_formula("local/tot", "sum(local/net(row: *)) + k + 7", &sig(TOT_SIG))
                .map(|d| d.bound)
                .unwrap_or(false);
        });
        let extra = if rebound { 7 } else { 0 };
        assert_eq!(
            a.ask("tot", 5),
            (m.total() + 5 + extra) as f64,
            "{way:?}: the name defined again (rebound {rebound})"
        );
    }
}

/// A member, a correction and a new binding all stored between two questions.
#[test]
fn several_foreign_writes_at_once() {
    for way in [Way::Get, Way::McpGet] {
        let (dir, mut m) = home();
        let a = A::new(&dir, way);
        for k in 1..=10 {
            a.check(&m, k, "before");
        }
        publish_nets(&dir, &mut m, &[(3, 4000), (MEMBERS + 1, 2000)]);
        foreign(&dir, |r| {
            r.define_formula("local/tot3", "sum(local/net(row: *)) + k + 3", &sig(TOT_SIG)).unwrap();
        });
        publish_nets(&dir, &mut m, &[(9, 300)]);
        a.check(&m, 11, "after all of them");
        assert_eq!(a.ask("tot3", 2), (m.total() + 2 + 3) as f64);
    }
}

/// Hundreds of own questions between two foreign writes: each right, and the second foreign write at once.
#[test]
fn hundreds_of_own_questions_between_two_foreign_writes() {
    for way in WAYS {
        let (dir, mut m) = home();
        let a = A::new(&dir, way);
        publish_nets(&dir, &mut m, &[(1, 111)]);
        for k in 1..=300 {
            if k % 10 == 0 {
                a.check(&m, k, "own run");
            } else {
                let _ = a.ask("tot", k);
            }
        }
        publish_nets(&dir, &mut m, &[(2, 222), (MEMBERS + 9, 9)]);
        a.check(&m, 301, "after the second foreign write");
        a.check(&m, 10, "an earlier question after it");
    }
}

/// A foreign write of more versions than any bound a process would tell one by one (1,500 members at once).
#[test]
fn a_foreign_write_of_very_many_versions() {
    for way in [Way::Get, Way::McpCalc] {
        let (dir, mut m) = home();
        let a = A::new(&dir, way);
        for k in 1..=10 {
            a.check(&m, k, "before");
        }
        let changes: Vec<(usize, i64)> = (0..1500).map(|i| (MEMBERS + i, 1 + (i as i64 % 13))).collect();
        publish_nets(&dir, &mut m, &changes);
        a.check(&m, 11, "after 1,500 foreign versions");
        let more: Vec<(usize, i64)> = (0..50).map(|i| (i, 500 + i as i64)).collect();
        publish_nets(&dir, &mut m, &more);
        a.check(&m, 12, "after 50 more");
    }
}

/// Time only (see the file's header): once the list is kept, 60 new questions cost far less each than the first. The
/// margin is wide (half) because a time is the only measure local has.
#[test]
#[ignore = "timing: the list read once; run on request"]
fn the_list_is_read_once_for_many_new_questions() {
    let (dir, m) = home();
    let a = A::new(&dir, Way::Get);
    let t0 = std::time::Instant::now();
    a.check(&m, 1, "cold");
    let cold = t0.elapsed();
    let t1 = std::time::Instant::now();
    for k in 2..=61 {
        a.check(&m, k, "warm");
    }
    let each = t1.elapsed() / 60;
    assert!(each * 2 < cold, "cold {cold:?}, a later new question {each:?}");
}
