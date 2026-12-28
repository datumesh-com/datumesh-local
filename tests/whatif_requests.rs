//! datumesh-local, several what-if requests under one change (tests first; the test writer's; branch what-if-many; provisional; not
//! compiled or run when written). The MCP tool `whatif` with `request` as a list (`request` takes one call or a list; there is no member `requests`), the command line with two requests, and `serve`'s
//! `POST /whatif` with `cells`.
//!
//! * the tool: {"answers": [{request, scenario} or {request, error, detail}]} in order, a text for each (the FIRST content items);
//!   a list with `solve`, an empty list, a list holding something that is no string, a list with no overrides: refused. The same figures as one by one
//!   for local cells, a computed slice (`total` over `curve`), and a mix with one unknown name;
//! * the command line: two requests give one JSON line each with --json; exit 3 when one fails and the other is still printed; one
//!   request prints as before;
//! * `serve`'s `POST /whatif` with `cells`: an array of {envelope, request, status};
//! * a foreign input that cannot be fetched for one figure (offline): that one's error, the others answer.
//!
//! The world is `whatif_computed_071.rs`'s: `local/rate(day)` stored, `df = 1 / (1 + rate)`, `pv = 100 * df`, `curve(day) = rate(day) * 2`
//! and `total = sum(curve(day: [2026-11-01..2026-11-03]))`.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::serve::Server;
use datumesh_local::Resolver;
use files_host::dm;
use tools::{is_error, items, jcs, q, structured, tool};

const T: &str = "2026-11-15T12:00:00.000000Z";
const CELLS_TX: &str = "2026-11-15T11:00:00.000000Z";
const SIG: &str = r#"{"args": {"day": {"type": "date", "valid": true}}, "order": ["day"], "returns": {"type": "number", "unit": "1"}}"#;
const NO_ARGS_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
const LINE_SIG: &str = r#"{"args": {"line": {"type": "string", "valid": false}}, "order": ["line"], "returns": {"type": "number", "unit": "1"}}"#;
/// The same with its ids written in the definition (an `extent`), as computed_slices.rs does: an open key of a computed method.
const LINE_EXT_SIG: &str = r#"{"args": {"line": {"extent": ["a", "b", "c"], "type": "string", "valid": false}}, "order": ["line"], "returns": {"type": "number", "unit": "1"}}"#;
const FOREIGN: &str = r#"mesh-test.datumesh.com/ecb/fx_rate(base: "EUR", quote: "USD", date: 2026-10-30)"#;

const PV: &str = "local/pv(day: 2026-11-01)";
const DF: &str = "local/df(day: 2026-11-01)";
const TOTAL: &str = "local/total()";
const CURVE1: &str = "local/curve(day: 2026-11-01)";
const UNKNOWN: &str = "local/nope(day: 2026-11-01)";

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

/// A home on a manual clock with the world above; the resolver and an MCP server over it; the home's path.
fn world() -> (TempDir, Arc<Resolver>, McpServer, std::path::PathBuf) {
    let up = upstream();
    let dir = TempDir::new("whatif-requests");
    let tmp = TempDir::new("whatif-requests-tmp");
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Arc::new(resolver_at(&dir, &up, &clock));
    r.define_stored("local/rate", &sig(SIG)).unwrap();
    let lines: Vec<String> = [("2026-11-01", "0.25"), ("2026-11-02", "0.5"), ("2026-11-03", "1")]
        .iter()
        .map(|(day, v)| {
            format!(
                r#"{{"cell": {{"fn": "local/rate", "args": {{"day": {{"type": "date", "value": "{day}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{CELLS_TX}", "asof": "{CELLS_TX}", "licence": "CC0-1.0", "summary": "A test cell."}}"#
            )
        })
        .collect();
    let refs: Vec<&str> = lines.iter().map(|l| l.as_str()).collect();
    r.publish(&jsonl(&tmp, "rate.jsonl", &refs)).unwrap();
    r.define_stored("local/rate2", &sig(LINE_SIG)).unwrap();
    let lines2: Vec<String> = [("a", "0.25"), ("b", "0"), ("c", "0.5")]
        .iter()
        .map(|(line, v)| {
            format!(
                r#"{{"cell": {{"fn": "local/rate2", "args": {{"line": {{"type": "string", "value": "{line}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{CELLS_TX}", "asof": "{CELLS_TX}", "licence": "CC0-1.0", "summary": "A test cell."}}"#
            )
        })
        .collect();
    let refs2: Vec<&str> = lines2.iter().map(|l| l.as_str()).collect();
    r.publish(&jsonl(&tmp, "rate2.jsonl", &refs2)).unwrap();
    r.define_formula("local/inv_e", "1 / local.invalid/rate2(line: line)", &sig(LINE_EXT_SIG)).unwrap();
    r.define_formula("local/df", "1 / (1 + local.invalid/rate(day: day))", &sig(SIG)).unwrap();
    r.define_formula("local/pv", "100 * local.invalid/df(day: day)", &sig(SIG)).unwrap();
    r.define_formula("local/curve", "local.invalid/rate(day: day) * 2", &sig(SIG)).unwrap();
    r.define_formula("local/total", "sum(local.invalid/curve(day: [2026-11-01..2026-11-03]))", &sig(NO_ARGS_SIG))
        .unwrap();
    clock.set(T);
    let srv = McpServer::new(r.clone());
    let home = dir.path().to_path_buf();
    (dir, r, srv, home)
}

fn args(requests: &[&str], extra: &str) -> String {
    let rs: Vec<String> = requests.iter().map(|r| q(r)).collect();
    format!(r#"{{"request":[{}],{extra}}}"#, rs.join(","))
}

/// The change: the computed middle point df answers 0.5.
const CHANGE: &str = r#""overrides":[{"cell":"local/df(day: 2026-11-01)","value":"0.5"}]"#;

/// An item of several is the same what-if alone: its `scenario` is what the tool gives alone without the member `checks`, which stands
/// beside the scenario, as the same member.
fn is_as_alone(item: &Value, alone: &Value, what: &str) {
    let Value::Object(members) = alone else { panic!("{what}: an object: {}", jcs(alone)) };
    let scenario = Value::Object(members.iter().filter(|(k, _)| k != "checks").cloned().collect());
    assert_eq!(item.get("scenario"), Some(&scenario), "{what}: the same scenario as alone");
    assert_eq!(item.get("checks"), alone.get("checks"), "{what}: the same checks as alone");
}

fn one_by_one(srv: &McpServer, request: &str) -> Value {
    let v = tool(srv, "whatif", &format!(r#"{{"request":{},{CHANGE}}}"#, q(request)));
    structured(&v).clone()
}

/// The tool with `requests`: an answer for each, in order, the same figure as one by one; a text for each; a mix with an unknown name.
#[test]
fn the_tool_answers_each_request_in_order_as_one_by_one_does() {
    let (_d, _r, srv, _h) = world();
    let requests = [PV, DF, TOTAL, UNKNOWN, CURVE1];
    let v = tool(&srv, "whatif", &args(&requests, CHANGE));
    assert!(!is_error(&v), "{}", jcs(&v));
    let answers = match structured(&v).get("answers") {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("answers: {other:?}"),
    };
    assert_eq!(answers.len(), requests.len());
    assert_eq!(items(&v).len(), requests.len(), "a text for each: {:?}", items(&v));
    for (i, request) in requests.iter().enumerate() {
        assert_eq!(answers[i].get("request").and_then(Value::as_str), Some(*request), "in order, item {i}");
        let single = tool(&srv, "whatif", &format!(r#"{{"request":{},{CHANGE}}}"#, q(request)));
        if is_error(&single) {
            assert!(
                answers[i].get("error").is_some() && answers[i].get("detail").is_some(),
                "item {i}: {}",
                jcs(&answers[i])
            );
            assert!(answers[i].get("scenario").is_none());
        } else {
            let want = one_by_one(&srv, request);
            is_as_alone(&answers[i], &want, &format!("item {i}"));
        }
    }
    // The figures themselves: pv = 100 * 0.5 = 50 with df set to 0.5; df answers its own override.
    assert_eq!(answers[0].get("scenario").map(|s| s.get("value").and_then(Value::as_str)), Some(Some("50")));
    assert_eq!(answers[1].get("scenario").map(|s| s.get("value").and_then(Value::as_str)), Some(Some("0.5")));
    assert!(answers[3].get("error").is_some(), "the unknown name has its own error");
}

/// Refused: a list with `solve`; an empty list; a list holding something that is no string; a list with no overrides. (A member
/// `requests` is an unknown one now: what happens to it is not pinned.)
#[test]
fn the_tool_refuses_the_bad_forms() {
    let (_d, _r, srv, _h) = world();
    let bad = [
        (
            "a list with solve",
            format!(
                r#"{{"request":[{}],"solve":{{"vary":{},"target":{},"equals":"50","lo":"0","hi":"1"}}}}"#,
                q(PV),
                q(DF),
                q(PV)
            ),
        ),
        ("an empty list", format!(r#"{{"request":[],{CHANGE}}}"#)),
        ("a list holding no string", format!(r#"{{"request":[{},5],{CHANGE}}}"#, q(PV))),
        ("a list with no overrides", format!(r#"{{"request":[{}]}}"#, q(PV))),
    ];
    for (what, a) in bad {
        let v = tool(&srv, "whatif", &a);
        assert!(is_error(&v), "{what}: {}", jcs(&v));
    }
}

/// The command line takes several requests before or after the options (usage: `whatif <request> --set ... [<request> ...]`).
#[test]
fn the_command_line_takes_the_requests_before_or_after_the_options() {
    let (_d, r, _s, home) = world();
    drop(r);
    let set = "local/df(day: 2026-11-01)=0.5";
    let orders: [Vec<&str>; 3] = [
        vec!["whatif", PV, DF, "--set", set, "--json"],
        vec!["whatif", "--set", set, "--json", PV, DF],
        vec!["whatif", PV, "--set", set, "--json", DF],
    ];
    for argv in orders {
        let (code, out, err) = dm(&home, &argv);
        assert_eq!(code, 0, "{argv:?}: {out} {err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{argv:?}: one JSON line each: {out}");
        let asked: Vec<String> = lines
            .iter()
            .map(|l| json::parse(l.as_bytes()).unwrap().get("request").and_then(Value::as_str).unwrap().to_string())
            .collect();
        assert_eq!(asked, [PV, DF], "{argv:?}: in the order given");
    }
}

/// The command line with two requests: one JSON line each with --json; exit 3 when one fails and the other is still printed; one
/// request prints as before.
#[test]
fn the_command_line_prints_each_request_and_exits_3_when_one_fails() {
    let (_d, r, _s, home) = world();
    drop(r);
    let set = "local/df(day: 2026-11-01)=0.5";
    let (code, out, err) = dm(&home, &["whatif", PV, DF, "--set", set, "--json"]);
    assert_eq!(code, 0, "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "one JSON line each: {out}");
    let first = json::parse(lines[0].as_bytes()).unwrap();
    assert_eq!(first.get("request").and_then(Value::as_str), Some(PV));
    assert_eq!(first.get("scenario").and_then(|s| s.get("value")).and_then(Value::as_str), Some("50"));
    let second = json::parse(lines[1].as_bytes()).unwrap();
    assert_eq!(second.get("request").and_then(Value::as_str), Some(DF));
    // One fails, the other is still printed: exit 3.
    let (code, out, err) = dm(&home, &["whatif", PV, UNKNOWN, "--set", set, "--json"]);
    assert_eq!(code, 3, "{out} {err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "both are printed: {out}");
    assert!(json::parse(lines[0].as_bytes()).unwrap().get("scenario").is_some());
    assert!(json::parse(lines[1].as_bytes()).unwrap().get("error").is_some(), "{}", lines[1]);
    // Without --json the text of each.
    let (code, out, _) = dm(&home, &["whatif", PV, DF, "--set", set]);
    assert_eq!(code, 0);
    assert_eq!(out.lines().filter(|l| l.starts_with("Scenario (not a fact):")).count(), 2, "{out}");
    // One request prints as before.
    let (code, out, _) = dm(&home, &["whatif", PV, "--set", set]);
    assert_eq!(code, 0);
    assert!(out.starts_with("Scenario (not a fact):"), "{out}");
}

/// POST over HTTP/1.0 to `serve`: status and body.
fn post(addr: SocketAddr, path: &str, body: &str) -> (u16, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "POST {path} HTTP/1.0\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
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

/// `serve`'s `POST /whatif` with `cells`: an array of {envelope, request, status}, each as the body with `cell` answers it.
#[test]
fn serve_answers_cells_as_an_array_of_envelopes() {
    let (_d, r, _s, _h) = world();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(r.clone(), "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    let ov = r#""overrides":[{"cell":"local/df(day: 2026-11-01)","value":{"type":"number","value":"0.5"}}]"#;
    let cells = [PV, DF, UNKNOWN];
    let (status, body) = post(
        addr,
        "/whatif",
        &format!(r#"{{"cells":[{}],{ov}}}"#, cells.iter().map(|c| q(c)).collect::<Vec<_>>().join(",")),
    );
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let all = json::parse(&body).unwrap();
    let Value::Array(got) = &all else { panic!("an array: {}", String::from_utf8_lossy(&body)) };
    assert_eq!(got.len(), cells.len());
    for (i, cell) in cells.iter().enumerate() {
        assert_eq!(got[i].get("request").and_then(Value::as_str), Some(*cell));
        let (s1, b1) = post(addr, "/whatif", &format!(r#"{{"cell":{},{ov}}}"#, q(cell)));
        assert_eq!(got[i].get("status").map(|v| v.to_jcs()), Some(s1.to_string().into_bytes()), "item {i}");
        assert_eq!(
            got[i].get("envelope"),
            Some(&json::parse(&b1).unwrap()),
            "item {i}: the envelope as the body with cell gives it"
        );
    }
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
}

/// A foreign input that cannot be fetched (offline) for one figure: that one's error, the others answer.
#[test]
fn a_foreign_input_that_cannot_be_fetched_is_that_ones_error_only() {
    let (_d, r, srv, _h) = world();
    r.set_offline(true);
    let v = tool(&srv, "whatif", &args(&[PV, FOREIGN, DF], CHANGE));
    assert!(!is_error(&v), "the call as a whole answers: {}", jcs(&v));
    let answers = match structured(&v).get("answers") {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(answers.len(), 3);
    assert!(
        answers[0].get("scenario").is_some() && answers[2].get("scenario").is_some(),
        "the others answer: {}",
        jcs(&v)
    );
    assert!(answers[1].get("error").is_some(), "the foreign one has its own error: {}", jcs(&answers[1]));
}

/// A request that is a call with an open key of a computed method with an extent (`inv_e(line: *)` over the ids a, b, c, = 1 / rate2): in
/// the list its item's `scenario` equals what `whatif` gives for that request alone at the same asof, beside a plain cell that is also
/// right; the members' values are those of a `whatif` of each member's cell, and the member that faults (rate2 of `b` is 0) is counted in
/// `left_out`.
#[test]
fn a_computed_slice_in_the_list_is_what_whatif_gives_it_alone_and_its_members_are_each_right() {
    let (_d, _r, srv, _h) = world();
    const SLICE: &str = "local/inv_e(line: *)";
    let change =
        r#""overrides":[{"cell":"local/rate2(line: \"c\")","value":"1"}],"asof":"2026-11-15T12:00:00.000000Z""#;
    let v = tool(&srv, "whatif", &args(&[PV, SLICE], change));
    assert!(!is_error(&v), "{}", jcs(&v));
    let answers = match structured(&v).get("answers") {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("answers: {other:?}"),
    };
    assert_eq!(answers.len(), 2);
    let plain = tool(&srv, "whatif", &format!(r#"{{"request":{},{change}}}"#, q(PV)));
    is_as_alone(&answers[0], structured(&plain), "the plain cell");
    assert_eq!(answers[0].get("scenario").and_then(|s| s.get("value")).and_then(Value::as_str), Some("80"));
    let alone = tool(&srv, "whatif", &format!(r#"{{"request":{},{change}}}"#, q(SLICE)));
    assert!(!is_error(&alone), "{}", jcs(&alone));
    is_as_alone(&answers[1], structured(&alone), "the slice");
    let got = answers[1].get("scenario").expect("a scenario for the slice").clone();
    let members = match got.get("members") {
        Some(Value::Array(m)) => m.clone(),
        _ => panic!("members: {}", jcs(&got)),
    };
    assert_eq!(members.len(), 2, "b faults and is left out: {}", jcs(&got));
    for m in &members {
        let call = m.get("call").and_then(Value::as_str).expect("a call");
        let single = tool(&srv, "whatif", &format!(r#"{{"request":{},{change}}}"#, q(call)));
        assert!(!is_error(&single), "{call}: {}", jcs(&single));
        assert_eq!(
            m.get("value").and_then(Value::as_str),
            structured(&single).get("value").and_then(Value::as_str),
            "{call}: the member's value is that of a whatif of its cell"
        );
    }
    let count = got.get("left_out").and_then(|o| o.get("count")).and_then(Value::as_number_text).map(str::to_string);
    assert_eq!(count.as_deref(), Some("1"), "the member that faults is counted in left_out: {}", jcs(&got));
}
