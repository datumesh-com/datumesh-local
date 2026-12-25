//! `kept_mb` (provisional): the megabytes of answers and lists the engine keeps between requests. `Config::kept_mb`
//! (default `config::DEFAULT_KEPT_MB`, 256); the config.json member `kept_mb` (a whole number, else `Error::Config`
//! naming `kept_mb`); the environment `DATUMESH_KEPT_MB` overrides it in `Config::load` (a bad value is
//! `Error::Config` naming it); the mesh the resolver builds passes it to the engine (`MeshBuilder::kept_megabytes`), so
//! a small value bounds `MemoStats::approx_bytes` (0 keeps nothing).
//!
//! The environment cases are one test, since the environment is the process's. Names are provisional.

mod common;

use std::sync::Arc;

use common::*;
use datumesh_core::json;
use datumesh_local::config::DEFAULT_KEPT_MB;
use datumesh_local::{Config, Error, Resolver};

const SIG: &str = r#"{"args": {"day": {"type": "date", "valid": true}}, "order": ["day"], "returns": {"type": "number", "unit": "1"}}"#;

fn with_member(dir: &TempDir, member: Option<&str>) -> Result<Config, Error> {
    common::in_dir_050(dir.path()).unwrap();
    if let Some(m) = member {
        let p = dir.path().join("config.json");
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(r#""aliases_file": null"#));
        let text = text.replace(r#""aliases_file": null"#, &format!(r#""aliases_file": null, "kept_mb": {m}"#));
        std::fs::write(&p, text).unwrap();
    }
    Config::in_dir(dir.path())
}

#[test]
fn the_default_is_256() {
    assert_eq!(DEFAULT_KEPT_MB, 256);
    let dir = TempDir::new("kept-default");
    assert_eq!(with_member(&dir, None).unwrap().kept_mb, 256);
}

#[test]
fn the_config_member_is_taken() {
    for (m, want) in [("1", 1), ("64", 64), ("0", 0)] {
        let dir = TempDir::new("kept-member");
        assert_eq!(with_member(&dir, Some(m)).unwrap().kept_mb, want, "{m}");
    }
}

#[test]
fn a_wrong_member_is_a_config_error_naming_kept_mb() {
    for bad in ["\"big\"", "-1", "1.5", "true", "null", "99999999999999999999999"] {
        let dir = TempDir::new("kept-bad");
        match with_member(&dir, Some(bad)) {
            Err(Error::Config(d)) => assert!(d.contains("kept_mb"), "{bad}: {d}"),
            other => panic!("{bad}: {:?}", other.map(|c| c.kept_mb)),
        }
    }
}

#[test]
fn the_environment_overrides_the_file_in_load() {
    let dir = TempDir::new("kept-env");
    common::in_dir_050(dir.path()).unwrap();
    // `DATUMESH_HOME` is the one directory `Config::load` reads and installs into.
    std::env::set_var("DATUMESH_HOME", dir.path());
    std::env::remove_var("DATUMESH_KEPT_MB");
    assert_eq!(Config::load().unwrap().kept_mb, 256);
    std::env::set_var("DATUMESH_KEPT_MB", "32");
    assert_eq!(Config::load().unwrap().kept_mb, 32);
    std::env::set_var("DATUMESH_KEPT_MB", "0");
    assert_eq!(Config::load().unwrap().kept_mb, 0);
    for bad in ["", "abc", "-1", "1.5", "99999999999999999999999"] {
        std::env::set_var("DATUMESH_KEPT_MB", bad);
        match Config::load() {
            Err(Error::Config(d)) => assert!(d.contains("DATUMESH_KEPT_MB"), "{bad:?}: {d}"),
            other => panic!("{bad:?}: {:?}", other.map(|c| c.kept_mb)),
        }
    }
    // The file's member, with the environment unset, and beaten by the environment.
    std::env::remove_var("DATUMESH_KEPT_MB");
    let p = dir.path().join("config.json");
    let text = std::fs::read_to_string(&p)
        .unwrap()
        .replace(r#""aliases_file": null"#, r#""aliases_file": null, "kept_mb": 8"#);
    std::fs::write(&p, text).unwrap();
    assert_eq!(Config::load().unwrap().kept_mb, 8);
    std::env::set_var("DATUMESH_KEPT_MB", "2");
    assert_eq!(Config::load().unwrap().kept_mb, 2);
    std::env::remove_var("DATUMESH_KEPT_MB");
    std::env::remove_var("DATUMESH_HOME");
}

/// A resolver with `kept_mb`, one stored `rate(day)` and a computed `curve(day) = rate(day) * 2`, the computed answers
/// asked twice; the bytes the engine's memo then holds.
fn kept_after_reads(kept_mb: usize, tag: &str) -> usize {
    let up = upstream();
    let dir = TempDir::new(tag);
    let tmp = TempDir::new(&format!("{tag}-tmp"));
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let mut c = config(&dir, &up);
    c.kept_mb = kept_mb;
    let r = Arc::new(Resolver::open_with_clock(c, clock.clone()).unwrap());
    let sig = json::parse(SIG.as_bytes()).unwrap();
    r.define_stored("local/rate", &sig).unwrap();
    let lines: Vec<String> = (1..=20)
        .map(|d| {
            format!(
                r#"{{"cell": {{"fn": "local/rate", "args": {{"day": {{"type": "date", "value": "2026-11-{d:02}"}}}}}}, "value": {{"type": "number", "value": "{d}"}}, "tx": "2026-11-15T10:30:00.000000Z", "asof": "2026-11-15T10:30:00.000000Z", "licence": "CC0-1.0", "summary": "A test cell."}}"#
            )
        })
        .collect();
    let refs: Vec<&str> = lines.iter().map(|l| l.as_str()).collect();
    // Recorded after the function was bound, and before the publish's now.
    clock.set("2026-11-15T11:00:00.000000Z");
    r.publish(&jsonl(&tmp, "rate.jsonl", &refs)).unwrap();
    clock.set("2026-11-15T12:00:00.000000Z");
    r.define_formula("local/curve", "local.invalid/rate(day: day) * 2", &sig).unwrap();
    for _ in 0..2 {
        for d in 1..=20 {
            let a = r.get(&format!("local/curve(day: 2026-11-{d:02})")).unwrap();
            assert_eq!(s(&receipt(&a.body), "value"), (d * 2).to_string());
        }
    }
    r.mesh().engine().memo_stats().approx_bytes
}

#[test]
fn a_small_value_bounds_what_the_memo_holds() {
    let all = kept_after_reads(256, "kept-big");
    assert!(all > 0, "the default keeps the computed answers: {all}");
    assert_eq!(kept_after_reads(0, "kept-zero"), 0, "0 keeps nothing");
    // 1 MB is 1,048,576 bytes: the memo stays within it (the twenty answers are far under it, so only a bound that
    // is a number of bytes, not megabytes, would show here: the test below uses 0 for the strict case).
    assert!(kept_after_reads(1, "kept-one") <= 1 << 20);
}
