//! Helpers of the files-publishing tests (CONTRACT-files-publishing F5; SPEC.md 9.10, spec-0.7.1): the command in
//! process, homes, the publish lines of three functions and 100 stored cells, a plain static file server on loopback
//! (std only: it serves a folder's files by path, ignores the query string, answers 404 for anything else, and logs
//! every path asked for), and the same lines published to an in-process mesh of the same host and key, for comparing
//! answers.
//!
//! The command these tests fix (the implementer follows it; nothing here exists before the feature):
//!
//! ```text
//! datumesh [--home <dir>] publish --to-folder <dir> --host <domain> [--key <file>] <file.jsonl>...
//! ```
//!
//! * The inputs are the publish lines of `datumesh-mesh publish-stored` (http 0.5.5's format): function, formula,
//!   catalog, cell and close lines, every name a full name under `--host`. The folder is the state: a second run reads
//!   it again and adds to it.
//! * With no `--key`, the key is `<config dir>/keys/<domain>.key` (with `--home H`: `H/keys/<domain>.key`), made when
//!   absent: Ed25519, mode 0600, the machine key's format (64 hex digits of the seed, then `valid_from=<instant>`),
//!   never printed. The receipts are signed as `publish-stored` signs them (the same receipts and hashes for the same
//!   lines, key and host).
//! * Standard output is one JSON line (JCS): `{"added": [<path>...], "cells": "<n>", "changed": [<path>...],
//!   "folder": "<dir>", "functions": "<n>", "host": "<domain>", "key": "<key file>", "versions": "<n>"}`; paths are
//!   relative to the folder with `/`, ascending. A run that adds nothing writes nothing (both lists empty).
//! * Exit 0 on success, 2 for a usage error, 1 when refused (nothing written).

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use datumesh_core::json::{self, Value};
use datumesh_core::SigningKey;
use datumesh_http::publish::{publish_stored_with, PublishOptions};
use datumesh_http::{Config as MeshConfig, Mesh};
use datumesh_store::{SqliteStore, Store};

use crate::common::{ManualClock, TempDir};

/// The files host of these tests: a rooted name, reached on loopback through the reader's `peers`.
pub const FILES_HOST: &str = "example.org";
/// The origin its files document names.
pub const ORIGIN: &str = "https://example.org";
pub const RATE: &str = "example.org/fx/rate";
pub const TEMP: &str = "example.org/weather/temp";
pub const HOLIDAY: &str = "example.org/cal/holiday";
/// Where every function is bound from (before every cell's `tx`).
pub const BOUND: &str = "2026-09-01T00:00:00.000000Z";
/// The `valid_from` of the fixed key (`--key`), before every cell.
pub const KEY_FROM: &str = "2026-01-01T00:00:00.000000Z";
/// The fixed key's seed: the same key signs the folder and the comparison mesh.
pub const SEED: [u8; 32] = [7u8; 32];

pub fn seed_hex() -> String {
    SEED.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn fixed_key() -> SigningKey {
    SigningKey::from_seed(&SEED)
}

/// Writes the fixed key in the machine key's format (mode 0600) to `path`.
pub fn write_fixed_key(path: &Path) {
    std::fs::write(path, format!("{}\nvalid_from={KEY_FROM}\n", seed_hex())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The command in process

/// Runs `datumesh --home <home> <args>` in process: (exit status, stdout, stderr).
pub fn dm(home: &Path, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), home.to_string_lossy().into_owned()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// `publish --to-folder <folder> --host example.org [--key <key>] --own <inputs>...` (the tests' cells are the
/// publisher's own: `--own`, CONTRACT-p4-trial-fixes.md item 9)
pub fn publish_to_folder(home: &Path, folder: &Path, key: Option<&Path>, inputs: &[&Path]) -> (i32, String, String) {
    let folder = folder.to_string_lossy().into_owned();
    let mut args = vec!["publish", "--to-folder", folder.as_str(), "--host", FILES_HOST];
    let key = key.map(|k| k.to_string_lossy().into_owned());
    if let Some(k) = &key {
        args.extend(["--key", k.as_str()]);
    }
    args.push("--own");
    let inputs: Vec<String> = inputs.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    args.extend(inputs.iter().map(String::as_str));
    dm(home, &args)
}

/// The JSON line a successful `publish --to-folder` writes on stdout.
pub fn report(out: &str) -> Value {
    let line = out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("a JSON line on stdout: {out}"));
    json::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{e}: {line}"))
}

pub fn strings(v: &Value, k: &str) -> Vec<String> {
    match v.get(k) {
        Some(Value::Array(a)) => a.iter().map(|x| x.as_str().unwrap().to_string()).collect(),
        other => panic!("{k}: an array of paths, not {other:?}"),
    }
}

pub fn st(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} in {}", jcs(v))).to_string()
}

pub fn jcs(v: &Value) -> String {
    String::from_utf8(v.to_jcs()).unwrap()
}

/// A JSON string literal.
pub fn q(s: &str) -> String {
    jcs(&Value::String(s.to_string()))
}

// ---------------------------------------------------------------------------------------------------------------------
// Homes

/// A publisher's home: the default configuration.
pub fn publisher_home(dir: &Path) -> PathBuf {
    let home = dir.join("publisher-home");
    datumesh_local::Config::in_dir(&home).unwrap();
    home
}

/// A reader's home whose allowlist is `example.org` only and whose peers map it to `origin` (a loopback static server
/// or the comparison mesh), as the existing tests reach unrooted and loopback hosts.
pub fn reader_home(dir: &Path, name: &str, origin: &str) -> PathBuf {
    let home = dir.join(name);
    datumesh_local::Config::in_dir(&home).unwrap();
    let path = home.join("config.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text
        .replace(
            r#""allowlist": ["datumesh.com", "mesh-test.datumesh.com"]"#,
            &format!(r#""allowlist": ["{FILES_HOST}"]"#),
        )
        .replace(r#""peers": {}"#, &format!(r#""peers": {{"{FILES_HOST}": "{origin}"}}"#));
    assert!(text.contains(&format!(r#""peers": {{"{FILES_HOST}""#)), "peers written");
    std::fs::write(&path, text).unwrap();
    home
}

// ---------------------------------------------------------------------------------------------------------------------
// The publish lines

pub const RATE_SIG: &str = r#"{"args": {"base": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote", "date"], "returns": {"type": "number", "unit": {"of": {"arg": "quote"}, "per": {"arg": "base"}}}}"#;
pub const TEMP_SIG: &str = r#"{"args": {"city": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}}, "order": ["city", "date"], "returns": {"type": "number", "unit": "1"}}"#;
pub const HOLIDAY_SIG: &str = r#"{"args": {"calendar": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}}, "order": ["calendar", "date"], "returns": "boolean"}"#;

pub fn function_line(name: &str, sig: &str) -> String {
    format!(r#"{{"bound": "{BOUND}", "function": {}, "signature": {sig}}}"#, q(name))
}

pub fn catalog_line(name: &str, label: &str, description: &str, facets: Option<&str>) -> String {
    let facets = facets.map(|f| format!(r#", "facets": {f}"#)).unwrap_or_default();
    format!(
        r#"{{"catalog": {}, "description": {}, "kind": "function", "label": {}{facets}}}"#,
        q(name),
        q(description),
        q(label)
    )
}

/// The date `2026-10-01` plus `i` days (i < 31).
pub fn day(i: usize) -> String {
    assert!(i < 31);
    format!("2026-10-{:02}", i + 1)
}

/// A cell line: `args` is the JSON object text of the typed arguments.
pub fn cell_line(name: &str, args: &str, value: &str, tx: &str, asof: &str) -> String {
    format!(
        r#"{{"asof": "{asof}", "cell": {{"args": {args}, "fn": {}}}, "licence": "CC-BY-4.0", "summary": "Synthetic test data for the files-publishing tests. Licence CC-BY-4.0.", "tx": "{tx}", "value": {value}}}"#,
        q(name)
    )
}

pub fn rate_args(base: &str, quote: &str, date: &str) -> String {
    format!(
        r#"{{"base": {{"type": "string", "value": "{base}"}}, "date": {{"type": "date", "value": "{date}"}}, "quote": {{"type": "string", "value": "{quote}"}}}}"#
    )
}

pub fn temp_args(city: &str, date: &str) -> String {
    format!(r#"{{"city": {{"type": "string", "value": "{city}"}}, "date": {{"type": "date", "value": "{date}"}}}}"#)
}

pub fn holiday_args(date: &str) -> String {
    format!(r#"{{"calendar": {{"type": "string", "value": "TARGET"}}, "date": {{"type": "date", "value": "{date}"}}}}"#)
}

/// A number value, its decimal written without trailing zeros (3.2's canonical form).
pub fn number(v: &str) -> String {
    let v = if v.contains('.') { v.trim_end_matches('0').trim_end_matches('.') } else { v };
    format!(r#"{{"type": "number", "value": "{v}"}}"#)
}

/// The call of a rate cell.
pub fn rate_call(base: &str, quote: &str, date: &str) -> String {
    format!(r#"{RATE}(base: "{base}", quote: "{quote}", date: {date})"#)
}

/// The tx (and asof) of a cell's first version: its day at 16:00.
pub fn first_tx(date: &str) -> String {
    format!("{date}T16:00:00.000000Z")
}

/// The rate value of a cell: deterministic, distinct per (quote, day).
pub fn rate_value(quote: &str, i: usize) -> String {
    let base = if quote == "USD" { 11000 } else { 8600 };
    format!("{}.{:04}", (base + i * 7) / 10000, (base + i * 7) % 10000)
}

/// Extra versions of `rate(EUR, USD, 2026-10-01)` in the first run: a correction at `USD1_V2` and another at `USD1_V3`.
pub const USD1_V2: &str = "2026-10-05T16:00:00.000000Z";
pub const USD1_V3: &str = "2026-10-10T16:00:00.000000Z";
/// The extra version of `rate(EUR, GBP, 2026-10-02)`: `tx` `GBP2_TX`, `asof` later, `GBP2_ASOF` (D131's skipped entry).
pub const GBP2_TX: &str = "2026-10-03T16:00:00.000000Z";
pub const GBP2_ASOF: &str = "2026-10-06T00:00:00.000000Z";

/// The first run's lines: three stored functions (two with a catalog line), and 100 stored cells: `rate` for EUR/USD
/// and EUR/GBP on 25 days (50), `temp` for two cities on 15 days (30), `holiday` on 20 days (20); plus two more
/// versions of `rate(EUR, USD, 2026-10-01)` and one of `rate(EUR, GBP, 2026-10-02)` whose `asof` is after its `tx`.
pub fn first_lines() -> Vec<String> {
    let mut lines = vec![
        function_line(RATE, RATE_SIG),
        function_line(TEMP, TEMP_SIG),
        function_line(HOLIDAY, HOLIDAY_SIG),
        catalog_line(
            RATE,
            "reference exchange rate",
            "Synthetic reference rates: units of quote per unit of base.",
            Some(r#"{"domain": ["finance"], "measure": ["exchange_rate"]}"#),
        ),
        catalog_line(TEMP, "daily temperature", "Synthetic daily temperatures by city, in degrees.", None),
    ];
    for quote in ["USD", "GBP"] {
        for i in 0..25 {
            let d = day(i);
            let tx = first_tx(&d);
            lines.push(cell_line(RATE, &rate_args("EUR", quote, &d), &number(&rate_value(quote, i)), &tx, &tx));
        }
    }
    for (c, city) in ["paris", "oslo"].iter().enumerate() {
        for i in 0..15 {
            let d = day(i);
            let tx = first_tx(&d);
            lines.push(cell_line(TEMP, &temp_args(city, &d), &number(&format!("{}", 10 + c * 5 + i % 7)), &tx, &tx));
        }
    }
    for i in 0..20 {
        let d = day(i);
        let tx = first_tx(&d);
        let v = if i % 7 == 5 || i % 7 == 6 { "true" } else { "false" };
        lines.push(cell_line(HOLIDAY, &holiday_args(&d), &format!(r#"{{"type": "boolean", "value": {v}}}"#), &tx, &tx));
    }
    let usd1 = rate_args("EUR", "USD", &day(0));
    lines.push(cell_line(RATE, &usd1, &number("1.1111"), USD1_V2, USD1_V2));
    lines.push(cell_line(RATE, &usd1, &number("1.1122"), USD1_V3, USD1_V3));
    lines.push(cell_line(RATE, &rate_args("EUR", "GBP", &day(1)), &number("0.8699"), GBP2_TX, GBP2_ASOF));
    lines
}

/// The tx of the second run's `i`-th new version (after every version of the first run, before today).
pub fn second_tx(i: usize) -> String {
    format!("2026-11-01T10:{:02}:00.000000Z", i)
}

/// The second run's lines: 10 new versions (of `rate(EUR, USD, day 10..20)`) and a close of `holiday`.
pub fn second_lines() -> Vec<String> {
    let mut lines = Vec::new();
    for i in 0..10 {
        let tx = second_tx(i);
        lines.push(cell_line(RATE, &rate_args("EUR", "USD", &day(10 + i)), &number(&format!("1.2{i:03}")), &tx, &tx));
    }
    lines.push(format!(r#"{{"close": {}}}"#, q(HOLIDAY)));
    lines
}

pub fn write_lines(dir: &Path, name: &str, lines: &[String]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    path
}

// ---------------------------------------------------------------------------------------------------------------------
// The folder

/// Every file under `dir` (dotfiles included), by its path relative to `dir` with `/`, with its bytes.
pub fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(at).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>();
                out.insert(rel.join("/"), std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    if dir.exists() {
        walk(dir, dir, &mut out);
    }
    out
}

/// The file of the folder a URL of the files host names (`https://example.org/<path>`).
pub fn file_of(folder: &Path, url: &str) -> PathBuf {
    let rest = url.strip_prefix(&format!("{ORIGIN}/")).unwrap_or_else(|| panic!("{url} is not on {ORIGIN}"));
    folder.join(rest)
}

/// A template of the files document with its placeholder filled.
pub fn fill(template: &str, placeholder: &str, value: &str) -> String {
    template.replace(&format!("{{{placeholder}}}"), value)
}

// ---------------------------------------------------------------------------------------------------------------------
// A plain static file server on loopback

/// A static file server for one folder: `GET <path>` serves `<folder>/<path>` (the query string ignored, as a static
/// host does), 404 otherwise. Paths asked for are logged in order; an override answers a path with a fixed status and
/// body (a server error, say).
/// Fixed answers by path: the status and the body.
pub type Overrides = Arc<Mutex<BTreeMap<String, (u16, Vec<u8>)>>>;

pub struct StaticServer {
    pub addr: SocketAddr,
    pub log: Arc<Mutex<Vec<String>>>,
    pub overrides: Overrides,
}

impl StaticServer {
    pub fn start(folder: &Path) -> StaticServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let overrides = Arc::new(Mutex::new(BTreeMap::new()));
        let (folder, l, o) = (folder.to_path_buf(), log.clone(), overrides.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let (folder, l, o) = (folder.clone(), l.clone(), o.clone());
                std::thread::spawn(move || serve_one(stream, &folder, &l, &o));
            }
        });
        StaticServer { addr, log, overrides }
    }

    pub fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The paths asked for so far, in order.
    pub fn paths(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    pub fn clear_log(&self) {
        self.log.lock().unwrap().clear();
    }

    pub fn answer(&self, path: &str, status: u16, body: &[u8]) {
        self.overrides.lock().unwrap().insert(path.to_string(), (status, body.to_vec()));
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn serve_one(
    stream: TcpStream,
    folder: &Path,
    log: &Mutex<Vec<String>>,
    overrides: &Mutex<BTreeMap<String, (u16, Vec<u8>)>>,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h == "\r\n" || h == "\n" || h.is_empty() {
            break;
        }
    }
    let target = request.split(' ').nth(1).unwrap_or("/").to_string();
    let path = percent_decode(target.split('?').next().unwrap_or("/"));
    log.lock().unwrap().push(path.clone());
    let (status, body) = if let Some(o) = overrides.lock().unwrap().get(&path).cloned() {
        o
    } else {
        let rel = path.trim_start_matches('/');
        let file = folder.join(rel);
        if rel.split('/').any(|seg| seg == "..") || !file.is_file() {
            (404, b"not found\n".to_vec())
        } else {
            (200, std::fs::read(&file).unwrap_or_default())
        }
    };
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Error",
    };
    let ctype = if path.ends_with(".json") { "application/json" } else { "application/octet-stream" };
    let mut s = stream;
    let _ = write!(
        s,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(&body);
    let _ = s.flush();
    let mut rest = Vec::new();
    let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(10)));
    let _ = s.read_to_end(&mut rest);
}

// ---------------------------------------------------------------------------------------------------------------------
// The comparison mesh: the same lines published by datumesh-http as the mesh of example.org, with the fixed key

pub struct FilesMesh {
    pub origin: String,
    pub store: Arc<dyn Store + Send + Sync>,
    _rt: tokio::runtime::Runtime,
    _dir: TempDir,
}

/// The mesh of `example.org` signing with the fixed key, holding `lines` (published at a clock of `KEY_FROM`, so the
/// functions' starts are not earlier than the mesh clock), served on loopback.
pub fn files_mesh(lines: &[String]) -> FilesMesh {
    let dir = TempDir::new("files-mesh");
    let store = SqliteStore::open(dir.path().join("mesh.sqlite")).unwrap();
    datumesh_store::migrate::sqlite::apply(&store).unwrap();
    let store: Arc<dyn Store + Send + Sync> = Arc::new(store);
    let doc = datumesh_http::keydoc::with_key(FILES_HOST, None, &fixed_key(), KEY_FROM).unwrap();
    store.put_namespace(FILES_HOST, &doc, KEY_FROM).unwrap();
    let path = write_lines(dir.path(), "lines.jsonl", lines);
    let options = PublishOptions { clock: ManualClock::new(KEY_FROM), backfill: None };
    publish_stored_with(&*store, &fixed_key(), FILES_HOST, &[FILES_HOST.to_string()], &path, &options)
        .unwrap_or_else(|e| panic!("the comparison mesh refused the lines: {e:?}"));
    let mut config = MeshConfig::new(FILES_HOST);
    config.rate.enabled = false;
    config.cross_mesh = false;
    let mesh = Mesh::builder(config, store.clone()).signing_key(fixed_key()).licence("CC-BY-4.0").build().unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    let router = mesh.router();
    rt.spawn(async move {
        axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    FilesMesh { origin: format!("http://{addr}"), store, _rt: rt, _dir: dir }
}

// ---------------------------------------------------------------------------------------------------------------------
// Answers

/// The envelope a `get` wrote on stdout (its first line).
pub fn envelope(out: &str) -> Value {
    let line = out.lines().next().unwrap_or_else(|| panic!("an envelope on stdout: {out:?}"));
    json::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{e}: {line}"))
}

/// The receipt of an envelope, as JSON text, and its hash.
pub fn receipt_of(env: &Value) -> (Vec<u8>, String) {
    let r = env.get("receipt").unwrap_or_else(|| panic!("a receipt in {}", jcs(env)));
    let bytes = r.to_jcs();
    let hash = datumesh_core::Receipt::from_json(&bytes).unwrap().hash().to_string();
    (bytes, hash)
}
