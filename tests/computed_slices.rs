//! 25 Dec 2026, track 7: `get` of a slice of a WORKED-OUT method whose open argument has its ids listed in the
//! definition (`extent`, SPEC 15.13 "Extents", 16.8), in the command line, the MCP tool and `serve`. Written from the
//! text of DESIGN-object-lists-and-slices.md 4.5 and QUESTION-for-build-7.md, before the source: today `calc.rs:645`
//! (`slice_answer`) gives up on a method that is not stored, and `get` falls through to the mesh's own refusal.
//!
//! The world is the question's: `local/ledger(line, as_at)` recorded, `local/bs(line, as_at)` worked out
//! (`ledger / div`, `div` recorded as 2 for every line, so a balance is half the ledger figure), its line names and its
//! two dates written in the definition. It has `n` lines, one (`LFAULT`) whose divisor is 0 and one (`LNONE`) with no
//! ledger figure, so two ids give no value. At 2025-06-30 line `i` has `i`, and line 3 was corrected from 3 to 300 on
//! 10 Dec; at 2025-06-29 only the even lines have `10 i`.
//!
//! What the tests fix, as local's own answer of a stored slice has it (`calc.rs:630-745`): `{"outcome": "slice",
//! "slice", "asof", "members": [{"call", "value", "receipt_hash", "trust"}], ...}`, with `?page=<n>`, a `summary` over a
//! page's size (100 in the full profile, 15 in the small), the `calc` call and `next`. A member is what its own cell read
//! answers. Each member is evaluated as its own question.
//!
//! Provisional names and choices (the test writer's, from design 4.5):
//! * `left_out` = `{"count": <n>, "reasons": {"<code>": <n>}}`: the ids with no value, and why, since a silent gap in a
//!   balance sheet is dangerous. Absent when none. Here it counts the whole slice on every page (as `summary.count` does;
//!   local evaluates the whole slice before it cuts the page). The MCP text says "left out" and the number.
//! * an open argument with no ids: refused with `E_FORMULA_UNBOUNDED` and a message that names `extent`.
//! * a computed slice under `whatif`: `{"outcome": "scenario", "scenario": {...}}` whose members have no receipt (a
//!   scenario is never signed); the shape of its members is not fixed here beyond their call and value.
//!
//! Not run today. Not tested: foreign hosts' computed slices (local fetches the members one by one, design 4.7), a limit
//! on the size of a computed slice (there is none to name in local), and Python methods.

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
use tools::{arr, everything, is_error, items, jcs, q, structured, tool};

const D30: &str = "2025-06-30";
const D29: &str = "2025-06-29";
const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const BETWEEN: &str = "2026-12-05T10:00:00.000000Z";
const T_FIX: &str = "2026-12-10T10:00:00.000000Z";
const BEFORE_DATA: &str = "2026-11-20T10:00:00.000000Z";

const STR: &str = r#"{"type": "string", "valid": false}"#;
const GBP: &str = r#"{"type": "number", "unit": "GBP"}"#;
const SRC: &str = "local/ledger(line: line, as_at: as_at) / local/div(line: line)";

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

fn id(i: usize) -> String {
    format!("L{i:04}")
}

fn half(i: usize) -> String {
    if i.is_multiple_of(2) {
        (i / 2).to_string()
    } else {
        format!("{}.5", i / 2)
    }
}

fn ledger_sig() -> String {
    format!(
        r#"{{"args": {{"as_at": {{"type": "date", "valid": true}}, "line": {STR}}}, "order": ["line", "as_at"], "returns": {GBP}}}"#
    )
}

fn div_sig() -> String {
    format!(r#"{{"args": {{"line": {STR}}}, "order": ["line"], "returns": {{"type": "number", "unit": "1"}}}}"#)
}

fn bs_sig(ids: &[String]) -> String {
    let list: Vec<String> = ids.iter().map(|i| format!("\"{i}\"")).collect();
    format!(
        r#"{{"args": {{"as_at": {{"extent": {{"hi": "{D30}", "lo": "{D29}"}}, "type": "date", "valid": true}}, "line": {{"extent": [{}], "type": "string", "valid": false}}}}, "order": ["line", "as_at"], "returns": {GBP}}}"#,
        list.join(", ")
    )
}

/// The same formula, no ids listed.
fn bsx_sig() -> String {
    format!(
        r#"{{"args": {{"as_at": {{"type": "date", "valid": true}}, "line": {STR}}}, "order": ["line", "as_at"], "returns": {GBP}}}"#
    )
}

fn row(f: &str, args: &str, value: &str, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "{f}", "args": {args}}}, "value": {{"type": "number", "value": "{value}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A ledger line."}}"#
    )
}

fn ledger_row(line: &str, d: &str, value: &str, tx: &str) -> String {
    row(
        "local/ledger",
        &format!(r#"{{"line": {{"type": "string", "value": "{line}"}}, "as_at": {{"type": "date", "value": "{d}"}}}}"#),
        value,
        tx,
    )
}

fn div_row(line: &str, value: &str) -> String {
    row("local/div", &format!(r#"{{"line": {{"type": "string", "value": "{line}"}}}}"#), value, T_PUB)
}

struct Spec {
    n: usize,
}

const FAULT: &str = "LFAULT";
const NONE: &str = "LNONE";

fn ids(n: usize) -> Vec<String> {
    let mut v: Vec<String> = (1..=n).map(id).collect();
    v.push(FAULT.into());
    v.push(NONE.into());
    v.sort();
    v
}

/// A home with the world; rows at `T_PUB`, line 3 corrected at `T_FIX`.
fn home(label: &str, spec: &Spec) -> (TempDir, PathBuf) {
    let dir = TempDir::new(label);
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_stored("local/ledger", &sig(&ledger_sig())).unwrap();
    r.define_stored("local/div", &sig(&div_sig())).unwrap();
    r.define_formula("local/bs", SRC, &sig(&bs_sig(&ids(spec.n)))).unwrap();
    r.define_formula("local/bsx", SRC, &sig(&bsx_sig())).unwrap();
    clock.set(T_PUB);
    let mut lines = Vec::new();
    for i in 1..=spec.n {
        lines.push(ledger_row(&id(i), D30, &i.to_string(), T_PUB));
        lines.push(div_row(&id(i), "2"));
        if i.is_multiple_of(2) {
            lines.push(ledger_row(&id(i), D29, &(10 * i).to_string(), T_PUB));
        }
    }
    lines.push(ledger_row(FAULT, D30, "7", T_PUB));
    lines.push(div_row(FAULT, "0"));
    lines.push(div_row(NONE, "2"));
    let tmp = TempDir::new(&format!("{label}-rows"));
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    clock.set(T_FIX);
    let fix = [ledger_row(&id(3), D30, "300", T_FIX)];
    let refs: Vec<&str> = fix.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "fix.jsonl", &refs)).unwrap();
    drop(r);
    (dir, home)
}

fn resolver(home: &Path) -> Arc<Resolver> {
    Arc::new(Resolver::open(Config::in_dir(home).unwrap()).unwrap())
}

fn slice_call(f: &str, rest: &str) -> String {
    format!("local/{f}({rest})")
}

fn bs30() -> String {
    slice_call("bs", &format!("line: *, as_at: {D30}"))
}

/// `dm get` of a slice: the JSON answer (stdout), exit 0.
fn cli_slice(home: &Path, request: &str) -> Value {
    let (code, out, err) = dm(home, &["get", request]);
    assert_eq!(code, 0, "get {request}\nstdout: {out}\nstderr: {err}");
    json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("not JSON: {out}: {e:?}"))
}

fn members(v: &Value) -> Vec<Value> {
    match v.get("members") {
        Some(Value::Array(a)) => a.clone(),
        _ => panic!("no members: {}", jcs(v)),
    }
}

/// The text of a typed scalar `{"type", "value"}`, or of a plain string or number.
fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Object(_)) => text_of(v.and_then(|x| x.get("value"))),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.as_number_text().map(str::to_string).unwrap_or_else(|| jcs(other)),
        None => String::new(),
    }
}

/// The line of a member's call: `...(as_at: 2025-06-30, line: "L0001")`.
fn line_of(m: &Value) -> String {
    let call = text_of(m.get("call"));
    let after = call.split("line: \"").nth(1).unwrap_or_else(|| panic!("a line in {call}"));
    after.split('"').next().unwrap().to_string()
}

fn lines(v: &Value) -> Vec<String> {
    members(v).iter().map(line_of).collect()
}

fn left_out(v: &Value) -> (u64, Value) {
    let o = v.get("left_out");
    let count = o.and_then(|o| o.get("count")).and_then(Value::as_number_text).and_then(|t| t.parse().ok());
    (count.unwrap_or(0), o.and_then(|o| o.get("reasons")).cloned().unwrap_or(Value::Null))
}

fn reason(v: &Value, code: &str) -> u64 {
    left_out(v).1.get(code).and_then(Value::as_number_text).and_then(|t| t.parse().ok()).unwrap_or(0)
}

fn mcp_get(srv: &McpServer, request: &str) -> Value {
    tool(srv, "get", &format!(r#"{{"request":{}}}"#, q(request)))
}

// ---- the command line ------------------------------------------------------------------------------------------------

/// Every member with its call, value and receipt, in key order, and each is its own cell's answer.
#[test]
fn cli_get_lists_every_member_with_value_and_receipt_in_key_order() {
    let (_dir, home) = home("cs-cli", &Spec { n: 10 });
    let v = cli_slice(&home, &bs30());
    assert_eq!(text_of(v.get("outcome")), "slice", "{}", jcs(&v));
    assert!(text_of(v.get("slice")).contains("bs"), "{}", jcs(&v));
    let want: Vec<String> = (1..=10).map(id).collect();
    assert_eq!(lines(&v), want, "ascending, the two ids with no value left out");
    for (k, m) in members(&v).iter().enumerate() {
        let i = k + 1;
        let figure = if i == 3 { "150".to_string() } else { half(i) };
        assert_eq!(text_of(m.get("value")), figure, "{}", jcs(m));
        let hash = text_of(m.get("receipt_hash"));
        assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()), "a receipt hash: {}", jcs(m));
        assert!(!text_of(m.get("trust")).is_empty(), "{}", jcs(m));
        // its own cell's answer
        let (code, out, err) = dm(&home, &["get", &slice_call("bs", &format!("line: \"{}\", as_at: {D30}", id(i)))]);
        assert_eq!(code, 0, "{err}");
        let cell = json::parse(out.trim_end().as_bytes()).unwrap();
        let receipt = cell.get("receipt").unwrap_or(&cell);
        assert_eq!(text_of(receipt.get("value")), figure, "{out}");
    }
}

/// `LFAULT` divides by 0 and `LNONE` has no ledger figure: neither appears, and the answer says two were left out and why.
#[test]
fn cli_get_says_how_many_members_were_left_out_and_why() {
    let (_dir, home) = home("cs-left-out", &Spec { n: 10 });
    let v = cli_slice(&home, &bs30());
    assert_eq!(members(&v).len(), 10);
    assert_eq!(left_out(&v).0, 2, "{}", jcs(&v));
    assert_eq!(reason(&v, "E_FORMULA_DIV_ZERO"), 1, "{}", jcs(&v));
    assert_eq!(reason(&v, "not_covered"), 1, "{}", jcs(&v));
    for line in [FAULT, NONE] {
        let (code, out, _) = dm(&home, &["get", &slice_call("bs", &format!("line: \"{line}\", as_at: {D30}"))]);
        assert_ne!(code, 0, "{line} has no value alone either: {out}");
    }
    // nothing left out, nothing said
    let rec = cli_slice(&home, &slice_call("ledger", &format!("line: *, as_at: {D30}")));
    assert!(rec.get("left_out").is_none(), "{}", jcs(&rec));
}

/// Every id had no value as of a time before the rows: an empty answer that still says how many.
#[test]
fn an_empty_answer_says_how_many_were_left_out() {
    let (_dir, home) = home("cs-empty", &Spec { n: 10 });
    let v = cli_slice(&home, &format!("{}?asof={BEFORE_DATA}", bs30()));
    assert!(members(&v).is_empty(), "{}", jcs(&v));
    assert_eq!(left_out(&v).0, 12, "{}", jcs(&v));
}

/// As of a time between the rows and the correction, line 3 was 3 (so its balance 1.5).
#[test]
fn an_earlier_asof_gives_the_members_as_they_were() {
    let (_dir, home) = home("cs-asof", &Spec { n: 10 });
    let then = cli_slice(&home, &format!("{}?asof={BETWEEN}", bs30()));
    let now = cli_slice(&home, &bs30());
    assert_eq!(lines(&then), lines(&now));
    assert_eq!(text_of(members(&then)[2].get("value")), "1.5", "{}", jcs(&then));
    assert_eq!(text_of(members(&now)[2].get("value")), "150", "{}", jcs(&now));
    assert_eq!(text_of(then.get("asof")), BETWEEN);
    assert_eq!(left_out(&then).0, 2);
}

/// A further bound argument gives its own members (the even lines at the 29th), and two open arguments are listed in the
/// order of 5.6: `as_at` before `line`.
#[test]
fn a_bound_argument_and_two_open_arguments() {
    let (_dir, home) = home("cs-two", &Spec { n: 10 });
    let v = cli_slice(&home, &slice_call("bs", &format!("line: *, as_at: {D29}")));
    let want: Vec<String> = [2, 4, 6, 8, 10].iter().map(|i| id(*i)).collect();
    assert_eq!(lines(&v), want, "{}", jcs(&v));
    assert_eq!(text_of(members(&v)[0].get("value")), "10");
    assert_eq!(left_out(&v).0, 7, "{}", jcs(&v));
    let two = cli_slice(&home, &slice_call("bs", "line: *, as_at: *"));
    let keys: Vec<(String, String)> = members(&two)
        .iter()
        .map(|m| {
            let call = text_of(m.get("call"));
            let d = call.split("as_at: ").nth(1).unwrap().split([',', ')']).next().unwrap().to_string();
            (d, line_of(m))
        })
        .collect();
    let mut want: Vec<(String, String)> = (2..=10).step_by(2).map(|i| (D29.to_string(), id(i))).collect();
    want.extend((1..=10).map(|i| (D30.to_string(), id(i))));
    assert_eq!(keys, want, "{}", jcs(&two));
    assert_eq!(left_out(&two).0, 24 - 15);
}

/// An open argument with no ids: refused, with what to do (the definition's `extent`), as an error, not an empty answer.
#[test]
fn an_argument_without_ids_is_refused_and_says_what_to_do() {
    let (_dir, home) = home("cs-noids", &Spec { n: 10 });
    let (code, out, err) = dm(&home, &["get", &slice_call("bsx", &format!("line: *, as_at: {D30}"))]);
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("E_FORMULA_UNBOUNDED"), "{err}");
    assert!(err.contains("extent"), "the message names `extent`: {err}");
    assert!(!out.contains("\"members\""), "{out}");
}

/// A range has no slice form: refused as today (the MCP tool says `E_PARSE_URI`, `bad_request`), and a calc reads the range:
/// L0002 is 20 / 2 at the 29th and 2 / 2 at the 30th, 11.
#[test]
fn a_range_over_a_date_is_refused_as_before_and_calc_reads_it() {
    let (_dir, home) = home("cs-range", &Spec { n: 10 });
    let srv = McpServer::new(resolver(&home));
    let v = mcp_get(&srv, &slice_call("bs", &format!("line: \"L0002\", as_at: [{D29}..{D30}]")));
    assert!(is_error(&v), "{}", jcs(&v));
    assert!(jcs(&v).contains("E_PARSE_URI"), "a range has no slice form, as before: {}", jcs(&v));
    let (code, out, err) = dm(&home, &["calc", &format!("sum(local/bs(line: \"L0002\", as_at: [{D29}..{D30}]))")]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(text_of(json::parse(out.trim_end().as_bytes()).unwrap().get("value")), "11", "{out}");
}

// ---- the agent --------------------------------------------------------------------------------------------------------

/// The tool answers as the command does, and its text says how many ids were left out.
#[test]
fn mcp_get_answers_the_members_and_its_text_says_what_was_left_out() {
    let (_dir, home) = home("cs-mcp", &Spec { n: 10 });
    let srv = McpServer::new(resolver(&home));
    let v = mcp_get(&srv, &bs30());
    assert!(!is_error(&v), "{}", everything(&v));
    let s = structured(&v);
    assert_eq!(arr(s, "members").len(), 10, "{}", jcs(&v));
    assert_eq!(left_out(s).0, 2, "{}", jcs(&v));
    let text = items(&v).join("\n");
    assert!(text.contains("left out") && text.contains('2'), "the text says it: {text}");
    // an agent reads it the same in the small profile
    let small = McpServer::with_profile(resolver(&home), Profile::Small);
    let t = mcp_get(&small, &bs30());
    assert_eq!(left_out(structured(&t)).0, 2, "{}", jcs(&t));
}

/// 1,100 members: the full profile gives a summary (count, first, last, min, max, mean) with the first 100 and a `next`,
/// and following `?page=` reaches every member once, in order, all 11 pages; the small profile pages by 15. Each member is
/// evaluated as its own question, so the size of the slice does not make it fail. The count left out is the slice's.
#[test]
fn over_a_thousand_members_the_summary_and_the_pages_in_both_profiles() {
    let n = 1100;
    let (_dir, home) = home("cs-big", &Spec { n });
    let r = resolver(&home);
    let want: Vec<String> = (1..=n).map(id).collect();
    for (profile, per_page) in [(Profile::Full, 100usize), (Profile::Small, 15)] {
        let srv = McpServer::with_profile(r.clone(), profile);
        let v = mcp_get(&srv, &bs30());
        assert!(!is_error(&v), "{profile:?}: {}", everything(&v));
        let s = structured(&v);
        let summary = s.get("summary").unwrap_or_else(|| panic!("{profile:?} summary: {}", jcs(&v)));
        assert_eq!(text_of(summary.get("count")), n.to_string(), "{profile:?}");
        assert_eq!(text_of(summary.get("min")), "0.5", "{profile:?}");
        assert!(summary.get("max").is_some() && summary.get("mean").is_some() && summary.get("first").is_some());
        assert_eq!(arr(s, "members").len(), per_page, "{profile:?}");
        assert_eq!(left_out(s).0, 2, "{profile:?}: {}", jcs(&v));
        let text = items(&v).join("\n");
        assert!(text.contains(&n.to_string()) && text.contains("left out"), "{profile:?}: {text}");
    }
    // follow `next` page by page in the full profile (the command line's own form: the call with ?page=)
    let srv = McpServer::with_profile(r.clone(), Profile::Full);
    let mut request = bs30();
    let (mut got, mut pages) = (Vec::new(), 0);
    loop {
        let v = mcp_get(&srv, &request);
        assert!(!is_error(&v), "{}", everything(&v));
        let s = structured(&v);
        got.extend(arr(s, "members").iter().map(line_of));
        pages += 1;
        match s.get("next") {
            Some(next) => request = text_of(next.get("request")),
            None => break,
        }
        assert!(pages <= 11, "no more pages than 1,100 / 100");
    }
    assert_eq!((pages, got), (11, want), "every member once, in order");
}

// ---- what-if ---------------------------------------------------------------------------------------------------------

/// A computed slice under what-if: with the ledger figure of L0003 at 40 the balance of L0003 is 20, every other member
/// is what it was, and the answer is a scenario (labelled, no receipt anywhere in it). Nothing it did is kept: the real
/// slice still says 150.
#[test]
fn a_computed_slice_under_whatif_is_a_scenario_and_changes_nothing() {
    let (_dir, home) = home("cs-whatif", &Spec { n: 10 });
    let srv = McpServer::new(resolver(&home));
    let cell = format!(r#"local/ledger(line: "L0003", as_at: {D30})"#);
    let v = tool(
        &srv,
        "whatif",
        &format!(r#"{{"request":{},"overrides":[{{"cell":{},"value":"40"}}]}}"#, q(&bs30()), q(&cell)),
    );
    assert!(!is_error(&v), "{}", everything(&v));
    let s = structured(&v);
    assert_eq!(text_of(s.get("outcome")), "scenario", "{}", jcs(s));
    let body = jcs(s);
    assert!(!body.contains("\"receipt\""), "a scenario is never signed: {body}");
    let sc = s.get("scenario").unwrap_or(s);
    let ms = match sc.get("members") {
        Some(Value::Array(a)) => a.clone(),
        _ => panic!("the scenario lists the members: {body}"),
    };
    assert_eq!(ms.len(), 10, "{body}");
    for m in &ms {
        let want = match line_of(m).as_str() {
            "L0003" => "20".to_string(),
            l => half(l[1..].parse().unwrap()),
        };
        assert_eq!(text_of(m.get("value")), want, "{}", jcs(m));
    }
    let real = mcp_get(&srv, &bs30());
    assert_eq!(text_of(arr(structured(&real), "members")[2].get("value")), "150", "{}", jcs(&real));
}

// ---- serve, CSV and Arrow ----------------------------------------------------------------------------------------------

fn http_get(addr: std::net::SocketAddr, path: &str) -> (u16, String, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "GET {path} HTTP/1.0\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&buf[..split]).into_owned();
    (head.lines().next().unwrap().split(' ').nth(1).unwrap().parse().unwrap(), head, buf[split + 4..].to_vec())
}

fn serving(home: &Path, f: impl FnOnce(std::net::SocketAddr)) {
    let r = resolver(home);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(r, "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    f(addr);
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
}

/// `serve`: `GET /slice/...` of the computed method is the mesh's page (5.6) with the same members as the command line,
/// the left-out count included; its CSV has the columns of a recorded slice's (`line,value,tx`) and Arrow its schema, each
/// with the count (`x-datumesh-left-out`, the schema metadata `left_out`).
#[test]
fn serve_answers_the_computed_slice_as_json_csv_and_arrow() {
    let (_dir, home) = home("cs-serve", &Spec { n: 10 });
    let cli = cli_slice(&home, &bs30());
    serving(&home, |addr| {
        let path = format!("/slice/{}", encode_path(&format!("local.invalid/bs(line: *, as_at: {D30})")));
        let (status, _, body) = http_get(addr, &path);
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let page = json::parse(&body).unwrap();
        assert_eq!(text_of(page.get("outcome")), "ok", "{}", String::from_utf8_lossy(&body));
        let ms = members(&page);
        assert_eq!(ms.len(), 10);
        for (m, c) in ms.iter().zip(members(&cli)) {
            let receipt = m.get("receipt").unwrap();
            assert_eq!(text_of(receipt.get("value")), text_of(c.get("value")), "{}", jcs(m));
        }
        assert_eq!(left_out(&page).0, 2, "{}", String::from_utf8_lossy(&body));
        let (status, head, body) = http_get(addr, &format!("{path}?format=csv"));
        assert_eq!(status, 200);
        assert!(head.to_ascii_lowercase().contains("x-datumesh-left-out: 2"), "{head}");
        let text = String::from_utf8(body).unwrap();
        let rows: Vec<&str> = text.split("\r\n").filter(|l| !l.is_empty()).collect();
        assert_eq!(rows[0], "line,value,tx", "{text}");
        assert_eq!(rows.len(), 11, "{text}");
        let (status, _, body) = http_get(addr, &format!("{path}?format=arrow"));
        assert_eq!(status, 200);
        // No Arrow reader among this crate's dependencies: the stream is read as bytes. Its schema names the columns in
        // order, carries the count in its metadata, and holds every member's line.
        let has = |needle: &str| body.windows(needle.len()).any(|w| w == needle.as_bytes());
        let at = |needle: &str| body.windows(needle.len()).position(|w| w == needle.as_bytes());
        // (a flatbuffer schema is written from the back: byte positions do not give the column order; http's test reads it)
        for c in ["line", "value", "type", "receipt", "tx", "asof"] {
            assert!(at(c).is_some(), "column {c}");
        }
        assert!(has("left_out"), "the schema metadata says what was left out");
        for l in lines(&cli) {
            assert!(has(&l), "{l} is a row");
        }
    });
}

// ---- recorded slices unchanged -------------------------------------------------------------------------------------------

/// The recorded slice of the same home answers as it did: the command line's answer has exactly `outcome`, `slice`,
/// `asof` and `members`, each member exactly `call`, `value`, `receipt_hash` and `trust`, in key order (11 lines: ten and
/// `LFAULT`), and no `left_out`; the MCP tool and `serve` give the same members; the CSV is byte for byte `line,value,tx`
/// and one row each. Passes today and must keep passing.
#[test]
fn recorded_slices_are_unchanged() {
    let (_dir, home) = home("cs-recorded", &Spec { n: 10 });
    let call = slice_call("ledger", &format!("line: *, as_at: {D30}"));
    let v = cli_slice(&home, &call);
    let Value::Object(top) = &v else { panic!("{}", jcs(&v)) };
    let mut keys: Vec<&str> = top.iter().map(|(k, _)| k.as_str()).collect();
    keys.sort();
    assert_eq!(keys, ["asof", "members", "outcome", "slice"], "{}", jcs(&v));
    let mut want: Vec<String> = (1..=10).map(id).collect();
    want.push(FAULT.to_string());
    assert_eq!(lines(&v), want);
    for m in members(&v) {
        let Value::Object(f) = &m else { panic!() };
        let mut k: Vec<&str> = f.iter().map(|(k, _)| k.as_str()).collect();
        k.sort();
        assert_eq!(k, ["call", "receipt_hash", "trust", "value"], "{}", jcs(&m));
    }
    let srv = McpServer::new(resolver(&home));
    let t = mcp_get(&srv, &call);
    assert_eq!(lines(structured(&t)), want, "{}", jcs(&t));
    serving(&home, |addr| {
        let (status, head, body) = http_get(
            addr,
            &format!("/slice/{}?format=csv", encode_path(&format!("local.invalid/ledger(line: *, as_at: {D30})"))),
        );
        assert_eq!(status, 200);
        assert!(!head.to_ascii_lowercase().contains("x-datumesh-left-out"), "{head}");
        let mut csv = String::from("line,value,tx\r\n");
        for i in 1..=10 {
            let (value, tx) = if i == 3 { ("300".to_string(), T_FIX) } else { (i.to_string(), T_PUB) };
            csv.push_str(&format!("{},{value},{tx}\r\n", id(i)));
        }
        csv.push_str(&format!("{FAULT},7,{T_PUB}\r\n"));
        assert_eq!(String::from_utf8(body).unwrap(), csv);
    });
}
