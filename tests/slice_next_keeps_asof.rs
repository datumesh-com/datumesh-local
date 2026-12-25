//! An old fault of the released local (0.7.1), found by reading and confirmed on the released command line (see the report
//! that came with this file): for a recorded slice read with `asof`, the answer's `next` (`<slice>?page=<n>`, `calc.rs`
//! `slice_answer`) drops the asof, so page 2 answers as of now and the pages mix two moments silently. Written before the
//! fix; the tests of the asof and the pin FAIL until then.
//!
//! World: `local/obs(i)`, 150 recorded cells (so two pages of 100 in the full profile) at 1 Dec; the figure of `i = 120`
//! (on page 2) is 120 until 10 Dec and 999 after. The asof is 5 Dec, the clock stands at 10 Dec or later.
//!
//! What is fixed:
//! * the `next` of a page read as of an instant names that instant (and the pin, when the request had one), so following it
//!   through `get`, the MCP tool and `serve` gives pages of one asof: every page's `asof` is the instant asked, and
//!   `i = 120` is 120, not 999;
//! * a member added after the asof is not in an as-of read and does not make the read fail (the released command line
//!   answers `E_FOREIGN_UNAVAILABLE: ... local.invalid is not in the allowlist` for it: a second fault, same cause).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::io::{Read, Write};
use std::sync::Arc;

use common::{config, jsonl, upstream, ManualClock, TempDir, HOST};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::serve::Server;
use datumesh_local::{Config, Resolver};
use files_host::publisher_home;
use tools::{arr, is_error, jcs, q, structured, tool};

const SIG: &str = r#"{"args": {"i": {"type": "number", "unit": "1", "valid": false}}, "order": ["i"], "returns": {"type": "number", "unit": "1"}}"#;
const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const ASOF: &str = "2026-12-05T10:00:00.000000Z";
const T_FIX: &str = "2026-12-10T10:00:00.000000Z";
const SLICE: &str = "local/obs(i: *)";

fn row(i: usize, v: &str, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/obs", "args": {{"i": {{"type": "number", "value": "{i}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

struct W {
    r: Arc<Resolver>,
    clock: Arc<ManualClock>,
    hash: String,
    tmp: TempDir,
    _dir: TempDir,
}

/// 150 cells at `T_PUB`; with `fix`, `i = 120` becomes 999 at `T_FIX` (and, with `added`, `i = 151` appears then).
fn world(label: &str, fix: bool, added: bool) -> W {
    let dir = TempDir::new(label);
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Arc::new(Resolver::open_with_clock(c, clock.clone()).unwrap());
    let d = r.define_stored("local/obs", &json::parse(SIG.as_bytes()).unwrap()).unwrap();
    let hash = d.fn_hash.clone();
    let tmp = TempDir::new(&format!("{label}-rows"));
    clock.set(T_PUB);
    let rows: Vec<String> = (1..=150).map(|i| row(i, &i.to_string(), T_PUB)).collect();
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    let mut w = W { r, clock, hash, tmp, _dir: dir };
    if fix {
        let mut more = vec![row(120, "999", T_FIX)];
        if added {
            more.push(row(151, "151", T_FIX));
        }
        w.change("fix.jsonl", &more, T_FIX);
    }
    w.clock.set(if fix { T_FIX } else { T_PUB });
    w
}

impl W {
    fn change(&mut self, name: &str, rows: &[String], at: &str) {
        self.clock.set(at);
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        self.r.publish(&jsonl(&self.tmp, name, &refs)).unwrap();
    }
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Object(_)) => text(v.and_then(|x| x.get("value"))),
        Some(Value::String(s)) => s.clone(),
        Some(o) => o.as_number_text().map(str::to_string).unwrap_or_else(|| jcs(o)),
        None => String::new(),
    }
}

fn value_of_120(page: &Value) -> Option<String> {
    arr(page, "members").iter().find(|m| text(m.get("call")).ends_with("i: 120)")).map(|m| text(m.get("value")))
}

fn next_request(page: &Value) -> Option<String> {
    page.get("next").map(|n| text(n.get("request")))
}

fn get_json(r: &Resolver, request: &str) -> Value {
    let reply = r.get(request).unwrap_or_else(|e| panic!("{request}: {e}"));
    json::parse(&reply.body).unwrap_or_else(|e| panic!("{request}: {e:?}"))
}

/// Pages followed through `next` with `get`: (asof, whether it holds i = 120 and its figure) of each page.
fn walk_get(r: &Resolver, first: &str) -> Vec<(String, Option<String>, usize)> {
    let mut request = first.to_string();
    let mut out = Vec::new();
    for _ in 0..5 {
        let page = get_json(r, &request);
        out.push((text(page.get("asof")), value_of_120(&page), arr(&page, "members").len()));
        match next_request(&page) {
            Some(n) => request = n,
            None => break,
        }
    }
    out
}

fn mcp_get(srv: &McpServer, request: &str) -> Value {
    tool(srv, "get", &format!(r#"{{"request":{}}}"#, q(request)))
}

// ---- with an asof -------------------------------------------------------------------------------------------------------

#[test]
fn get_next_keeps_the_asof_so_every_page_is_of_one_moment() {
    let w = world("sn-get", true, false);
    let pages = walk_get(&w.r, &format!("{SLICE}?asof={ASOF}"));
    assert_eq!(pages.len(), 2, "{pages:?}");
    for (asof, _, _) in &pages {
        assert_eq!(asof, ASOF, "every page is as of the instant asked: {pages:?}");
    }
    assert_eq!(pages[1].1.as_deref(), Some("120"), "page 2 shows i = 120 as it was on 5 Dec, not 999: {pages:?}");
    assert_eq!((pages[0].2, pages[1].2), (100, 50));
}

#[test]
fn the_next_names_the_asof() {
    let w = world("sn-next", true, false);
    let page = get_json(&w.r, &format!("{SLICE}?asof={ASOF}"));
    let next = next_request(&page).expect("a next");
    assert!(next.contains(&format!("asof={ASOF}")) && next.contains("page=2"), "{next}");
}

#[test]
fn the_pin_is_kept_too() {
    let w = world("sn-pin", true, false);
    assert_eq!(w.hash.len(), 64, "the function hash from define: {}", w.hash);
    let pinned = format!("local/obs@{}(i: *)?asof={ASOF}", w.hash);
    let page = get_json(&w.r, &pinned);
    assert_eq!(text(page.get("outcome")), "slice", "{}", jcs(&page));
    let next = next_request(&page).expect("a next");
    assert!(next.contains(&format!("@{}", w.hash)) || next.contains(&w.hash), "the pin is in the next: {next}");
    assert!(next.contains(&format!("asof={ASOF}")), "{next}");
    let two = get_json(&w.r, &next);
    assert_eq!(text(two.get("asof")), ASOF);
    assert_eq!(value_of_120(&two).as_deref(), Some("120"));
}

#[test]
fn mcp_get_next_keeps_the_asof() {
    let w = world("sn-mcp", true, false);
    let srv = McpServer::new(w.r.clone());
    let one = mcp_get(&srv, &format!("{SLICE}?asof={ASOF}"));
    assert!(!is_error(&one), "{}", jcs(&one));
    let first = structured(&one);
    assert_eq!(text(first.get("asof")), ASOF);
    let next = next_request(first).expect("a next");
    let two = mcp_get(&srv, &next);
    assert!(!is_error(&two), "{}", jcs(&two));
    assert_eq!(text(structured(&two).get("asof")), ASOF, "{}", jcs(&two));
    assert_eq!(value_of_120(structured(&two)).as_deref(), Some("120"), "{}", jcs(&two));
}

fn http_get(addr: std::net::SocketAddr, path: &str) -> (u16, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "GET {path} HTTP/1.0\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (
        String::from_utf8_lossy(&buf[..split]).lines().next().unwrap().split(' ').nth(1).unwrap().parse().unwrap(),
        buf[split + 4..].to_vec(),
    )
}

/// `serve`: the page's `next` pins the asof (SPEC 5.6) and its following page, asked on this server, is as of the same
/// instant. (`serve` rewrites the link onto its own address, `http://127.0.0.1:<port>/slice/...`: it is followed from `/slice/` on.)
#[test]
fn serve_next_keeps_the_asof() {
    let w = world("sn-serve", true, false);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(w.r.clone(), "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    let path = format!(
        "/slice/{}?limit=100&asof={ASOF}",
        files_host::q(SLICE).trim_matches('"').replace("local/", "local.invalid/").replace(' ', "%20")
    );
    let (status, body) = http_get(addr, &path);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let one = json::parse(&body).unwrap();
    let next = one.get("next").and_then(Value::as_str).unwrap_or_else(|| panic!("a next: {}", jcs(&one))).to_string();
    assert!(next.contains(&format!("asof={ASOF}")), "{next}");
    let rest = next[next.find("/slice/").expect("a /slice/ path")..].to_string();
    let (status, body) = http_get(addr, &rest);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let two = json::parse(&body).unwrap();
    let hit = arr(&two, "members").iter().find(|m| {
        text(m.get("receipt").and_then(|r| r.get("cell")).and_then(|c| c.get("args")).and_then(|a| a.get("i"))) == "120"
    });
    assert_eq!(text(hit.and_then(|m| m.get("receipt")).and_then(|r| r.get("value"))), "120", "{}", jcs(&two));
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
}

// ---- a member added after the asof -------------------------------------------------------------------------------------

#[test]
fn a_member_added_after_the_asof_is_not_in_the_read_and_does_not_fail_it() {
    let w = world("sn-added", true, true);
    let pages = walk_get(&w.r, &format!("{SLICE}?asof={ASOF}"));
    assert_eq!(pages.iter().map(|p| p.2).sum::<usize>(), 150, "150 members as of 5 Dec, not 151: {pages:?}");
    assert!(pages.iter().all(|p| p.0 == ASOF), "{pages:?}");
}

// ---- a cell added, corrected and withdrawn after the asof ----------------------------------------------------------------

fn wd_row(i: usize, tx: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/obs", "args": {{"i": {{"type": "number", "value": "{i}"}}}}}}, "withdrawn": "gone", "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

/// After 5 Dec: `i = 151` is added, `i = 120` corrected to 999 and `i = 50` withdrawn. As of 5 Dec the list is the 150 cells
/// it was, with 50 in it and 120 at 120, on every page, through `get`, the MCP tool and a calc with an asof, offline (the
/// home is offline and `local.invalid` is never fetched). Released CLI today: `get ...?asof=` fails
/// (`E_FOREIGN_UNAVAILABLE`, the as-of read of a slice asks the network for a member with no version as of the asof);
/// the calc with `--asof` answers right (count 150, sum 11325); the MCP tool takes the `get` path and is read, not run, to fail.
#[test]
fn a_cell_added_corrected_and_withdrawn_after_the_asof_leaves_the_list_as_it_was() {
    let mut w = world("sn-three", true, true);
    w.change("gone.jsonl", &[wd_row(50, T_FIX)], T_FIX);
    // get: every page as of the asof, 150 members, 50 present, 151 absent, 120 at 120
    let request = format!("{SLICE}?asof={ASOF}");
    let mut seen = Vec::new();
    let mut next = Some(request.clone());
    let mut pages = 0;
    while let Some(req) = next {
        let page = get_json(&w.r, &req);
        assert_eq!(text(page.get("outcome")), "slice", "{}", jcs(&page));
        assert_eq!(text(page.get("asof")), ASOF);
        seen.extend(arr(&page, "members").iter().map(|m| (text(m.get("call")), text(m.get("value")))));
        next = next_request(&page);
        pages += 1;
        assert!(pages <= 3);
    }
    assert_eq!(seen.len(), 150, "{}", seen.len());
    assert!(seen.iter().any(|(c, _)| c.ends_with("i: 50)")), "the withdrawn cell was there then");
    assert!(!seen.iter().any(|(c, _)| c.ends_with("i: 151)")), "the added cell was not");
    assert!(seen.iter().any(|(c, v)| c.ends_with("i: 120)") && v == "120"), "the corrected cell was 120");
    // MCP
    let srv = McpServer::new(w.r.clone());
    let one = mcp_get(&srv, &request);
    assert!(!is_error(&one), "{}", jcs(&one));
    assert_eq!(text(structured(&one).get("asof")), ASOF);
    let summary_count = structured(&one).get("summary").map(|s| text(s.get("count")));
    assert_eq!(summary_count.as_deref(), Some("150"), "{}", jcs(&one));
    // the MCP calc with an asof
    for (formula, want) in [("count(local/obs(i: *))", "150"), ("sum(local/obs(i: *))", "11325")] {
        let c = tool(&srv, "calc", &format!(r#"{{"formula":{},"asof":{}}}"#, q(formula), q(ASOF)));
        assert!(!is_error(&c), "{}", jcs(&c));
        assert_eq!(text(structured(&c).get("value")), want, "{formula}: {}", jcs(&c));
    }
}

// ---- another mesh's list, read as of an instant -----------------------------------------------------------------------

/// A loopback proxy in front of the test mesh: a `GET /cell/...asof=...` whose path names `marker` is answered with the
/// canned `status` and `body`; everything else goes to the mesh (one request a connection).
fn proxy(upstream: &str, marker: &'static str, status: u16, body: &'static str) -> String {
    use std::net::{TcpListener, TcpStream};
    let target = upstream.trim_start_matches("http://").to_string();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut c) = conn else { continue };
            let target = target.clone();
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let n = c.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                let want: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while buf.len() < head_end + want {
                    let n = c.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let first = head.lines().next().unwrap_or("");
                if first.starts_with("GET /cell/") && first.contains("asof=") && first.contains(marker) {
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = c.write_all(reply.as_bytes());
                    return;
                }
                let Ok(mut u) = TcpStream::connect(&target) else { return };
                let text = head.replace("Connection: keep-alive", "Connection: close");
                let text = if text.to_ascii_lowercase().contains("connection:") {
                    text
                } else {
                    text.replacen("\r\n\r\n", "\r\nConnection: close\r\n\r\n", 1)
                };
                let _ = u.write_all(text.as_bytes());
                let _ = u.write_all(&buf[head_end..]);
                let mut out = Vec::new();
                let _ = u.read_to_end(&mut out);
                let _ = c.write_all(&out);
            });
        }
    });
    origin
}

fn fx_line(base: &str, quote: &str, tx: &str) -> Value {
    json::parse(
        format!(
            r#"{{"asof": "{tx}", "cell": {{"args": {{"base": {{"type": "string", "value": "{base}"}}, "date": {{"type": "date", "value": "2026-10-30"}}, "quote": {{"type": "string", "value": "{quote}"}}}}, "fn": "mesh-test.datumesh.com/ecb/fx_rate"}}, "licence": "CC-BY-4.0", "summary": "Synthetic test data. Licence CC-BY-4.0.", "tx": "{tx}", "value": {{"type": "number", "value": "1.5"}}}}"#
        )
        .as_bytes(),
    )
    .unwrap()
}

const EARLY: &str = "2026-10-01T10:00:00.000000Z";
const AFTER_A: &str = "2026-10-20T10:00:00.000000Z";
const A_FOREIGN: &str = "2026-10-15T10:00:00.000000Z";

/// Another mesh's list `ZZ(quote: *)` of two cells, `OK1` (recorded before A) and `late` (recorded after A, so no version
/// as of A is held), prefetched, then read as of A. The proxy answers the as-of read of the `late` cell with `answer`
/// (`None`: the mesh's own, which is `not_covered`). Returns what `get` gave: the slice page, or the failure's text.
fn foreign_as_of(base: &str, late: &'static str, answer: Option<(u16, &'static str)>) -> Result<Value, String> {
    let up = upstream();
    up.publish_lines(&[fx_line(base, "OK1", EARLY), fx_line(base, late, AFTER_A)]);
    let dir = TempDir::new("sn-foreign");
    let mut c = config(&dir, &up);
    if let Some((status, body)) = answer {
        c.peers.insert(HOST.to_string(), proxy(&up.origin, late, status, body));
    }
    let r = Resolver::open(c).unwrap();
    let slice = format!(r#"{HOST}/ecb/fx_rate(base: "{base}", quote: *, date: 2026-10-30)"#);
    r.prefetch(&slice, None, false).unwrap();
    match r.get(&format!("{slice}?asof={A_FOREIGN}")) {
        Err(e) => Err(e.to_string()),
        Ok(reply) => {
            let v = json::parse(&reply.body).unwrap();
            if text(v.get("outcome")) == "slice" {
                Ok(v)
            } else {
                Err(String::from_utf8_lossy(&reply.body).into_owned())
            }
        }
    }
}

/// `not_covered` for the late cell (the mesh has no version as of A): the cell is left out and the read is the list as of A.
#[test]
fn another_meshs_list_as_of_a_leaves_out_a_cell_that_is_not_covered() {
    let v = foreign_as_of("ZA", "NC2", None).unwrap_or_else(|e| panic!("{e}"));
    let calls: Vec<String> = arr(&v, "members").iter().map(|m| text(m.get("call"))).collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].contains("OK1"), "{calls:?}");
}

/// `error` for the late cell: the read fails and says which cell and which code. Today the list is silently short.
#[test]
fn another_meshs_list_as_of_a_fails_naming_the_cell_and_the_code_when_the_mesh_errors() {
    let e = foreign_as_of("ZB", "ER3", Some((503, r#"{"error":"E_EVAL_UNAVAILABLE","outcome":"error"}"#)))
        .expect_err("a read that cannot say what a cell was is not a shorter list");
    assert!(e.contains("ER3"), "names the cell: {e}");
    assert!(e.contains("E_EVAL_UNAVAILABLE"), "names the code: {e}");
}

/// `unlicensed` for the late cell: the same.
#[test]
fn another_meshs_list_as_of_a_fails_naming_the_cell_when_the_mesh_says_unlicensed() {
    let e = foreign_as_of("ZC", "UN4", Some((403, r#"{"outcome":"unlicensed"}"#)))
        .expect_err("a read that cannot say what a cell was is not a shorter list");
    assert!(e.contains("UN4"), "names the cell: {e}");
    assert!(e.to_ascii_lowercase().contains("unlicensed") || e.contains("E_LICENCE"), "says why: {e}");
}
