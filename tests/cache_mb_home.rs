//! `DATUMESH_CACHE_MB` holds on the command line when the home is named with `--home` (track 1, 25 Dec; test writer's; not compiled or run;
//! tests/cache_mb.rs is released and unchanged). Today `--home` ignores the variable. The rule: the variable, when set, goes before
//! config.json's `cache_mb`, whichever way the home is named.
//!
//! The program is run as the other CLI tests run it (`cli::run` with `--home <h>`), with its environment set for the process; the environment is
//! the process's, so all the cases are ONE test, in this order:
//! 1. `--home <h>` with DATUMESH_CACHE_MB=abc fails naming the variable (the red one);
//! 2. with 32 it answers as usual;
//! 3. with the variable unset a bad `cache_mb` in config.json still fails naming `cache_mb`;
//! 4. the file is read whole and checked first (README: anything else is refused at start): with 32 set and a BAD member in config.json it
//!    still fails naming `cache_mb`; and with abc set a GOOD member (64) does not save it: it fails naming the variable.
//!
//! WHICH of two good values is in force cannot be seen from outside the process (no command prints `cache_mb`, and the engine's `MemoStats` are
//! not reachable through `cli::run`), so it is not pinned here; for `Config::load`, cache_mb.rs pins it.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json;
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};

const ROW_SIG: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;
const CELL: &str = r#"local/row(id: "r1")"#;
const T_PUB: &str = "2026-12-01T10:00:00.000000Z";

/// A home with one recorded row.
fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new("cache-mb-home");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_stored("local/row", &json::parse(ROW_SIG.as_bytes()).unwrap()).unwrap();
    clock.set(T_PUB);
    let tmp = TempDir::new("cache-mb-home-rows");
    let line = format!(
        r#"{{"cell": {{"fn": "local/row", "args": {{"id": {{"type": "string", "value": "r1"}}}}}}, "value": {{"type": "number", "value": "7"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    );
    r.publish(&jsonl(&tmp, "rows.jsonl", &[&line])).unwrap();
    drop(r);
    (dir, home)
}

/// Writes config.json from `original` (its text as the home was made, read once) with the member `cache_mb` set to `member` (raw JSON
/// text), or the original. A new home has no such member: it is added after `aliases_file`, the last one.
fn set_member(home: &Path, original: &str, member: Option<&str>) {
    let marker = r#""aliases_file": null"#;
    assert!(original.contains(marker), "config.json: {original}");
    let text = match member {
        Some(m) => original.replace(marker, &format!(r#""aliases_file": null, "cache_mb": {m}"#)),
        None => original.to_string(),
    };
    std::fs::write(home.join("config.json"), text).unwrap();
}

fn get(home: &Path) -> (i32, String, String) {
    dm(home, &["--offline", "get", CELL])
}

#[test]
fn the_variable_goes_before_the_file_when_the_home_is_named_with_home() {
    let (_d, home) = home();
    let original = std::fs::read_to_string(home.join("config.json")).unwrap();
    std::env::remove_var("DATUMESH_CACHE_MB");
    // 1. A bad variable fails naming the variable (the red one: today `--home` ignores it).
    std::env::set_var("DATUMESH_CACHE_MB", "abc");
    let (code, out, err) = get(&home);
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("DATUMESH_CACHE_MB"), "names the variable: {err}");
    // 2. With 32 it answers as usual.
    std::env::set_var("DATUMESH_CACHE_MB", "32");
    let (code, out, err) = get(&home);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("\"7\""), "the value: {out}");
    // 3. Unset: a bad `cache_mb` in config.json still fails naming cache_mb.
    std::env::remove_var("DATUMESH_CACHE_MB");
    set_member(&home, &original, Some("\"big\""));
    let (code, out, err) = get(&home);
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("cache_mb"), "names cache_mb: {err}");
    // 4. The file is read whole and checked first, so a variable does not excuse a wrong file; and a good file does not excuse a wrong variable.
    std::env::set_var("DATUMESH_CACHE_MB", "32");
    let (code, out, err) = get(&home);
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("cache_mb"), "a wrong file is refused whatever the variable: {err}");
    set_member(&home, &original, Some("64"));
    std::env::set_var("DATUMESH_CACHE_MB", "abc");
    let (code, _, err) = get(&home);
    assert_ne!(code, 0);
    assert!(err.contains("DATUMESH_CACHE_MB"), "{err}");
    std::env::remove_var("DATUMESH_CACHE_MB");
    // And with neither a bad variable nor a bad file (the original text written back): it answers.
    set_member(&home, &original, None);
    let (code, out, err) = get(&home);
    assert_eq!(code, 0, "{out}\n{err}");
}
