//! datumesh-local 0.5.7, item 5 of 2 Dec (CONTRACT-item5-rate-limited-reads.md): a refused read is never
//! an absent cell, `licence accept` says when the register could not be read, and a define is never absent
//! to a calc made at once.
//!
//! # The test-only setting (the implementer follows it)
//!
//! **`DATUMESH_TEST_RATE_PATIENCE_MS`**, an environment variable read by the one patience helper that serves
//! every read (`send_cell`, `patient`, the slice pages, the register reads). When it is set to a whole number
//! of milliseconds, a read keeps waiting out 429s (each wait `Retry-After` clamped to 1..60 s, as in
//! production) until that many milliseconds have passed since its first attempt, instead of 60 s; then the
//! read is refused (`E_RATE_LIMITED`). Unset, empty or not a number: the default, 60 s. It is documented as
//! being for tests only. These tests set it to [`PATIENCE_MS`] (3 s) for the whole test binary, before any
//! resolver is opened; the variable is read when a read starts (or when the resolver opens: both work, since
//! it is set first).
//!
//! # The 429s
//!
//! A [`Gate`] stands between the resolver and a mesh (the in-process test mesh of `common`, or the fake of
//! production in `support/prod_mesh.rs`): a plain HTTP proxy on 127.0.0.1 that answers the requests its rule
//! picks with what the mesh's limiter answers, `429` with `Retry-After: 1` and
//! `{"outcome":"rate_limited","retry_after_seconds":1}`, either every time or for the first `n` picked
//! requests, and forwards every other request to the mesh unchanged. The resolver's `peers` point the mesh's
//! host at the gate.
//!
//! # The tests
//!
//! * (a) a calc whose input reads get 429 past the patience fails with `E_RATE_LIMITED`, never
//!   `E_FORMULA_ABSENT`, the detail naming the host; it waited (more than one attempt) and stopped within
//!   the test patience, not 60 s;
//! * (b) a calc whose input reads get 429 twice and then succeed answers the value;
//! * (c) `licence accept` with the register's cell reads refused prints, on the line after
//!   `register dataset …`, `  licence hash: the register could not be read (<reason>)`, the reason saying it
//!   was rate limited; records the acceptance without a hash; exits 0;
//! * (d) `licence accept` with the register readable prints `  licence hash <64 hex>` as before (passes on
//!   0.5.6: a guard);
//! * (e) a calc over a range of one series (`last_before(@boe/bank_rate(*), 2026-11-05, 30 d)`, whose range is
//!   read by production's `/x/interval`, `fetch_range`) whose interval requests get 429 past the patience
//!   fails with `E_RATE_LIMITED` naming the host, never `E_INPUT_UNAVAILABLE` "status 429", never
//!   `E_FORMULA_ABSENT`; one whose interval request gets 429 twice and then succeeds answers the value;
//! * (f) the MCP tool `interval` (`Resolver::interval`, its own `/x/interval` read): every request 429 is a
//!   refusal naming `E_RATE_LIMITED`, the host and the last Retry-After, after the test patience; 429 twice
//!   and then answered returns the members;
//! * define then calc: `datumesh define` and at once `datumesh calc` of the function just defined, 20 rounds
//!   with no sleep, then 20 calcs of it in a tight loop; every run answers (a guard).

mod common;
#[path = "support/prod_mesh.rs"]
mod prod_mesh;
#[path = "support/tools.rs"]
mod tools;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use common::*;
use datumesh_core::json::{self, Value};
use prod_mesh::{
    agent_refusal, bank_value_on_or_before, fresh_home, objects_with, ProdMesh, TREASURY_LICENCE,
    TREASURY_REGISTER_HASH,
};

/// The name of the test-only patience setting (see the module documentation).
const PATIENCE_VAR: &str = "DATUMESH_TEST_RATE_PATIENCE_MS";
/// The patience these tests set: 3 s.
const PATIENCE_MS: u64 = 3000;

/// Sets the test patience for the whole binary, once, before any resolver is opened.
fn short_patience() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| std::env::set_var(PATIENCE_VAR, PATIENCE_MS.to_string()));
}

// ---------------------------------------------------------------------------------------------
// The gate: a proxy that answers 429 to the requests its rule picks
// ---------------------------------------------------------------------------------------------

type Rule = Box<dyn Fn(&str) -> bool + Send + Sync>;

struct GateState {
    backend: String,
    rule: Rule,
    /// How many picked requests are still to be refused; negative: every one.
    refuse_left: Mutex<i64>,
    refused: AtomicU64,
    forwarded_picked: AtomicU64,
}

pub struct Gate {
    pub origin: String,
    state: Arc<GateState>,
}

impl Gate {
    /// A gate in front of `backend` (`http://127.0.0.1:<port>`): the requests whose target (path and query,
    /// percent-decoded) `rule` picks are refused with 429 `refuse` times (`None`: always), then forwarded.
    fn start(backend: &str, refuse: Option<u64>, rule: impl Fn(&str) -> bool + Send + Sync + 'static) -> Gate {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(GateState {
            backend: backend.trim_start_matches("http://").trim_end_matches('/').to_string(),
            rule: Box::new(rule),
            refuse_left: Mutex::new(refuse.map_or(-1, |n| n as i64)),
            refused: AtomicU64::new(0),
            forwarded_picked: AtomicU64::new(0),
        });
        let st = state.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let st = st.clone();
                std::thread::spawn(move || serve(conn, &st));
            }
        });
        Gate { origin, state }
    }

    /// The picked requests answered 429 so far.
    fn refused(&self) -> u64 {
        self.state.refused.load(Ordering::SeqCst)
    }

    /// The picked requests forwarded to the mesh so far.
    fn forwarded_picked(&self) -> u64 {
        self.state.forwarded_picked.load(Ordering::SeqCst)
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One request on `conn`: read whole (head and `content-length` body), refused or forwarded, then the
/// connection is closed.
fn serve(mut conn: TcpStream, st: &GateState) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        match conn.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let length: usize = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok())?
        })
        .unwrap_or(0);
    while buf.len() < head_end + length {
        match conn.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let target = head.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("").to_string();
    if (st.rule)(&pct_decode(&target)) {
        let refuse = {
            let mut left = st.refuse_left.lock().unwrap();
            match *left {
                n if n < 0 => true,
                0 => false,
                _ => {
                    *left -= 1;
                    true
                }
            }
        };
        if refuse {
            st.refused.fetch_add(1, Ordering::SeqCst);
            let body = br#"{"outcome":"rate_limited","retry_after_seconds":1}"#;
            let _ = write!(
                conn,
                "HTTP/1.1 429 Too Many Requests\r\ncontent-type: application/json\r\nretry-after: 1\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = conn.write_all(body);
            let _ = conn.flush();
            return;
        }
        st.forwarded_picked.fetch_add(1, Ordering::SeqCst);
    }
    // Forwarded as it came, with `Connection: close`, the mesh's answer read to its end.
    let mut rewritten = String::new();
    for (i, line) in head[..head_end - 4].split("\r\n").enumerate() {
        if i > 0 && line.split(':').next().is_some_and(|k| k.trim().eq_ignore_ascii_case("connection")) {
            continue;
        }
        rewritten.push_str(line);
        rewritten.push_str("\r\n");
    }
    rewritten.push_str("Connection: close\r\n\r\n");
    let Ok(mut up) = TcpStream::connect(&st.backend) else { return };
    let _ = up.write_all(rewritten.as_bytes());
    let _ = up.write_all(&buf[head_end..]);
    let _ = up.flush();
    let mut answer = Vec::new();
    let _ = up.read_to_end(&mut answer);
    let _ = conn.write_all(&answer);
    let _ = conn.flush();
}

// ---------------------------------------------------------------------------------------------
// Homes and the command line
// ---------------------------------------------------------------------------------------------

/// A home as 0.5.0 made it (the test mesh as forward mesh, `ecb/` and `local/` short names), the test
/// mesh's host reached at `origin`.
fn home_at(origin: &str) -> TempDir {
    let dir = TempDir::new("l057");
    in_dir_050(dir.path()).unwrap();
    let path = dir.path().join("config.json");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"peers\": {}", &format!("\"peers\": {{\"{HOST}\": \"{origin}\"}}"))).unwrap();
    dir
}

fn run(dir: &TempDir, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), dir.path().to_string_lossy().into_owned()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn parse(out: &str) -> Value {
    json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("not JSON: {out}: {e:?}"))
}

/// A calc over one stored cell of the test mesh (a calc takes qualified names).
const CALC: &str = r#"mesh-test.datumesh.com/ecb/fx_rate(base: "EUR", quote: "USD", date: 2026-10-30) * 2"#;

/// A `/cell/` request for the test mesh's `fx_rate`.
fn is_fx_cell(target: &str) -> bool {
    target.starts_with("/cell/") && target.contains("fx_rate")
}

// ---------------------------------------------------------------------------------------------
// (a), (b): a calc's input reads
// ---------------------------------------------------------------------------------------------

#[test]
fn a_calc_whose_reads_stay_rate_limited_fails_with_e_rate_limited_not_e_formula_absent() {
    short_patience();
    let up = upstream();
    let gate = Gate::start(&up.origin, None, is_fx_cell);
    let dir = home_at(&gate.origin);
    let started = Instant::now();
    let (code, out, err) = run(&dir, &["calc", CALC]);
    let took = started.elapsed();
    let all = format!("{out}\n{err}");
    assert!(gate.refused() >= 1, "the calc read the cell through the gate: {all}");
    assert!(
        !all.contains("E_FORMULA_ABSENT"),
        "a refused read is not an absent cell (the 2 Dec defect): exit {code}, {all}"
    );
    assert!(all.contains("E_RATE_LIMITED"), "the refusal is E_RATE_LIMITED: exit {code}, {all}");
    assert_eq!(code, 1, "exit as for other remote failures: {all}");
    assert!(!out.contains("\"calculation\""), "no calculation is written: {out}");
    // The detail names the host and the last Retry-After.
    // (Outside the function's own name, which the formula has.)
    assert!(err.replace(&format!("{HOST}/ecb/"), "").contains(HOST), "the detail names the host: {err}");
    assert!(err.to_lowercase().contains("retry after"), "the detail names the last Retry-After: {err}");
    // It waited out the 429s (more than one attempt), for the test patience, not for 60 s.
    assert!(gate.refused() >= 2, "more than one attempt: {} refused", gate.refused());
    assert!(
        took >= Duration::from_millis(PATIENCE_MS),
        "the read waited until the patience ({PATIENCE_VAR}={PATIENCE_MS}) had passed: {took:?}"
    );
    assert!(took < Duration::from_secs(30), "{PATIENCE_VAR} shortens the 60 s patience: {took:?}");
}

#[test]
fn a_calc_whose_reads_are_rate_limited_a_few_times_then_answer_gets_the_value() {
    short_patience();
    let up = upstream();
    // The value, asked straight of the mesh.
    let direct = home_at(&up.origin);
    let (code, out, err) = run(&direct, &["calc", CALC]);
    assert_eq!(code, 0, "{err}");
    let want = parse(&out);
    // Through a gate that refuses the cell twice, then lets it through.
    let gate = Gate::start(&up.origin, Some(2), is_fx_cell);
    let dir = home_at(&gate.origin);
    let (code, out, err) = run(&dir, &["calc", CALC]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(gate.refused(), 2, "the cell was refused twice first");
    assert!(gate.forwarded_picked() >= 1, "then it was read");
    let got = parse(&out);
    assert_eq!(s(&got, "kind"), "calculation", "{out}");
    assert_eq!(s(&got, "value"), s(&want, "value"), "{out}");
    assert!(!s(&got, "value").is_empty(), "{out}");
}

// ---------------------------------------------------------------------------------------------
// (c), (d): licence accept and the register
// ---------------------------------------------------------------------------------------------

/// A `/cell/` read of one of the register's datasets (its `licence_hash`, `licence_clauses`, ...).
fn is_register_cell(target: &str) -> bool {
    target.starts_with("/cell/") && target.contains("register/dataset")
}

fn licence_records(dir: &TempDir, licence: &str) -> Vec<Value> {
    let p = dir.path().join("licences.json");
    let v = json::parse(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap();
    let mut all = Vec::new();
    objects_with(&v, "accepted_at", &mut all);
    all.into_iter().filter(|r| r.get("licence").and_then(Value::as_str) == Some(licence)).cloned().collect()
}

fn is_hash_line(line: &str) -> bool {
    line.strip_prefix("  licence hash ")
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
}

#[test]
fn licence_accept_with_the_register_refused_says_so_and_still_records() {
    short_patience();
    let prod = ProdMesh::start(true);
    let gate = Gate::start(&prod.origin, None, is_register_cell);
    let dir = fresh_home(&[("datumesh.com", &gate.origin)]);
    let (code, out, err) = run(&dir, &["licence", "accept", TREASURY_LICENCE]);
    let all = format!("{out}\n{err}");
    assert!(gate.refused() >= 1, "the register's cells were read through the gate: {all}");
    assert_eq!(code, 0, "the consent is the user's: exit 0: {all}");
    let lines: Vec<&str> = out.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("register dataset "))
        .unwrap_or_else(|| panic!("the register's dataset is listed (its slice was read): {all}"));
    let next = lines.get(at + 1).copied().unwrap_or("");
    assert!(
        next.starts_with("  licence hash: the register could not be read (") && next.ends_with(')'),
        "the line after `register dataset …` says the register could not be read: {all}"
    );
    assert!(next.to_lowercase().contains("rate limited"), "the reason is the rate limit: {next}");
    assert!(!lines.iter().any(|l| is_hash_line(l)), "no hash is printed: {all}");
    assert!(out.contains(&format!("recorded: {TREASURY_LICENCE} accepted at")), "the acceptance is recorded: {all}");
    let rec = licence_records(&dir, TREASURY_LICENCE);
    assert_eq!(rec.len(), 1, "{rec:?}");
    assert!(
        rec[0].get("register_licence_hash").is_none_or(|h| matches!(h, Value::Null)),
        "recorded without a hash: {:?}",
        rec[0]
    );
}

#[test]
fn licence_accept_with_the_register_readable_prints_the_hash_as_before() {
    short_patience();
    let prod = ProdMesh::start(true);
    let gate = Gate::start(&prod.origin, Some(0), is_register_cell);
    let dir = fresh_home(&[("datumesh.com", &gate.origin)]);
    let (code, out, err) = run(&dir, &["licence", "accept", TREASURY_LICENCE]);
    let all = format!("{out}\n{err}");
    assert_eq!(code, 0, "{all}");
    assert_eq!(gate.refused(), 0);
    assert!(gate.forwarded_picked() >= 1, "the register's cells were read through the gate: {all}");
    let lines: Vec<&str> = out.lines().collect();
    let at = lines.iter().position(|l| l.starts_with("register dataset ")).unwrap_or_else(|| panic!("{all}"));
    assert_eq!(lines.get(at + 1).copied(), Some(format!("  licence hash {TREASURY_REGISTER_HASH}").as_str()), "{all}");
    assert!(!all.contains("could not be read"), "{all}");
    let rec = licence_records(&dir, TREASURY_LICENCE);
    assert_eq!(rec.len(), 1, "{rec:?}");
    assert_eq!(s(&rec[0], "register_licence_hash"), TREASURY_REGISTER_HASH);
}

// ---------------------------------------------------------------------------------------------
// (e): a range of one series, read by `/x/interval`
// ---------------------------------------------------------------------------------------------

/// A lookup over a bounded range of Bank Rate: the fake production mesh answers the range by `/x/interval`
/// (a ranged slice has no URI on production), the path `fetch_range` reads.
const RANGED: &str = "last_before(@boe/bank_rate(*), 2026-11-05, 30 d)";

fn is_interval(target: &str) -> bool {
    target.starts_with("/x/interval/")
}

#[test]
fn a_range_read_that_stays_rate_limited_fails_with_e_rate_limited() {
    short_patience();
    let prod = ProdMesh::start(true);
    let gate = Gate::start(&prod.origin, None, is_interval);
    let dir = fresh_home(&[("datumesh.com", &gate.origin)]);
    let started = Instant::now();
    let (code, out, err) = run(&dir, &["calc", RANGED]);
    let took = started.elapsed();
    let all = format!("{out}\n{err}");
    assert!(gate.refused() >= 1, "the range was read by /x/interval through the gate: {all}");
    assert!(!all.contains("E_FORMULA_ABSENT"), "a refused read is not an absent cell: exit {code}, {all}");
    assert!(!all.contains("status 429"), "a 429 is not passed on as an unavailable input: exit {code}, {all}");
    assert!(!all.contains("E_INPUT_UNAVAILABLE"), "a 429 is not E_INPUT_UNAVAILABLE: exit {code}, {all}");
    assert!(all.contains("E_RATE_LIMITED"), "the refusal is E_RATE_LIMITED: exit {code}, {all}");
    assert_eq!(code, 1, "exit as for other remote failures: {all}");
    assert!(!out.contains("\"calculation\""), "no calculation is written: {out}");
    // (Outside the function's own name, which the request path has.)
    assert!(err.replace("datumesh.com/relay/", "").contains("datumesh.com"), "the detail names the host: {err}");
    assert!(err.to_lowercase().contains("retry after"), "the detail names the last Retry-After: {err}");
    // It waited out the 429s, for the test patience, not for 60 s.
    assert!(gate.refused() >= 2, "more than one attempt: {} refused", gate.refused());
    assert!(
        took >= Duration::from_millis(PATIENCE_MS),
        "the read waited until the patience ({PATIENCE_VAR}={PATIENCE_MS}) had passed: {took:?}"
    );
    assert!(took < Duration::from_secs(30), "{PATIENCE_VAR} shortens the 60 s patience: {took:?}");
}

#[test]
fn a_range_read_rate_limited_twice_then_answered_gets_the_value() {
    short_patience();
    let prod = ProdMesh::start(true);
    let gate = Gate::start(&prod.origin, Some(2), is_interval);
    let dir = fresh_home(&[("datumesh.com", &gate.origin)]);
    let (code, out, err) = run(&dir, &["calc", RANGED]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(gate.refused(), 2, "the interval was refused twice first");
    assert!(gate.forwarded_picked() >= 1, "then it was read");
    let got = parse(&out);
    assert_eq!(s(&got, "kind"), "calculation", "{out}");
    assert_eq!(s(&got, "value"), bank_value_on_or_before("2026-11-05"), "{out}");
}

// ---------------------------------------------------------------------------------------------
// (f): the MCP tool `interval`
// ---------------------------------------------------------------------------------------------

/// The ten-year par yield over 2026-11-16..2026-11-24: six members on the fake production mesh.
const INTERVAL_ARGS: &str =
    r#"{"function":"treasury/par_yield","keys":{"tenor":"10Y"},"from":"2026-11-16","to":"2026-11-24"}"#;

fn mcp_server(origin: &str) -> (TempDir, datumesh_local::mcp::McpServer) {
    let dir = fresh_home(&[("datumesh.com", origin)]);
    let r = datumesh_local::Resolver::open(datumesh_local::Config::in_dir(dir.path()).unwrap()).unwrap();
    (dir, datumesh_local::mcp::McpServer::new(Arc::new(r)))
}

#[test]
fn the_interval_tool_refuses_with_e_rate_limited_when_the_mesh_stays_rate_limited() {
    short_patience();
    let prod = ProdMesh::start(true);
    let gate = Gate::start(&prod.origin, None, is_interval);
    let (_dir, srv) = mcp_server(&gate.origin);
    let started = Instant::now();
    let v = tools::tool(&srv, "interval", INTERVAL_ARGS);
    let took = started.elapsed();
    let text = agent_refusal(&v);
    assert!(gate.refused() >= 1, "the interval was asked through the gate: {text}");
    assert!(text.contains("E_RATE_LIMITED"), "the refusal names E_RATE_LIMITED: {text}");
    // (Outside the function's own name, which the request path has.)
    assert!(text.replace("datumesh.com/relay/", "").contains("datumesh.com"), "the refusal names the host: {text}");
    assert!(text.to_lowercase().contains("retry after"), "the refusal names the last Retry-After: {text}");
    assert!(gate.refused() >= 2, "more than one attempt: {} refused", gate.refused());
    assert!(
        took >= Duration::from_millis(PATIENCE_MS),
        "the read waited until the patience ({PATIENCE_VAR}={PATIENCE_MS}) had passed: {took:?}"
    );
    assert!(took < Duration::from_secs(30), "{PATIENCE_VAR} shortens the 60 s patience: {took:?}");
}

#[test]
fn the_interval_tool_rate_limited_twice_then_answered_returns_the_members() {
    short_patience();
    let prod = ProdMesh::start(true);
    let gate = Gate::start(&prod.origin, Some(2), is_interval);
    let (_dir, srv) = mcp_server(&gate.origin);
    let v = tools::tool(&srv, "interval", INTERVAL_ARGS);
    assert!(!tools::is_error(&v), "{}", tools::everything(&v));
    assert_eq!(gate.refused(), 2, "the interval was refused twice first");
    assert!(gate.forwarded_picked() >= 1, "then it was read");
    let sc = tools::structured(&v);
    assert_eq!(tools::arr(sc, "members").len(), 6, "{}", tools::jcs(sc));
}

// ---------------------------------------------------------------------------------------------
// Define then calc
// ---------------------------------------------------------------------------------------------

const CLOSED_SIG: &str =
    r#"{"args": {"date": {"type": "date", "valid": true}}, "order": ["date"], "returns": "boolean"}"#;
const CLOSED_SRC: &str = r#"mesh-test.datumesh.com/ecb/holiday(calendar: "TARGET", date: date)"#;

/// `calc <formula>` answers `value` (exit 0, a calculation).
#[track_caller]
fn calc_answers(dir: &TempDir, formula: &str, value: &str, what: &str) {
    let (code, out, err) = run(dir, &["calc", formula]);
    assert_eq!(code, 0, "{what}: {formula}: {out}\n{err}");
    let v = parse(&out);
    assert_eq!(s(&v, "kind"), "calculation", "{what}: {out}");
    assert_eq!(s(&v, "value"), value, "{what}: {out}");
}

#[test]
fn a_define_then_at_once_a_calc_of_it_answers_every_time() {
    short_patience();
    let up = upstream();
    let dir = home_at(&up.origin);
    let mut last = String::new();
    for i in 0..20 {
        let name = format!("local/closed{i}");
        let (code, out, err) = run(&dir, &["define", &name, "--formula", CLOSED_SRC, "--signature", CLOSED_SIG]);
        assert_eq!(code, 0, "round {i}: the define: {out}\n{err}");
        assert!(out.contains(&format!("local.invalid/closed{i}")), "round {i}: {out}");
        // At once, no sleep: a calc of the function just defined (Christmas is a TARGET holiday).
        let (date, want) = if i % 2 == 0 { ("2026-12-25", "true") } else { ("2026-12-24", "false") };
        calc_answers(&dir, &format!("{name}(date: {date})"), want, &format!("round {i}, right after the define"));
        last = name;
    }
    // The last one, 20 times in a tight loop.
    for k in 0..20 {
        let (date, want) = if k % 2 == 0 { ("2026-12-25", "true") } else { ("2026-12-24", "false") };
        calc_answers(&dir, &format!("{last}(date: {date})"), want, &format!("loop {k}"));
    }
}
