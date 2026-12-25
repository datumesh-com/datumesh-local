//! When a question runs over the fuel of one question (10,000,000 units, SPEC 15.12), the answer says so (SPEC 5.5, 15.11,
//! 15.12; provisional file name). Written before the code.
//!
//! 1. The envelope keeps the spec's form: outcome `error`, error `E_EVAL_UNAVAILABLE`, no member the spec does not have
//!    (`resolved` and `fn_hash` are allowed). Checked here by the member names; core's `check_answer` is not run (it needs
//!    the request's cell id and the machine's key document: left to a test with that world).
//! 2. Beside the envelope the reason: it contains `E_FORMULA_BUDGET`, `10,000,000` and says to ask it in parts. The command
//!    line `get`: on stderr, exit not 0; the MCP `get` (both profiles), `calc` and `whatif`: in the error's text; `serve`
//!    `GET /cell/...`: in the header `Datumesh-Detail`. Only those parts are asserted, not the sentence.
//! 3. The advice is true: the first half of the range, the second half, then the whole range give the right value (100).
//! 4. Another failure does not claim a limit: a cell with no value and a division by zero have no `E_FORMULA_BUDGET`.
//!
//! The way to the limit without a million rows: `x ^ n` costs n units (a whole n up to 1024). 100 recorded rows of 1,
//! `local/day_sum(as_at) = sum(map(local/row(id: *), v -> v ^ 1024))` (about 100 x 1,029 units a day) and
//! `local/lowest(from, to) = min(local/day_sum(as_at: [from .. to]))`: 120 days is over the limit, halves of 60 are not.

//! CORRECTED 25 Dec (the writer's, the reason): since "keeping at the limit" (planner's note 25-21) a stopped `get` or `calc` KEEPS the figures it
//! had finished, and its text says so ("The N figures it had finished are kept and not counted again: ask the same question again, and it goes
//! on from there"; "part" only when nothing was finished). So the text of `get` and `calc` is checked for E_FORMULA_BUDGET, 10,000,000, "kept" and
//! "again"; each surface has a home of its own, because the SAME question asked again on the same home goes on and may answer 100; a what-if keeps
//! its own text (limit_whatif.rs); and a figure that alone is over the limit has the text with nothing finished (`nothing_finished`).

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
use datumesh_local::mcp::{McpServer, Profile};
use datumesh_local::serve::{encode_path, Server};
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};
use tools::{everything, is_error, jcs, q, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const ROW_SIG: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;
const DAY_SIG: &str = r#"{"args": {"as_at": {"type": "date", "valid": true}}, "order": ["as_at"], "returns": {"type": "number", "unit": "1"}}"#;
const RANGE_SIG: &str = r#"{"args": {"from": {"type": "date", "valid": true}, "to": {"type": "date", "valid": true}}, "order": ["from", "to"], "returns": {"type": "number", "unit": "1"}}"#;
const A_SIG: &str = r#"{"args": {"a": {"type": "number", "unit": "1", "valid": false}}, "order": ["a"], "returns": {"type": "number", "unit": "1"}}"#;

const WHOLE: &str = "local/lowest(from: 2026-01-01, to: 2026-04-30)";
const FIRST: &str = "local/lowest(from: 2026-01-01, to: 2026-03-01)";
const SECOND: &str = "local/lowest(from: 2026-03-02, to: 2026-04-30)";
const NO_VALUE: &str = r#"local/row(id: "nobody")"#;
const DIV_ZERO: &str = "local/dz(a: 0)";
const CYCLE: &str = "local/selfloop(a: 1)";

fn row_line(i: usize) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/row", "args": {{"id": {{"type": "string", "value": "r{i:03}"}}}}}}, "value": {{"type": "number", "value": "1"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new("limit-named");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    let sig = |t: &str| json::parse(t.as_bytes()).unwrap();
    r.define_stored("local/row", &sig(ROW_SIG)).unwrap();
    r.define_formula("local/day_sum", "sum(map(local/row(id: *), v -> v ^ 1024))", &sig(DAY_SIG)).unwrap();
    r.define_formula("local/lowest", "min(local/day_sum(as_at: [from .. to]))", &sig(RANGE_SIG)).unwrap();
    // One figure alone over the limit: 110 terms of 1,029 steps over 100 rows, about 11.3 million (the text with nothing finished).
    let terms = vec!["v ^ 1024"; 110].join(" + ");
    r.define_formula("local/heavy", &format!("sum(map(local/row(id: *), v -> {terms}))"), &sig(DAY_SIG)).unwrap();
    r.define_formula("local/dz", "1 / a", &sig(A_SIG)).unwrap();
    // a cycle: a cell that reads itself at the same arguments is an E_EVAL_UNAVAILABLE that is not a limit
    r.define_formula("local/selfloop", "@local/selfloop(a: a)", &sig(A_SIG)).unwrap();
    clock.set(T_PUB);
    let tmp = TempDir::new("limit-named-rows");
    let lines: Vec<String> = (1..=100).map(row_line).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    drop(r);
    (dir, home)
}

fn resolver(home: &Path) -> Arc<Resolver> {
    Arc::new(Resolver::open(Config::in_dir(home).unwrap()).unwrap())
}

/// The text of a stopped `get` or `calc` that kept figures: the limit named, what was kept, and to ask the same question again.
fn names_the_limit(text: &str) {
    assert!(text.contains("E_FORMULA_BUDGET"), "names E_FORMULA_BUDGET: {text}");
    assert!(text.contains("10,000,000"), "names the limit, 10,000,000: {text}");
    assert!(text.contains("kept"), "says that what was finished is kept: {text}");
    assert!(text.to_ascii_lowercase().contains("again"), "says to ask again: {text}");
}

/// The text of a what-if (its own: nothing is kept, a part is asked): the limit named and a part asked.
fn names_the_limit_in_parts(text: &str) {
    assert!(text.contains("E_FORMULA_BUDGET"), "names E_FORMULA_BUDGET: {text}");
    assert!(text.contains("10,000,000"), "names the limit, 10,000,000: {text}");
    assert!(text.to_ascii_lowercase().contains("part"), "says to ask it in parts: {text}");
}

/// The text with NOTHING finished: it says so and asks for a part, and does not advise asking the same again.
fn nothing_finished(text: &str) {
    names_the_limit_in_parts(text);
    let lower = text.to_ascii_lowercase();
    assert!(lower.contains("no figure"), "says it had finished no figure: {text}");
    assert!(!lower.contains("ask the same question again"), "does not advise asking the same again: {text}");
}

fn no_limit(text: &str) {
    assert!(!text.contains("E_FORMULA_BUDGET"), "claims a limit it did not meet: {text}");
}

/// The envelope has the members of the spec and no others.
fn spec_form(body: &str) {
    let v = json::parse(body.trim_end().as_bytes()).unwrap_or_else(|e| panic!("not JSON: {body}: {e:?}"));
    let Value::Object(m) = &v else { panic!("{body}") };
    assert_eq!(v.get("outcome").and_then(Value::as_str), Some("error"), "{body}");
    assert_eq!(v.get("error").and_then(Value::as_str), Some("E_EVAL_UNAVAILABLE"), "{body}");
    for (k, _) in m {
        assert!(
            ["outcome", "error", "resolved", "fn_hash"].contains(&k.as_str()),
            "a member the spec does not have: {k}: {body}"
        );
    }
}

fn value_of(out: &str) -> String {
    let v = json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("not JSON: {out}: {e:?}"));
    let r = v.get("receipt").unwrap_or(&v);
    match r.get("value") {
        Some(Value::String(s)) => s.clone(),
        other => panic!("no value: {other:?} in {out}"),
    }
}

// ---- the command line ----------------------------------------------------------------------------------------------------

#[test]
fn cli_get_over_the_limit_is_an_error_envelope_and_the_reason_on_stderr() {
    let (_d, home) = home();
    let (code, out, err) = dm(&home, &["--offline", "get", WHOLE]);
    assert_ne!(code, 0, "{out}");
    spec_form(out.lines().next().unwrap_or(""));
    names_the_limit(&err);
}

/// The advice is true, in order: the whole question fails, the first half, the second half, then the same whole question
/// passes (the day sums are held by then) and gives 100.
#[test]
fn the_halves_then_the_same_whole_question_give_the_right_value() {
    let (_d, home) = home();
    let (code, out, _) = dm(&home, &["--offline", "get", WHOLE]);
    assert_ne!(code, 0, "the whole question fails first: {out}");
    for (call, what) in [(FIRST, "the first half"), (SECOND, "the second half")] {
        let (code, out, err) = dm(&home, &["--offline", "get", call]);
        assert_eq!(code, 0, "{what}: {out}\n{err}");
        assert_eq!(value_of(&out), "100", "{what}: {out}");
    }
    let (code, out, err) = dm(&home, &["--offline", "get", WHOLE]);
    assert_eq!(code, 0, "the same whole question now passes: {out}\n{err}");
    assert_eq!(value_of(&out), "100", "{out}");
}

#[test]
fn cli_other_failures_do_not_claim_a_limit() {
    let (_d, home) = home();
    for call in [NO_VALUE, DIV_ZERO] {
        let (code, out, err) = dm(&home, &["--offline", "get", call]);
        assert_ne!(code, 0, "{call}: {out}");
        no_limit(&out);
        no_limit(&err);
    }
}

// ---- the agent -------------------------------------------------------------------------------------------------------------

/// A real `E_EVAL_UNAVAILABLE` for another reason (a cycle) does not carry the limit's text, on any of the three.
#[test]
fn a_cycle_is_e_eval_unavailable_without_the_limit_text_on_every_surface() {
    let (_d, home) = home();
    let (code, out, err) = dm(&home, &["--offline", "get", CYCLE]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("E_EVAL_UNAVAILABLE"), "the envelope has that code: {out}");
    for t in [&out, &err] {
        no_limit(t);
        assert!(!t.contains("10,000,000"), "{t}");
    }
    let srv = McpServer::new(resolver(&home));
    let g = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(CYCLE)));
    assert!(is_error(&g), "{}", jcs(&g));
    let text = everything(&g);
    assert!(text.contains("E_EVAL_UNAVAILABLE"), "{text}");
    no_limit(&text);
    assert!(!text.contains("10,000,000"), "{text}");
    serving(&home, |addr| {
        let (status, head, body) = http_get(addr, &format!("/cell/{}", encode_path(CYCLE)));
        assert!(status >= 500, "{status}");
        let body = String::from_utf8_lossy(&body).into_owned();
        assert!(body.contains("E_EVAL_UNAVAILABLE"), "{body}");
        for t in [&body, &head] {
            no_limit(t);
            assert!(!t.contains("10,000,000"), "{t}");
        }
    });
}

#[test]
fn mcp_get_calc_and_whatif_over_the_limit_name_it_in_both_profiles() {
    for profile in [Profile::Full, Profile::Small] {
        // A home of its own for each tool: the same question asked again on the same home goes on, and may answer 100.
        let (_d, home) = home();
        let srv = McpServer::with_profile(resolver(&home), profile);
        let g = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(WHOLE)));
        assert!(is_error(&g), "{profile:?}: {}", jcs(&g));
        names_the_limit(&everything(&g));
        let (_d2, home2) = self::home();
        let srv = McpServer::with_profile(resolver(&home2), profile);
        let c = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, q(WHOLE)));
        assert!(is_error(&c), "{profile:?}: {}", jcs(&c));
        names_the_limit(&everything(&c));
        // the small profile has no `whatif` tool
        if profile == Profile::Full {
            let (_d3, home3) = self::home();
            let srv = McpServer::with_profile(resolver(&home3), profile);
            let cell = r#"local/row(id: "r001")"#;
            let w = tool(
                &srv,
                "whatif",
                &format!(r#"{{"request":{},"overrides":[{{"cell":{},"value":"-1"}}]}}"#, q(WHOLE), q(cell)),
            );
            assert!(is_error(&w), "{profile:?}: {}", jcs(&w));
            names_the_limit_in_parts(&everything(&w));
        }
    }
}

/// The text with nothing finished: one figure alone over the limit, on every surface; asking the same again says the same and writes nothing.
#[test]
fn a_figure_alone_over_the_limit_says_nothing_was_finished_and_asks_for_a_part() {
    let (_d, home) = home();
    let call = "local/heavy(as_at: 2026-02-01)";
    for _ in 0..2 {
        let (code, out, err) = dm(&home, &["--offline", "get", call]);
        assert_ne!(code, 0, "{out}");
        spec_form(out.lines().next().unwrap_or(""));
        nothing_finished(&err);
    }
    let srv = McpServer::new(resolver(&home));
    let g = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(call)));
    assert!(is_error(&g), "{}", jcs(&g));
    nothing_finished(&everything(&g));
}

#[test]
fn mcp_other_failures_do_not_claim_a_limit() {
    let (_d, home) = home();
    let srv = McpServer::new(resolver(&home));
    for call in [NO_VALUE, DIV_ZERO] {
        let g = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(call)));
        no_limit(&everything(&g));
    }
}

// ---- serve ---------------------------------------------------------------------------------------------------------------------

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

fn serving(home: &Path, f: impl FnOnce(std::net::SocketAddr)) {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(resolver(home), "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    f(addr);
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
}

#[test]
fn serve_over_the_limit_is_the_error_envelope_with_the_reason_in_the_detail_header() {
    let (_d, home) = home();
    serving(&home, |addr| {
        let (status, head, body) = http_get(addr, &format!("/cell/{}", encode_path(WHOLE)));
        assert!(status >= 500, "an error: {status}");
        spec_form(&String::from_utf8_lossy(&body));
        names_the_limit(&header(&head, "Datumesh-Detail"));
        for call in [NO_VALUE, DIV_ZERO] {
            let (_, head, body) = http_get(addr, &format!("/cell/{}", encode_path(call)));
            no_limit(&header(&head, "Datumesh-Detail"));
            no_limit(&String::from_utf8_lossy(&body));
        }
    });
}
