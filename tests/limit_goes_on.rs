//! A question that stops at the limit of steps (10,000,000, SPEC 15.12) keeps the figures it had finished, says so, and goes on when it is
//! asked again (BRIEF-keeping-at-the-limit.md, "The second file"; track 1, 25 Dec; test writer's; not compiled or run when written). The texts
//! are in src/fetch.rs (`over_the_limit`, `past_over_the_limit`). The world of `limit_named.rs`: 100 recorded rows, `local/day_sum(as_at)` a
//! figure of about 103,000 steps for each day, plus here
//! `local/balance(as_at) = if as_at <= 2026-01-01 then 0 else local/balance(as_at: as_at - 1d) + local/day_sum(as_at: as_at)`: 250 days are
//! about 25.7 million steps, so the real limit needs three questions (the first two stop). Each `dm` call is a new resolver on the same home,
//! as a new process is.
//!
//! 1. the command line: exit not 0, the text says "The N figures it had finished are kept" and to ask the same question again; N equals the
//!    new rows in the store; then the answer, equal to a home asked in small parts from the start;
//! 2. the same through MCP and through `serve` (the text in the `Datumesh-Detail` header), one try each;
//! 3. `calc` of the last day: the same text and the same going on;
//! 4. with 0: one figure alone over the limit (`local/heavy`): the text says it had finished no figure and to ask in parts, and does NOT advise
//!    asking the same again; a second try says the same and writes nothing;
//! 5. a question with an asof (`calc --asof`): says that it keeps nothing; no row grows;
//! 6. `whatif` keeps its own text: limit_whatif.rs stays as it is and is not repeated here;
//! 7. a list (`get` of a range of days) that stops: the days already worked out are not worked out again at the next try (rows).
//!
//! Expected red until the source runs: all of 1 to 5 and 7 are new behaviour (the released text says nothing was kept); 6 is green already.
//! The formula text `if ... then ... else` with `as_at - 1d` and a date literal `2026-01-01` is as docs/formula.md writes its balance.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::serve::{encode_path, Server};
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};
use tools::{everything, is_error, q, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const ROW_SIG: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;
const DAY_SIG: &str = r#"{"args": {"as_at": {"type": "date", "valid": true}}, "order": ["as_at"], "returns": {"type": "number", "unit": "1"}}"#;
const RANGE_SIG: &str = r#"{"args": {"from": {"type": "date", "valid": true}, "to": {"type": "date", "valid": true}}, "order": ["from", "to"], "returns": {"type": "number", "unit": "1"}}"#;
const DAYS: i64 = 250;
const WHOLE: &str = "local/lowest(from: 2026-01-01, to: 2026-04-30)";

fn row_line(i: usize) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/row", "args": {{"id": {{"type": "string", "value": "r{i:03}"}}}}}}, "value": {{"type": "number", "value": "1"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

/// The date `n` days after 2026-01-01 (civil calendar arithmetic).
fn date_plus(n: i64) -> String {
    let z = days_from_civil(2026, 1, 1) + n + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

/// Days since 1970-01-01 of a civil date, less the 719,468 `date_plus` adds back.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn balance_at(n: i64) -> String {
    format!("local/balance(as_at: {})", date_plus(n))
}

fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new("limit-goes-on");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    let sig = |t: &str| json::parse(t.as_bytes()).unwrap();
    r.define_stored("local/row", &sig(ROW_SIG)).unwrap();
    r.define_formula("local/day_sum", "sum(map(local/row(id: *), v -> v ^ 1024))", &sig(DAY_SIG)).unwrap();
    r.define_formula("local/lowest", "min(local/day_sum(as_at: [from .. to]))", &sig(RANGE_SIG)).unwrap();
    r.define_formula(
        "local/balance",
        "if as_at <= 2026-01-01 then 0 else local/balance(as_at: as_at - 1d) + local/day_sum(as_at: as_at)",
        &sig(DAY_SIG),
    )
    .unwrap();
    // One figure alone over the limit: 110 terms of 1,029 steps over 100 rows, about 11.3 million.
    let terms = vec!["v ^ 1024"; 110].join(" + ");
    r.define_formula("local/heavy", &format!("sum(map(local/row(id: *), v -> {terms}))"), &sig(DAY_SIG)).unwrap();
    clock.set(T_PUB);
    let tmp = TempDir::new("limit-goes-on-rows");
    let lines: Vec<String> = (1..=100).map(row_line).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    drop(r);
    (dir, home)
}

fn resolver(home: &Path) -> Arc<Resolver> {
    Arc::new(Resolver::open(Config::in_dir(home).unwrap()).unwrap())
}

/// The computed versions the home's store holds.
fn rows(home: &Path) -> i64 {
    let c =
        rusqlite::Connection::open_with_flags(home.join("store.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    c.query_row("SELECT count(*) FROM computed_versions", [], |r| r.get(0)).unwrap()
}

/// N of "The N figures it had finished are kept" (or "The one figure it had finished is kept"); None when the text does not say.
fn kept_in(text: &str) -> Option<i64> {
    if text.contains("The one figure it had finished is kept") {
        return Some(1);
    }
    let rest = &text[text.find("The ")? + 4..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(|c| *c != ',').collect();
    if digits.is_empty() || !rest.contains("figures it had finished are kept") {
        return None;
    }
    digits.parse().ok()
}

fn goes_on(text: &str) {
    assert!(text.contains("E_FORMULA_BUDGET") && text.contains("10,000,000"), "{text}");
    assert!(
        text.contains("figures it had finished") || text.contains("figure it had finished"),
        "says what it kept: {text}"
    );
    assert!(text.contains("kept"), "{text}");
    assert!(
        text.to_ascii_lowercase().contains("ask the same question again"),
        "says to ask the same question again: {text}"
    );
}

fn value_of(out: &str) -> String {
    let v = json::parse(out.lines().next().unwrap_or("").trim_end().as_bytes())
        .unwrap_or_else(|e| panic!("not JSON: {out}: {e:?}"));
    let r = v.get("receipt").unwrap_or(&v);
    match r.get("value") {
        Some(Value::String(s)) => s.clone(),
        other => panic!("no value: {other:?} in {out}"),
    }
}

/// The balance of the last day as a home asked in small parts from the start gives it.
fn reference_balance() -> String {
    let (_d, home) = home();
    let mut last = String::new();
    for n in [30, 60, 90, 120, 150, 180, 210, DAYS] {
        let (code, out, err) = dm(&home, &["--offline", "get", &balance_at(n)]);
        assert_eq!(code, 0, "the part up to day {n}: {out}\n{err}");
        last = value_of(&out);
    }
    last
}

// ---- 1 ---------------------------------------------------------------------------------------------------------------------

/// 1. The command line: each stop keeps figures and says so, N equals the new rows, the third question answers, equal to the parts.
#[test]
fn g1_the_command_line_goes_on_when_asked_again() {
    let (_d, home) = home();
    let top = balance_at(DAYS);
    let mut stops = 0;
    let mut answer = None;
    for _ in 0..5 {
        let before = rows(&home);
        let (code, out, err) = dm(&home, &["--offline", "get", &top]);
        if code == 0 {
            answer = Some(value_of(&out));
            break;
        }
        stops += 1;
        goes_on(&err);
        let n = kept_in(&err).unwrap_or_else(|| panic!("the text gives the number of figures: {err}"));
        assert!(n > 0, "{err}");
        assert_eq!(rows(&home) - before, n, "N equals the new rows in the store: {err}");
    }
    eprintln!("limit_goes_on: g1: {stops} questions stopped before the answer");
    assert!((2..=3).contains(&stops), "two or three questions are needed: {stops}");
    assert_eq!(
        answer.expect("it goes on to the end"),
        reference_balance(),
        "equal to a home asked in small parts from the start"
    );
}

// ---- 2 ---------------------------------------------------------------------------------------------------------------------

fn http_get(addr: std::net::SocketAddr, path: &str) -> (u16, String, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "GET {path} HTTP/1.0\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&buf[..split]).into_owned();
    (head.lines().next().unwrap().split(' ').nth(1).unwrap().parse().unwrap(), head, buf[split + 4..].to_vec())
}

fn header(head: &str, name: &str) -> String {
    head.lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
        .unwrap_or_default()
}

/// 2. MCP: one try; the error's text says what was kept and to ask again; the rows grew by that many.
#[test]
fn g2_mcp_says_what_it_kept_and_to_ask_again() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    let before = rows(&home);
    let g = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(&balance_at(DAYS))));
    assert!(is_error(&g), "{}", tools::jcs(&g));
    let text = everything(&g);
    goes_on(&text);
    assert_eq!(rows(&home) - before, kept_in(&text).expect("the number"), "{text}");
}

/// 2. `serve`: one try; the text is in the `Datumesh-Detail` header.
#[test]
fn g2_serve_says_what_it_kept_and_to_ask_again() {
    let (_d, home) = home();
    let before = rows(&home);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(resolver(&home), "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    let (status, head, _) = http_get(addr, &format!("/cell/{}", encode_path(&balance_at(DAYS))));
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
    assert!(status >= 500, "{status}");
    let detail = header(&head, "Datumesh-Detail");
    goes_on(&detail);
    assert_eq!(rows(&home) - before, kept_in(&detail).expect("the number"), "{detail}");
}

// ---- 3 ---------------------------------------------------------------------------------------------------------------------

/// 3. `calc` of the last day: the same text, the same going on, the same answer.
#[test]
fn g3_calc_of_the_last_day_goes_on_too() {
    let (_d, home) = home();
    let formula = balance_at(DAYS);
    let mut stops = 0;
    let mut answer = None;
    for _ in 0..5 {
        let before = rows(&home);
        let (code, out, err) = dm(&home, &["--offline", "calc", &formula]);
        if code == 0 {
            answer = Some(value_of(&out));
            break;
        }
        stops += 1;
        goes_on(&err);
        assert_eq!(rows(&home) - before, kept_in(&err).expect("the number"), "{err}");
    }
    assert!((2..=3).contains(&stops), "two or three questions are needed: {stops}");
    assert_eq!(answer.expect("it goes on to the end"), reference_balance());
}

// ---- 4 ---------------------------------------------------------------------------------------------------------------------

/// 4. With 0: one figure alone over the limit. The text says it had finished no figure and to ask in parts, and does NOT advise asking the
///    same again; a second try says the same and writes nothing.
#[test]
fn g4_one_figure_alone_over_the_limit_keeps_nothing_and_says_to_ask_a_part() {
    let (_d, home) = home();
    let before = rows(&home);
    let mut texts = Vec::new();
    for _ in 0..2 {
        let (code, out, err) = dm(&home, &["--offline", "get", "local/heavy(as_at: 2026-02-01)"]);
        assert_ne!(code, 0, "{out}");
        let lower = err.to_ascii_lowercase();
        assert!(err.contains("E_FORMULA_BUDGET") && err.contains("10,000,000"), "{err}");
        assert!(lower.contains("no figure"), "says it had finished no figure: {err}");
        assert!(lower.contains("part"), "says to ask in parts: {err}");
        assert!(!lower.contains("ask the same question again"), "must not advise asking the same again: {err}");
        assert!(!lower.contains("goes on from there"), "{err}");
        assert_eq!(rows(&home), before, "nothing written");
        texts.push(err);
    }
    assert_eq!(texts[0], texts[1], "a second try says the same");
}

// ---- 5 ---------------------------------------------------------------------------------------------------------------------

/// 5. A question with an asof says that it keeps nothing; no row grows.
#[test]
fn g5_a_question_with_an_asof_keeps_nothing_and_says_so() {
    let (_d, home) = home();
    let before = rows(&home);
    let (code, out, err) =
        dm(&home, &["--offline", "calc", &balance_at(DAYS), "--asof", "2026-12-10T00:00:00.000000Z"]);
    assert_ne!(code, 0, "{out}");
    let lower = err.to_ascii_lowercase();
    assert!(err.contains("E_FORMULA_BUDGET") && err.contains("10,000,000"), "{err}");
    assert!(lower.contains("keeps nothing"), "says that it keeps nothing: {err}");
    assert!(!lower.contains("ask the same question again"), "{err}");
    assert_eq!(rows(&home), before, "no row grows");
}

// ---- 7 ---------------------------------------------------------------------------------------------------------------------

/// 7. A list (`get` of a range of days, 120 days: about 12.4 million steps) that stops: whatever it says, the days already worked out are
///    not worked out again at the next try. Rows grow with each stop, and the whole is 120 days and the minimum: no more than 125 rows in all.
#[test]
fn g7_a_list_that_stops_does_not_work_its_days_out_again() {
    let (_d, home) = home();
    let start = rows(&home);
    let mut seen = start;
    let mut answer = None;
    for k in 1..=4 {
        let (code, out, err) = dm(&home, &["--offline", "get", WHOLE]);
        let now = rows(&home);
        eprintln!("limit_goes_on: g7: try {k}: exit {code}, rows {seen} -> {now}");
        if code == 0 {
            answer = Some(value_of(&out));
            break;
        }
        assert!(err.contains("E_FORMULA_BUDGET"), "{err}");
        assert!(now > seen, "a stop that finished days keeps them: rows {seen} -> {now}: {err}");
        seen = now;
    }
    assert_eq!(answer.expect("it goes on to the end"), "100");
    let total = rows(&home) - start;
    assert!((120..=125).contains(&total), "120 days (and the minimum) worked out once each: {total} rows");
}

// ---- 8 ---------------------------------------------------------------------------------------------------------------------

/// 8. After a correction that changes no day (a row recorded again as -1: `v ^ 1024` is 1 again, so every day's receipt still cites the old list, and the
///    old checks are not trusted), the stopped question says "kept" and "ask the same question again", not "no figure": the days it ran again got a
///    trusted check, so asking on goes on and it answers. (SEEN on a real home: 365 balances, one corrected cell, `Some(0)` said, and false.)
#[test]
fn g8_a_correction_that_changes_no_day_still_says_what_was_kept_and_goes_on() {
    let (_d, home) = home();
    // Held: the 120 days, in the questions it takes.
    for _ in 0..5 {
        let (code, _, _) = dm(&home, &["--offline", "get", WHOLE]);
        if code == 0 {
            break;
        }
    }
    let (code, out, err) = dm(&home, &["--offline", "get", WHOLE]);
    assert_eq!(code, 0, "setup: the whole is held: {out}\n{err}");
    // One row recorded again with the same value, later; the old marks are spoiled (as an older program's checks would be).
    {
        let mut c = Config::in_dir(&home).unwrap();
        c.offline = true;
        let at = "2026-12-02T10:00:00.000000Z";
        let r = Resolver::open_with_clock(c, ManualClock::new(at)).unwrap();
        let tmp = TempDir::new("limit-goes-on-correction");
        // Recorded as -1: `v ^ 1024` gives 1 again, so the list changes and no day does (the same value again would change no member's value).
        let line = row_line(1).replace(T_PUB, at).replace(r#""value": "1""#, r#""value": "-1""#);
        r.publish(&jsonl(&tmp, "correction.jsonl", &[&line])).unwrap();
    }
    rusqlite::Connection::open(home.join("store.sqlite"))
        .unwrap()
        .execute("UPDATE computed_checks SET mark = ''", [])
        .unwrap();
    let mut answer = None;
    let mut stops = 0;
    for _ in 0..6 {
        let (code, out, err) = dm(&home, &["--offline", "get", WHOLE]);
        if code == 0 {
            answer = Some(value_of(&out));
            break;
        }
        stops += 1;
        goes_on(&err);
        assert!(!err.to_ascii_lowercase().contains("no figure"), "the days it ran again are kept: {err}");
    }
    eprintln!("limit_goes_on: g8: {stops} questions stopped after the correction");
    assert!(stops >= 1, "the correction made the figures run again, so a question stops");
    assert_eq!(answer.expect("asked on, it answers"), "100");
}
