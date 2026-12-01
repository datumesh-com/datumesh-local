//! datumesh-local 0.5.6 (CONTRACT-docs-fixes-item4, "Found 1 Dec in the examples run"): the
//! command's name and version come from the binary that calls the library.
//!
//! * `cli::CommandInfo { name, version }`, `cli::run_with` and `cli::main_with`: `--version` and
//!   `version` print `datumesh <info.version>`; `cli::run` and `cli::main` keep the library's own.
//! * `McpServer::with_info(resolver, profile, info)`: the MCP `serverInfo` (legacy `initialize`
//!   and the modern `_meta`) carries `info.version`; `McpServer::new` keeps the library's own.
//! * `datumesh_local::VERSION` is the library's own version.

mod common;

use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::cli::CommandInfo;
use datumesh_local::mcp::{McpServer, Profile, Transport};

const OTHER: &str = "9.8.7";

fn info() -> CommandInfo {
    CommandInfo { name: "datumesh", version: OTHER }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn run_with(args: &[&str]) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run_with(info(), &strings(args), &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn run(args: &[&str]) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&strings(args), &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn version_constant_is_the_library_version() {
    assert_eq!(datumesh_local::VERSION, env!("CARGO_PKG_VERSION"));
}

#[test]
fn run_with_prints_the_given_version() {
    for flag in ["--version", "version"] {
        let (code, out, err) = run_with(&[flag]);
        assert_eq!(code, 0, "{flag}: {err}");
        assert_eq!(out, format!("datumesh {OTHER}\n"), "{flag}");
        assert_eq!(err, "", "{flag}");
    }
}

#[test]
fn run_with_after_home_prints_the_given_version() {
    let dir = TempDir::new("cmdinfo-home");
    let home = dir.path().to_string_lossy().into_owned();
    let (code, out, err) = run_with(&["--home", &home, "--version"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, format!("datumesh {OTHER}\n"));
}

#[test]
fn run_still_prints_the_library_version() {
    for flag in ["--version", "version"] {
        let (code, out, err) = run(&[flag]);
        assert_eq!(code, 0, "{flag}: {err}");
        assert_eq!(out, format!("datumesh {}\n", env!("CARGO_PKG_VERSION")), "{flag}");
        assert_eq!(out, format!("datumesh {}\n", datumesh_local::VERSION), "{flag}");
    }
}

/// `main_with` is the binary's entry with the given info: it has this signature.
#[test]
fn main_with_has_the_entry_signature() {
    let _: fn(CommandInfo) -> i32 = datumesh_local::cli::main_with;
    let _: fn() -> i32 = datumesh_local::cli::main;
}

fn legacy_initialize(server: &McpServer) -> Value {
    let line = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
    let out = server.handle(line, Transport::Stdio).expect("a response");
    json::parse(out.as_bytes()).unwrap()
}

fn modern_discover(server: &McpServer) -> Value {
    let line = r#"{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}"#;
    let out = server.handle(line, Transport::Stdio).expect("a response");
    json::parse(out.as_bytes()).unwrap()
}

fn jcs(v: &Value) -> String {
    String::from_utf8(v.to_jcs()).unwrap()
}

/// (name, version) of `serverInfo` in the legacy `initialize` result.
fn legacy_server_info(v: &Value) -> (String, String) {
    let r = v.get("result").unwrap_or_else(|| panic!("a result: {}", jcs(v)));
    let si = r.get("serverInfo").unwrap_or_else(|| panic!("serverInfo: {}", jcs(r)));
    name_version(si)
}

/// (name, version) of `_meta["io.modelcontextprotocol/serverInfo"]` in a modern result.
fn modern_server_info(v: &Value) -> (String, String) {
    let r = v.get("result").unwrap_or_else(|| panic!("a result: {}", jcs(v)));
    let si = r
        .get("_meta")
        .and_then(|m| m.get("io.modelcontextprotocol/serverInfo"))
        .unwrap_or_else(|| panic!("_meta serverInfo: {}", jcs(r)));
    name_version(si)
}

fn name_version(si: &Value) -> (String, String) {
    let f = |k: &str| si.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k}: {}", jcs(si))).to_string();
    (f("name"), f("version"))
}

#[test]
fn mcp_server_with_info_reports_the_given_version() {
    let up = upstream();
    for profile in [Profile::Full, Profile::Small] {
        let dir = TempDir::new("cmdinfo-mcp");
        let srv = McpServer::with_info(Arc::new(resolver(&dir, &up)), profile, info());
        assert_eq!(legacy_server_info(&legacy_initialize(&srv)), ("datumesh".to_string(), OTHER.to_string()));
        let dir = TempDir::new("cmdinfo-mcp-modern");
        let srv = McpServer::with_info(Arc::new(resolver(&dir, &up)), profile, info());
        assert_eq!(modern_server_info(&modern_discover(&srv)), ("datumesh".to_string(), OTHER.to_string()));
    }
}

#[test]
fn mcp_server_new_still_reports_the_library_version() {
    let up = upstream();
    let dir = TempDir::new("cmdinfo-mcp-lib");
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    let lib = ("datumesh".to_string(), env!("CARGO_PKG_VERSION").to_string());
    assert_eq!(legacy_server_info(&legacy_initialize(&srv)), lib);
    let dir = TempDir::new("cmdinfo-mcp-lib-modern");
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    assert_eq!(modern_server_info(&modern_discover(&srv)), lib);
}
