//! A what-if whose figure passes the fuel of one figure (10,000,000 units, SPEC 15.12) has a text of its own (provisional file name;
//! written before the check; `src/fetch.rs`, `scenario_over_the_limit`): it still names `E_FORMULA_BUDGET`, `10,000,000` and says to
//! ask a part, it says that a what-if keeps nothing, and it must NOT say that what a part works out is kept and not counted again
//! (a what-if keeps nothing, so a part asked first does not help). `get` and `calc` keep their text, which does say so
//! (`limit_named.rs` stays as it is). The world of `limit_named.rs`.
//!
//! 1. the single `whatif` through the MCP tool, the command line and `serve`; 2. a list of requests with one figure over the limit among two good
//!    ones, first and last: only that item has the error, with this text, and the good ones have their values; 3. `get` of the same
//!    figure keeps the old text; 4. `solve` keeps its own (limit_solve.rs).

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
use datumesh_local::serve::Server;
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};
use tools::{everything, is_error, jcs, q, structured, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const ROW_SIG: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;
const DAY_SIG: &str = r#"{"args": {"as_at": {"type": "date", "valid": true}}, "order": ["as_at"], "returns": {"type": "number", "unit": "1"}}"#;
const RANGE_SIG: &str = r#"{"args": {"from": {"type": "date", "valid": true}, "to": {"type": "date", "valid": true}}, "order": ["from", "to"], "returns": {"type": "number", "unit": "1"}}"#;

const WHOLE: &str = "local/lowest(from: 2026-01-01, to: 2026-04-30)";
const FIRST: &str = "local/lowest(from: 2026-01-01, to: 2026-03-01)";
const SECOND: &str = "local/lowest(from: 2026-03-02, to: 2026-04-30)";
/// A figure of its own for the list test: two years (730 enumerated days, far under 1,048,576), about 75 million steps: even with the
/// days its own first try finished it needs far more than a second try can do. Its days are not among the good ones'.
const HUGE: &str = "local/lowest(from: 2022-01-01, to: 2023-12-31)";
/// Two good figures whose days are not among the whole's: 60 days each, other days of another year.
const GOOD1: &str = "local/lowest(from: 2025-01-01, to: 2025-03-01)";
const GOOD2: &str = "local/lowest(from: 2025-06-01, to: 2025-07-30)";
const CELL: &str = r#"local/row(id: "r001")"#;

fn row_line(i: usize) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/row", "args": {{"id": {{"type": "string", "value": "r{i:03}"}}}}}}, "value": {{"type": "number", "value": "1"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new("limit-whatif");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    let sig = |t: &str| json::parse(t.as_bytes()).unwrap();
    r.define_stored("local/row", &sig(ROW_SIG)).unwrap();
    r.define_formula("local/day_sum", "sum(map(local/row(id: *), v -> v ^ 1024))", &sig(DAY_SIG)).unwrap();
    r.define_formula("local/lowest", "min(local/day_sum(as_at: [from .. to]))", &sig(RANGE_SIG)).unwrap();
    clock.set(T_PUB);
    let tmp = TempDir::new("limit-whatif-rows");
    let lines: Vec<String> = (1..=100).map(row_line).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    drop(r);
    (dir, home)
}

fn resolver(home: &Path) -> Arc<Resolver> {
    Arc::new(Resolver::open(Config::in_dir(home).unwrap()).unwrap())
}

/// The what-if's own text: the limit named, a part asked, a what-if keeps nothing, and no claim that a part is kept.
fn scenario_text(text: &str) {
    assert!(text.contains("E_FORMULA_BUDGET"), "names E_FORMULA_BUDGET: {text}");
    assert!(text.contains("10,000,000"), "names the limit: {text}");
    let lower = text.to_ascii_lowercase();
    assert!(lower.contains("part"), "says to ask a part: {text}");
    assert!(lower.contains("keeps nothing"), "says that a what-if keeps nothing: {text}");
    assert!(!lower.contains("kept"), "must not say that a part is kept: {text}");
    assert!(!lower.contains("not counted again"), "must not say that a part is not counted again: {text}");
}

/// The text of `get` and `calc`: it says what was finished is kept and not counted again (and to ask again).
fn get_text(text: &str) {
    assert!(text.contains("E_FORMULA_BUDGET") && text.contains("10,000,000"), "{text}");
    let lower = text.to_ascii_lowercase();
    assert!(lower.contains("kept") && lower.contains("not counted again"), "the old text: {text}");
    assert!(!lower.contains("keeps nothing"), "{text}");
}

/// 1. The single `whatif` through the MCP tool.
#[test]
fn the_mcp_whatif_over_the_limit_has_the_scenario_text() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    let w = tool(
        &srv,
        "whatif",
        &format!(r#"{{"request":{},"overrides":[{{"cell":{},"value":"-1"}}]}}"#, q(WHOLE), q(CELL)),
    );
    assert!(is_error(&w), "{}", jcs(&w));
    scenario_text(&everything(&w));
}

/// 1. The command line: on stderr, exit not 0.
#[test]
fn the_command_line_whatif_over_the_limit_has_the_scenario_text() {
    let (_d, home) = home();
    let set = format!("{CELL}=-1");
    let (code, out, err) = dm(&home, &["--offline", "whatif", WHOLE, "--set", &set]);
    assert_ne!(code, 0, "{out}");
    scenario_text(&err);
}

fn post(addr: std::net::SocketAddr, body: &str) -> (u16, Vec<u8>) {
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

/// 1. `serve`: POST /whatif, the error envelope with the text in `detail`.
#[test]
fn serve_whatif_over_the_limit_has_the_scenario_text_in_the_detail() {
    let (_d, home) = home();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(resolver(&home), "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    let body = format!(
        r#"{{"cell":{},"overrides":[{{"cell":{},"value":{{"type":"number","value":"-1"}}}}]}}"#,
        q(WHOLE),
        q(CELL)
    );
    let (status, reply) = post(addr, &body);
    assert!(status >= 400, "an error: {status}");
    let v = json::parse(&reply).unwrap();
    scenario_text(
        v.get("detail")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("a detail: {}", String::from_utf8_lossy(&reply))),
    );
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
}

/// 2. A list of requests (`request` takes one call or a list) with one figure over the limit among two good ones, first, in the middle
///    and last: only that item has the error, with this text, and the good ones have their values (each figure has the limit to itself).
///    The good ones' days are not the whole's: a part asked in the same list would finish days the whole then reads (below).
#[test]
fn a_list_with_one_figure_over_the_limit_gives_that_item_the_error_only() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    for order in [[HUGE, GOOD1, GOOD2], [GOOD1, GOOD2, HUGE], [GOOD1, HUGE, GOOD2]] {
        let rs: Vec<String> = order.iter().map(|r| q(r)).collect();
        let v = tool(
            &srv,
            "whatif",
            &format!(r#"{{"request":[{}],"overrides":[{{"cell":{},"value":"-1"}}]}}"#, rs.join(","), q(CELL)),
        );
        assert!(!is_error(&v), "{order:?}: {}", jcs(&v));
        let answers = match structured(&v).get("answers") {
            Some(Value::Array(a)) => a.clone(),
            other => panic!("answers: {other:?}"),
        };
        assert_eq!(answers.len(), 3);
        for (i, request) in order.iter().enumerate() {
            if *request == HUGE {
                assert!(answers[i].get("scenario").is_none(), "{order:?} item {i}: {}", jcs(&answers[i]));
                let detail = answers[i]
                    .get("detail")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("a detail: {}", jcs(&answers[i])));
                scenario_text(detail);
            } else {
                assert_eq!(
                    answers[i].get("scenario").and_then(|s| s.get("value")).and_then(Value::as_str),
                    Some("100"),
                    "{order:?} item {i}: {}",
                    jcs(&answers[i])
                );
                assert!(answers[i].get("error").is_none());
            }
        }
    }
}

/// 2b. The case where the halves are among the others: the two halves make the whole answerable (100 beside them, in any place: the
/// second try finds their days finished (theirs, and those of its own first try)), while the whole alone is over the limit.
#[test]
fn the_halves_in_the_same_list_make_the_whole_answerable_while_the_whole_alone_is_over_the_limit() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    let overrides = format!(r#""overrides":[{{"cell":{},"value":"-1"}}]"#, q(CELL));
    let alone = tool(&srv, "whatif", &format!(r#"{{"request":{},{overrides}}}"#, q(WHOLE)));
    assert!(is_error(&alone), "the whole alone is over the limit: {}", jcs(&alone));
    scenario_text(&everything(&alone));
    for order in [[WHOLE, FIRST, SECOND], [FIRST, WHOLE, SECOND], [FIRST, SECOND, WHOLE]] {
        let rs: Vec<String> = order.iter().map(|r| q(r)).collect();
        let v = tool(&srv, "whatif", &format!(r#"{{"request":[{}],{overrides}}}"#, rs.join(",")));
        assert!(!is_error(&v), "{order:?}: {}", jcs(&v));
        let answers = match structured(&v).get("answers") {
            Some(Value::Array(a)) => a.clone(),
            other => panic!("answers: {other:?}"),
        };
        for (i, request) in order.iter().enumerate() {
            assert_eq!(
                answers[i].get("scenario").and_then(|s| s.get("value")).and_then(Value::as_str),
                Some("100"),
                "{order:?}: {request} is answered, 100: {}",
                jcs(&answers[i])
            );
        }
    }
}

/// 3. `get` (and `calc`) of the same figure have the text of keeping at the limit (planner's note 25-21: what a stopped question had finished is
///    kept, and asking again goes on); a what-if's text is its own and unchanged. A home of its own for each surface: the same question asked again on
///    the same home goes on and may answer 100.
#[test]
fn get_and_calc_of_the_same_figure_say_what_was_kept_and_to_ask_again() {
    let again = |text: &str| assert!(text.to_ascii_lowercase().contains("ask the same question again"), "{text}");
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    let g = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(WHOLE)));
    assert!(is_error(&g), "{}", jcs(&g));
    get_text(&everything(&g));
    again(&everything(&g));
    let (_d2, home2) = self::home();
    let srv = McpServer::new(resolver(&home2));
    let c = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, q(WHOLE)));
    assert!(is_error(&c), "{}", jcs(&c));
    get_text(&everything(&c));
    again(&everything(&c));
    let (_d3, home3) = self::home();
    let (code, out, err) = dm(&home3, &["--offline", "get", WHOLE]);
    assert_ne!(code, 0, "{out}");
    get_text(&err);
    again(&err);
}
