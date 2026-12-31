//! Rows of one's own under the licence word `private` (BRIEF-private-licence.md, note 31-02). Written before the
//! source: the one word may be recorded at home (`publish`, `import-table --publish`, the MCP tool `publish`), answered
//! at home (`get`, the home's door), and used by a formula only after `licence accept`; every other restricted licence
//! stays refused at home; and no way out takes it: `export`, `root`, `publish --to`, `publish_public`,
//! `publish --to-folder` and `import-table --to-folder` refuse with `E_LICENCE_NOT_PUBLISHABLE` and send or write
//! nothing. The controls run the same calls under `CC0-1.0` (and, for the folder, an https licence of the publisher's
//! own, which the folder gives out as released), so no refusal can pass for another reason.
//!
//! Offline: the test mesh and the stub mesh are on loopback, the names are the machine's own, and the one rooted
//! host the commands name (`mesh-test.datumesh.com`) is reached through the home's `peers`, as the older tests do.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/prod_mesh.rs"]
mod prod_mesh;
#[path = "support/table_import.rs"]
mod table_import;
#[path = "support/tools.rs"]
mod tools;
#[path = "support/whatif_stub.rs"]
mod whatif_stub;

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use common::{receipt, resolver_at, s, upstream, ManualClock, TempDir, Upstream, HOST};
use datumesh_core::json;
use datumesh_local::mcp::McpServer;
use datumesh_local::serve::{encode_path, Server};
use datumesh_local::{Config, Resolver};
use files_host::{
    first_tx, function_line, number, publish_to_folder, publisher_home, rate_args, snapshot, write_lines, FILES_HOST,
    RATE, RATE_SIG,
};
use prod_mesh::{cli, fresh_home};
use table_import::{data, import, path_str, set_flag, trial_flags, trial_flags_now, CO2, CO2_LOCAL};
use tools::{everything, is_error, jcs, q, structured, tool, write_key};
use whatif_stub::{DocMode, WhatifStub};

const CODE: &str = "E_LICENCE_NOT_PUBLISHABLE";
const PRIVATE: &str = "private";
const DERIVATION: &str = "LicenseRef-datumesh-local-derivation";
const OPEN: &str = "CC0-1.0";
/// A restricted licence of the publisher's own: an https URL.
const OWN_TERMS: &str = "https://example.org/terms";
const NS: &str = "mesh-test.datumesh.com/scratch_private";

const SIG: &str =
    r#"{"args":{"id":{"type":"string","valid":false}},"order":["id"],"returns":{"type":"number","unit":"1"}}"#;
const DBL_SRC: &str = "local.invalid/lvl(id: id) * 2";
const DBL_TESTS: &str = r#"[{"call":"local/dbl(id: \"x\")","expect":"2"},{"call":"local/dbl(id: \"nope\")","expect":{"fault":"E_FORMULA_ABSENT"}}]"#;
const ROW: &str = r#"local/lvl(id: "x")"#;
const FIGURE: &str = r#"local/dbl(id: "x")"#;

// ---------------------------------------------------------------------------------------------------------------------
// The home

fn ok(dir: &TempDir, args: &[&str]) -> String {
    let (code, out, err) = cli(dir, args);
    assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
    out
}

fn define_lvl(dir: &TempDir) {
    ok(dir, &["define", "local/lvl", "--stored", "--signature", SIG]);
}

fn define_dbl(dir: &TempDir, tests: Option<&str>) {
    let mut args = vec!["define", "local/dbl", "--formula", DBL_SRC, "--signature", SIG];
    if let Some(t) = tests {
        args.extend(["--tests", t]);
    }
    ok(dir, &args);
}

/// The publish line of the row `local/lvl(id: "x")` = 1 under `licence`.
fn row_line(licence: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/lvl", "args": {{"id": {{"type": "string", "value": "x"}}}}}}, "value": {{"type": "number", "value": "1"}}, "licence": {}, "summary": "A level."}}"#,
        q(licence)
    )
}

/// `datumesh publish <file>` of the one row under `licence`.
fn put(dir: &TempDir, licence: &str) -> (i32, String, String) {
    let file = common::jsonl(dir, "row.jsonl", &[&row_line(licence)]);
    cli(dir, &["publish", &file.to_string_lossy()])
}

/// What `get` of `call` holds: (value, licence), none when it is refused or absent.
fn held(dir: &TempDir, call: &str) -> Option<(String, String)> {
    let (code, out, _) = cli(dir, &["get", call]);
    if code != 0 {
        return None;
    }
    let env = json::parse(out.lines().next()?.as_bytes()).ok()?;
    let rc = env.get("receipt")?;
    Some((s(rc, "value"), s(rc, "licence")))
}

/// Whether `text` names `word` as the licence: the private word begins its message (`private: ...`), since the word is
/// a common one; any other word is looked for as it is.
fn names_word(text: &str, word: &str) -> bool {
    if word == PRIVATE {
        text.contains(&format!("{word}: "))
    } else {
        text.contains(word)
    }
}

fn refused(what: &str, got: &(i32, String, String), word: &str) {
    let (code, out, err) = got;
    assert_ne!(*code, 0, "{what} is refused\nstdout: {out}");
    assert!(err.contains(CODE), "{what}: the code: {err}");
    assert!(names_word(err, word), "{what}: the word {word}: {err}");
}

/// A home with `local/lvl` and a row of it under `licence`; with `figure`, the formula `local/dbl` over it with its
/// tests, its figure held (the licence accepted first, when it is the one word).
struct W {
    up: Upstream,
    stub: Arc<WhatifStub>,
    dir: TempDir,
    key: PathBuf,
    _tmp: TempDir,
}

fn world(licence: &str, figure: bool) -> W {
    let up = upstream();
    let stub = WhatifStub::start(&up, DocMode::Direct);
    let dir = fresh_home(&[(HOST, &up.origin)]);
    let tmp = TempDir::new("pr-key");
    let key = tmp.path().join("namespace.key");
    write_key(&key);
    define_lvl(&dir);
    let (code, out, err) = put(&dir, licence);
    assert_eq!(code, 0, "{out}\n{err}");
    if figure {
        if licence == PRIVATE {
            ok(&dir, &["licence", "accept", PRIVATE]);
        }
        define_dbl(&dir, Some(DBL_TESTS));
        assert_eq!(held(&dir, FIGURE), Some(("2".to_string(), licence.to_string())));
    }
    W { up, stub, dir, key, _tmp: tmp }
}

fn names_json(names: &[&str]) -> String {
    format!("[{}]", names.iter().map(|n| q(n)).collect::<Vec<_>>().join(","))
}

fn created(names: &[&str]) -> String {
    let fs: Vec<String> = names
        .iter()
        .map(|n| {
            let full = format!("{NS}/{}", n.strip_prefix("local/").unwrap());
            let page = format!("https://{HOST}/fn/{}", full.strip_prefix("mesh-test.datumesh.com/").unwrap());
            format!(r#"{{"name":{},"fn_hash":"{}","page":{}}}"#, q(&full), "ab".repeat(32), q(&page))
        })
        .collect();
    let ns: Vec<String> = names.iter().map(|n| q(&format!("{NS}/{}", n.strip_prefix("local/").unwrap()))).collect();
    format!(
        r#"{{"imported":{{"functions":{},"receipts":0}},"names":[{}],"functions":[{}]}}"#,
        names.len(),
        ns.join(","),
        fs.join(",")
    )
}

fn mcp(w: &W) -> McpServer {
    McpServer::new(Arc::new(Resolver::open(Config::in_dir(w.dir.path()).unwrap()).unwrap()))
}

// ---------------------------------------------------------------------------------------------------------------------
// (a) The one word is recorded at home, three ways, and answered

#[test]
fn publish_records_a_private_row_and_get_answers_it_with_the_licence() {
    let up = upstream();
    let dir = fresh_home(&[(HOST, &up.origin)]);
    define_lvl(&dir);
    let (code, out, err) = put(&dir, PRIVATE);
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(held(&dir, ROW), Some(("1".to_string(), PRIVATE.to_string())));
}

#[test]
fn import_table_publish_records_a_private_row_and_get_answers_it_with_the_licence() {
    let up = upstream();
    let dir = fresh_home(&[(HOST, &up.origin)]);
    let mut args = trial_flags_now(CO2_LOCAL);
    let at = args.iter().position(|a| a == "--relayed-from").unwrap();
    args.drain(at..at + 5);
    args.push("--own".into());
    set_flag(&mut args, "--licence", PRIVATE);
    args.push("--publish".into());
    let (code, out, err) = import(dir.path(), &path_str(&data("co2.csv")), &args);
    assert_eq!(code, 0, "{out}\n{err}");
    let call = r#"local.invalid/co2/annual(country: "World", year: 2000)"#;
    assert_eq!(held(&dir, call), Some(("25507.824".to_string(), PRIVATE.to_string())));
}

#[test]
fn the_mcp_publish_records_a_private_row_and_get_answers_it_with_the_licence() {
    let up = upstream();
    let dir = TempDir::new("pr-mcp");
    let clock = ManualClock::new("2026-11-15T12:00:00.000000Z");
    let r = Arc::new(resolver_at(&dir, &up, &clock));
    let srv = McpServer::new(r.clone());
    let sig = r#"{"args":{"day":{"type":"date","valid":true}},"order":["day"],"returns":{"type":"number","unit":"1"}}"#;
    let cell = format!(
        r#"{{"cell":{{"fn":"local/level","args":{{"day":{{"type":"date","value":"2026-11-01"}}}}}},"value":{{"type":"number","value":"1"}},"tx":"2026-11-15T12:00:00.000000Z","asof":"2026-11-15T12:00:00.000000Z","licence":{},"summary":"A level."}}"#,
        q(PRIVATE)
    );
    let lines = format!(r#"{{"lines":[{{"function":"local/level","signature":{sig}}},{cell}]}}"#);
    let v = tool(&srv, "publish", &lines);
    assert!(!is_error(&v), "{}", jcs(&v));
    let g = r.get("local/level(day: 2026-11-01)").unwrap();
    assert_eq!(g.status, 200, "{}", String::from_utf8_lossy(&g.body));
    let rc = receipt(&g.body);
    assert_eq!((s(&rc, "value"), s(&rc, "licence")), ("1".to_string(), PRIVATE.to_string()));
}

// ---------------------------------------------------------------------------------------------------------------------
// (b) Every other restricted licence is refused at home as today

#[test]
fn every_other_restricted_licence_is_refused_at_home_and_nothing_is_recorded() {
    for licence in ["Private", "private-extra", "LicenseRef-private", OWN_TERMS, DERIVATION] {
        let up = upstream();
        let dir = fresh_home(&[(HOST, &up.origin)]);
        define_lvl(&dir);
        refused(licence, &put(&dir, licence), licence);
        assert_eq!(held(&dir, ROW), None, "{licence}: nothing is recorded");
    }
}

#[test]
fn the_mcp_publish_and_import_table_refuse_the_other_words_too() {
    let up = upstream();
    let dir = fresh_home(&[(HOST, &up.origin)]);
    define_lvl(&dir);
    let srv = McpServer::new(Arc::new(Resolver::open(Config::in_dir(dir.path()).unwrap()).unwrap()));
    for licence in [OWN_TERMS, "LicenseRef-other", DERIVATION] {
        let lines = format!(r#"{{"lines":[{}]}}"#, row_line(licence));
        let v = tool(&srv, "publish", &lines);
        assert!(is_error(&v), "{licence}: {}", jcs(&v));
        assert_eq!(s(structured(&v), "error"), CODE, "{}", jcs(structured(&v)));
        assert!(everything(&v).contains(licence), "{}", everything(&v));
    }
    assert_eq!(held(&dir, ROW), None, "nothing is recorded");
    let mut args = trial_flags_now(CO2_LOCAL);
    let at = args.iter().position(|a| a == "--relayed-from").unwrap();
    args.drain(at..at + 5);
    args.push("--own".into());
    set_flag(&mut args, "--licence", "LicenseRef-other");
    args.push("--publish".into());
    let (code, out, err) = import(dir.path(), &path_str(&data("co2.csv")), &args);
    refused("import-table --publish", &(code, out, err), "LicenseRef-other");
    let call = r#"local.invalid/co2/annual(country: "World", year: 2000)"#;
    assert_eq!(held(&dir, call), None, "nothing is recorded");
}

// ---------------------------------------------------------------------------------------------------------------------
// (c) A formula over private rows needs the acceptance

#[test]
fn a_formula_over_private_rows_is_refused_before_the_acceptance_and_answered_after_it() {
    let up = upstream();
    let dir = fresh_home(&[(HOST, &up.origin)]);
    define_lvl(&dir);
    define_dbl(&dir, None);
    assert_eq!(put(&dir, PRIVATE).0, 0);
    let (code, out, err) = cli(&dir, &["get", FIGURE]);
    assert!(held(&dir, FIGURE).is_none(), "refused before the acceptance: {code}\n{out}\n{err}");
    assert!(format!("{out}{err}").contains(&format!("accept '{PRIVATE}'")), "the word is named: {out}{err}");
    ok(&dir, &["licence", "accept", PRIVATE]);
    assert_eq!(held(&dir, FIGURE), Some(("2".to_string(), PRIVATE.to_string())));
    // The row itself was never in question.
    assert_eq!(held(&dir, ROW), Some(("1".to_string(), PRIVATE.to_string())));
}

// ---------------------------------------------------------------------------------------------------------------------
// (d) The home's door answers the row and the figure

fn get(addr: SocketAddr, path: &str) -> (u16, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "GET {path} HTTP/1.0\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&buf[..split]).into_owned();
    (head.lines().next().unwrap().split(' ').nth(1).unwrap().parse().unwrap(), buf[split + 4..].to_vec())
}

#[test]
fn the_door_answers_the_private_row_and_the_figure_over_it() {
    let w = world(PRIVATE, true);
    let r = Arc::new(Resolver::open(Config::in_dir(w.dir.path()).unwrap()).unwrap());
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = rt.block_on(Server::bind(r, "127.0.0.1:0".parse().unwrap())).unwrap();
    let addr = server.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = rt.spawn(server.run(async {
        let _ = rx.await;
    }));
    for (call, value) in [(ROW, "1"), (FIGURE, "2")] {
        let (status, body) = get(addr, &format!("/cell/{}", encode_path(call)));
        assert_eq!(status, 200, "{call}: {}", String::from_utf8_lossy(&body));
        let rc = receipt(&body);
        assert_eq!((s(&rc, "value"), s(&rc, "licence")), (value.to_string(), PRIVATE.to_string()), "{call}");
        let hash = datumesh_core::Receipt::from_value(&rc).unwrap().hash().to_string();
        let (status, _) = get(addr, &format!("/receipt/{hash}"));
        assert_eq!(status, 200, "{call}: the receipt by its hash");
    }
    let _ = tx.send(());
    rt.block_on(handle).unwrap().unwrap();
}

// ---------------------------------------------------------------------------------------------------------------------
// (e) Each way out refuses, naming the word, and writes or sends nothing

/// The ways out of a home that names functions `names`, all refused: nothing written, nothing sent.
fn every_way_out_is_refused(w: &W, names: &[&str]) {
    let key = w.key.to_string_lossy().into_owned();
    let dir = &w.dir;
    let root = |extra: &[&str]| {
        let mut a = vec!["root", "--namespace", NS, "--key", &key];
        a.extend(extra);
        a.extend(names);
        cli(dir, &a)
    };
    refused("export", &cli(dir, &["export"]), PRIVATE);
    let bundle = dir.path().join("bundle.json");
    refused("export --out", &cli(dir, &["export", "--out", bundle.to_str().unwrap()]), PRIVATE);
    assert!(!bundle.exists(), "export --out writes nothing");
    refused("root", &root(&[]), PRIVATE);
    let rooted = dir.path().join("rooted.json");
    refused("root --export", &root(&["--export", rooted.to_str().unwrap()]), PRIVATE);
    assert!(!rooted.exists(), "root --export writes nothing");
    let mut to = vec!["publish", "--to", &w.stub.origin, "--namespace", NS, "--key", &key];
    to.extend(names);
    refused("publish --to", &cli(dir, &to), PRIVATE);
    let args = format!(
        r#"{{"to":{},"namespace":{},"key":{},"names":{}}}"#,
        q(&w.stub.origin),
        q(NS),
        q(&key),
        names_json(names)
    );
    let v = tool(&mcp(w), "publish_public", &args);
    assert!(is_error(&v), "publish_public: {}", jcs(&v));
    assert_eq!(s(structured(&v), "error"), CODE, "{}", jcs(structured(&v)));
    assert!(names_word(&everything(&v), PRIVATE), "{}", everything(&v));
    assert!(w.stub.posts().is_empty(), "nothing is sent: {:?}", w.stub.posts());
}

/// The same calls under an open licence: each one works.
fn every_way_out_works(w: &W, names: &[&str]) {
    let key = w.key.to_string_lossy().into_owned();
    let dir = &w.dir;
    let plain: Vec<&str> = names.to_vec();
    w.stub.answer_bundles(201, &created(&plain));
    ok(dir, &["export"]);
    let bundle = dir.path().join("bundle.json");
    ok(dir, &["export", "--out", bundle.to_str().unwrap()]);
    assert!(bundle.exists());
    let mut a = vec!["root", "--namespace", NS, "--key", &key];
    a.extend(&plain);
    ok(dir, &a);
    let rooted = dir.path().join("rooted.json");
    let mut a = vec!["root", "--namespace", NS, "--key", &key, "--export", rooted.to_str().unwrap()];
    a.extend(&plain);
    ok(dir, &a);
    assert!(rooted.exists());
    let mut a = vec!["publish", "--to", &w.stub.origin, "--namespace", NS, "--key", &key];
    a.extend(&plain);
    ok(dir, &a);
    assert_eq!(w.stub.posts().len(), 1, "{names:?}");
    let args = format!(
        r#"{{"to":{},"namespace":{},"key":{},"names":{}}}"#,
        q(&w.stub.origin),
        q(NS),
        q(&key),
        names_json(&plain)
    );
    let v = tool(&mcp(w), "publish_public", &args);
    assert!(!is_error(&v), "publish_public: {}", jcs(&v));
    assert_eq!(w.stub.posts().len(), 2);
}

#[test]
fn every_way_out_refuses_a_function_whose_held_row_is_private() {
    let w = world(PRIVATE, false);
    every_way_out_is_refused(&w, &["local/lvl"]);
    let _ = &w.up;
}

#[test]
fn every_way_out_refuses_a_formula_whose_held_figure_is_over_private_rows() {
    // The rooted set holds the formula and the stored function it reads: the figure is the formula's held answer.
    let w = world(PRIVATE, true);
    every_way_out_is_refused(&w, &["local/lvl", "local/dbl"]);
}

#[test]
fn every_way_out_refuses_a_private_figure_when_the_row_under_it_is_open_again() {
    // Only the figure is private when the ways out run: the row's latest version, recorded later, is open, and the
    // kept figure of before still carries the one word. Nothing asks for the figure again.
    let w = world(PRIVATE, true);
    let line = row_line(OPEN).replace(r#""value": "1""#, r#""value": "5""#);
    let file = common::jsonl(&w.dir, "again.jsonl", &[&line]);
    ok(&w.dir, &["publish", &file.to_string_lossy()]);
    every_way_out_is_refused(&w, &["local/lvl", "local/dbl"]);
}

#[test]
fn the_same_ways_out_work_with_an_open_licence_on_the_row() {
    let w = world(OPEN, false);
    every_way_out_works(&w, &["local/lvl"]);
}

#[test]
fn the_same_ways_out_work_with_an_open_licence_on_the_figure() {
    let w = world(OPEN, true);
    every_way_out_works(&w, &["local/lvl", "local/dbl"]);
}

#[test]
fn definitions_only_export_and_a_function_without_rows_root_as_today() {
    let up = upstream();
    let dir = fresh_home(&[(HOST, &up.origin)]);
    define_lvl(&dir);
    define_dbl(&dir, None);
    ok(&dir, &["export"]);
    // With a private row held, a function with no held rows still roots.
    ok(&dir, &["define", "local/empty", "--stored", "--signature", SIG]);
    assert_eq!(put(&dir, PRIVATE).0, 0);
    let tmp = TempDir::new("pr-key-empty");
    let key = tmp.path().join("namespace.key");
    write_key(&key);
    let key = key.to_string_lossy().into_owned();
    ok(&dir, &["root", "--namespace", NS, "--key", &key, "local/empty"]);
    refused("export of a home with a private row", &cli(&dir, &["export"]), PRIVATE);
}

// ---------------------------------------------------------------------------------------------------------------------
// (e) The folder: refused before a key is made or a file is written

/// The publish lines of the files host: its function, and a cell a day under the licences given.
fn folder_lines(licences: &[&str]) -> Vec<String> {
    let mut lines = vec![function_line(RATE, RATE_SIG)];
    for (i, licence) in licences.iter().enumerate() {
        let day = files_host::day(i);
        let tx = first_tx(&day);
        lines.push(format!(
            r#"{{"asof": "{tx}", "cell": {{"args": {}, "fn": {}}}, "licence": {}, "summary": "A rate.", "tx": "{tx}", "value": {}}}"#,
            rate_args("EUR", "USD", &day),
            q(RATE),
            q(licence),
            number("1.1")
        ));
    }
    lines
}

struct Folder {
    dir: TempDir,
    home: PathBuf,
    folder: PathBuf,
}

impl Folder {
    fn new(what: &str) -> Folder {
        let dir = TempDir::new(what);
        let home = publisher_home(dir.path());
        let folder = dir.path().join("site");
        Folder { dir, home, folder }
    }

    /// The default key file of the host.
    fn key(&self) -> PathBuf {
        self.home.join("keys").join(format!("{FILES_HOST}.key"))
    }

    fn publish(&self, lines: &[String]) -> (i32, String, String) {
        let file = write_lines(self.dir.path(), "lines.jsonl", lines);
        publish_to_folder(&self.home, &self.folder, None, &[&file])
    }

    fn import(&self, licence: &str) -> (i32, String, String) {
        let mut args = trial_flags(CO2);
        set_flag(&mut args, "--licence", licence);
        args.extend(["--to-folder".to_string(), path_str(&self.folder)]);
        import(&self.home, &path_str(&data("co2.csv")), &args)
    }

    fn nothing_made(&self) {
        assert!(!self.folder.exists(), "no folder is made");
        assert!(!self.key().exists(), "no key file is made");
    }
}

#[test]
fn publish_to_folder_refuses_a_private_row_and_makes_no_folder_and_no_key() {
    let f = Folder::new("pr-folder-1");
    for lines in [folder_lines(&[PRIVATE]), folder_lines(&[OPEN, OPEN, PRIVATE]), folder_lines(&[PRIVATE, OPEN])] {
        let got = f.publish(&lines);
        assert_eq!(got.0, 1, "refused: {got:?}");
        refused("publish --to-folder", &got, PRIVATE);
        f.nothing_made();
    }
}

#[test]
fn publish_to_folder_refuses_the_derivation_word_and_makes_no_folder_and_no_key() {
    let f = Folder::new("pr-folder-0");
    let got = f.publish(&folder_lines(&[DERIVATION, OPEN]));
    assert_eq!(got.0, 1, "refused: {got:?}");
    refused("publish --to-folder", &got, DERIVATION);
    f.nothing_made();
}

#[test]
fn publish_to_folder_leaves_a_folder_already_written_as_it_was() {
    let f = Folder::new("pr-folder-2");
    let (code, out, err) = f.publish(&folder_lines(&[OPEN, OPEN]));
    assert_eq!(code, 0, "{out}\n{err}");
    let (before, key) = (snapshot(&f.folder), std::fs::read(f.key()).unwrap());
    let got = f.publish(&folder_lines(&[OPEN, OPEN, PRIVATE]));
    refused("publish --to-folder", &got, PRIVATE);
    assert!(snapshot(&f.folder) == before, "the folder is unchanged");
    assert!(std::fs::read(f.key()).unwrap() == key, "the key is unchanged");
}

#[test]
fn import_table_to_folder_refuses_a_private_row_and_makes_no_folder_and_no_key() {
    let f = Folder::new("pr-folder-3");
    let got = f.import(PRIVATE);
    assert_eq!(got.0, 1, "refused: {got:?}");
    refused("import-table --to-folder", &got, PRIVATE);
    f.nothing_made();
}

#[test]
fn the_folder_still_gives_out_open_data_and_a_restricted_licence_of_the_publishers_own() {
    for licence in [OPEN, OWN_TERMS] {
        let f = Folder::new("pr-folder-4");
        let (code, out, err) = f.publish(&folder_lines(&[licence, licence, licence]));
        assert_eq!(code, 0, "{licence}: {out}\n{err}");
        assert!(f.folder.join("catalog.json").exists() && f.key().exists(), "{licence}");
        let g = Folder::new("pr-folder-5");
        let (code, out, err) = g.import(licence);
        assert_eq!(code, 0, "{licence}: {out}\n{err}");
        assert!(g.folder.join("catalog.json").exists() && g.key().exists(), "{licence}");
    }
}
