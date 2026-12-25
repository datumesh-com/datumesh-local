//! datumesh-local, memory of a long process (track 1, 25 Dec; planner's requirement after experiments'
//! QUESTION-for-build-8: one long `datumesh mcp` process held 5.6 GB after about 2,900 questions on a class pack of
//! 2,432 rows). A home of 2,432 rows in the shape of the pack's `rowdate` design (five stored per-row functions: net,
//! vat, account, other side and date; a balance formula over the slices of them), made here by the test's own code.
//! Different questions are asked through one `McpServer` (the same code as `datumesh mcp`), and the process's own
//! RssAnon (from /proc/self/status) is read. The measurement runs in a child process (this binary again, one test),
//! so that no other test shares its memory.
//!
//! Bound (planner): a whole process stays under 1 GB over 3,000 different questions. Asserted: RssAnon under 1 GiB at
//! the end, and growth from question 500 (or from question 100 in the ordinary run) under 256 MB: the engine's kept
//! answers and lists are bounded at 256 MB by its own estimate, and the growth after warm-up cannot honestly be
//! more than that bound plus allocator slack. A leak of the size seen (about 1.9 MB a question) fails both.
//! No new API: it passes today only if today's process is already under the bound, which is the question.
//!
//! The ordinary suite: 300 questions. Behind #[ignore]: 3,000.

#![cfg(target_os = "linux")]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::sync::Arc;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::Value;
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use files_host::publisher_home;
use tools::{is_error, q, result, structured, tool};

const ROWS: usize = 2432;
const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const CODES: [&str; 36] = [
    "1100", "1200", "1210", "2100", "2200", "2201", "2202", "4000", "4010", "5000", "5010", "6000", "6100", "6200",
    "6300", "6400", "7000", "7100", "7200", "7300", "7400", "7500", "7600", "7700", "7800", "7900", "8000", "8100",
    "8200", "1300", "1400", "0030", "0040", "2300", "3000", "3200",
];

fn sig(t: &str) -> Value {
    datumesh_core::json::parse(t.as_bytes()).unwrap()
}

fn row_sig(returns: &str) -> Value {
    sig(&format!(
        r#"{{"args": {{"row": {{"type": "string", "valid": false}}}}, "order": ["row"], "returns": {returns}}}"#
    ))
}

/// A small deterministic generator (no dependency): the rows' accounts, net amounts and dates.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

/// (account, net, day of 2025 as an ISO date) of each row.
fn rows() -> Vec<(&'static str, u64, String)> {
    let mut g = Lcg(7);
    (0..ROWS)
        .map(|_| {
            let a = CODES[g.next(CODES.len() as u64) as usize];
            let net = 2000 + g.next(398_000);
            let day = g.next(365) as i64;
            (a, net, iso(day))
        })
        .collect()
}

/// The day `n` of 2025 (0 = 1 January) as a date.
fn iso(n: i64) -> String {
    let days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let (mut m, mut d) = (0, n);
    while d >= days[m] {
        d -= days[m];
        m += 1;
    }
    format!("2025-{:02}-{:02}", m + 1, d + 1)
}

fn cell(f: &str, row: &str, ty: &str, value: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/{f}", "args": {{"row": {{"type": "string", "value": "{row}"}}}}}}, "value": {{"type": "{ty}", "value": "{value}"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "A made-up book row."}}"#
    )
}

const BALANCE: &str = r#"sum(local/net(row: *) * map(filter(local/account(row: *), a -> a = account), a -> 1) * map(filter(local/rdate(row: *), d -> d <= as_at), d -> 1))"#;

/// The home: the five stored functions, the balance formula, 2,432 rows of each.
fn home(dir: &TempDir, data: &[(&'static str, u64, String)]) -> Arc<Resolver> {
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_stored("local/net", &row_sig(r#"{"type": "number", "unit": "1"}"#)).unwrap();
    r.define_stored("local/account", &row_sig(r#""string""#)).unwrap();
    r.define_stored("local/rdate", &row_sig(r#""date""#)).unwrap();
    r.define_formula(
        "local/balance",
        BALANCE,
        &sig(r#"{"args": {"account": {"type": "string", "valid": false}, "as_at": {"type": "date", "valid": false}}, "order": ["account", "as_at"], "returns": {"type": "number", "unit": "1"}}"#),
    )
    .unwrap();
    clock.set(T_PUB);
    let mut lines = Vec::new();
    for (i, (a, net, d)) in data.iter().enumerate() {
        let id = format!("R{:05}", i + 1);
        lines.push(cell("net", &id, "number", &net.to_string()));
        lines.push(cell("account", &id, "string", a));
        lines.push(cell("rdate", &id, "date", d));
    }
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let tmp = TempDir::new("long-process-rows");
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    clock.set("2026-12-02T10:00:00.000000Z");
    Arc::new(r)
}

/// Question `i`: the balance of an account at a day (3,000 different ones: 36 accounts by 365 days).
fn question(i: usize) -> (String, &'static str, String) {
    let account = CODES[i % CODES.len()];
    let day = (i / CODES.len()) % 365;
    let as_at = iso(day as i64);
    (format!(r#"local/balance(account: {}, as_at: {as_at})"#, q(account)), account, as_at)
}

fn rss_anon_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("RssAnon:")).expect("RssAnon in /proc/self/status");
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn child() {
    let n: usize = std::env::var("LP_N").unwrap().parse().unwrap();
    let from: usize = std::env::var("LP_FROM").unwrap().parse().unwrap();
    let data = rows();
    let dir = TempDir::new("long-process");
    let srv = McpServer::new(home(&dir, &data));
    let mut at_from = 0;
    for i in 0..n {
        let (formula, account, as_at) = question(i);
        let v = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, q(&formula)));
        assert!(!is_error(&v), "question {i}: {formula}: {}", String::from_utf8_lossy(&result(&v).to_jcs()));
        // Every 50th answer is checked against the rows themselves: right, as the pack's expected.json is.
        if i % 50 == 0 {
            let want: u64 =
                data.iter().filter(|(a, _, d)| *a == account && d.as_str() <= as_at.as_str()).map(|r| r.1).sum();
            let got = structured(&v).get("value").and_then(Value::as_str).unwrap_or("?").to_string();
            assert_eq!(got.parse::<f64>().unwrap(), want as f64, "question {i}: {formula}");
        }
        if i + 1 == from {
            at_from = rss_anon_kb();
        }
    }
    println!("LP_RSSANON_KB={at_from},{}", rss_anon_kb());
}

const MARGIN_KB: u64 = 256 * 1024;
const ABSOLUTE_KB: u64 = 1024 * 1024;

fn check(name: &str, questions: usize, from: usize) {
    if std::env::var_os("LP_CHILD").is_some() {
        child();
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1", "--include-ignored"])
        .env("LP_CHILD", "1")
        .env("LP_N", questions.to_string())
        .env("LP_FROM", from.to_string())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "the child\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    let line = stdout.lines().find_map(|l| l.split_once("LP_RSSANON_KB=").map(|p| p.1));
    let line = line.expect("the child's measurement");
    let (a, b) = line.split_once(',').unwrap();
    let (a, b): (u64, u64) = (a.trim().parse().unwrap(), b.trim().parse().unwrap());
    assert!(
        b < a + MARGIN_KB,
        "RssAnon grew from {a} kB (question {from}) to {b} kB (question {questions}): over {MARGIN_KB} kB"
    );
    assert!(b < ABSOLUTE_KB, "RssAnon {b} kB after {questions} questions: over {ABSOLUTE_KB} kB");
}

/// The ordinary suite: 300 different questions on 2,432 rows, growth from question 100.
#[test]
fn a_long_process_stays_flat_over_300_questions() {
    check("a_long_process_stays_flat_over_300_questions", 300, 100);
}

/// The planner's measure: 3,000 different questions, growth from question 500; under 1 GiB.
#[test]
#[ignore = "3,000 questions: run on request"]
fn a_long_process_stays_under_a_gigabyte_over_3000_questions() {
    check("a_long_process_stays_under_a_gigabyte_over_3000_questions", 3000, 500);
}
