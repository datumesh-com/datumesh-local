//! `cache_mb` (provisional): the megabytes of answers and lists the engine keeps between requests. `Config::cache_mb`
//! (default `config::DEFAULT_CACHE_MB`, 256); the config.json member `cache_mb` (a whole number, else `Error::Config`
//! naming `cache_mb`); the environment `DATUMESH_CACHE_MB` overrides it in `Config::load` (a bad value is
//! `Error::Config` naming it); the mesh the resolver builds passes it to the engine (`MeshBuilder::cache_megabytes`), so
//! a small value bounds `MemoStats::approx_bytes` (0 keeps nothing).
//!
//! The environment cases are one test, since the environment is the process's. Names are provisional.

mod common;

use std::sync::Arc;

use common::*;
use datumesh_core::json;
use datumesh_local::config::DEFAULT_CACHE_MB;
use datumesh_local::{Config, Error, Resolver};

const SIG: &str = r#"{"args": {"day": {"type": "date", "valid": true}}, "order": ["day"], "returns": {"type": "number", "unit": "1"}}"#;

fn with_member(dir: &TempDir, member: Option<&str>) -> Result<Config, Error> {
    common::in_dir_050(dir.path()).unwrap();
    if let Some(m) = member {
        let p = dir.path().join("config.json");
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(r#""aliases_file": null"#));
        let text = text.replace(r#""aliases_file": null"#, &format!(r#""aliases_file": null, "cache_mb": {m}"#));
        std::fs::write(&p, text).unwrap();
    }
    Config::in_dir(dir.path())
}

#[test]
fn the_default_is_256() {
    assert_eq!(DEFAULT_CACHE_MB, 256);
    let dir = TempDir::new("kept-default");
    assert_eq!(with_member(&dir, None).unwrap().cache_mb, 256);
}

#[test]
fn the_config_member_is_taken() {
    for (m, want) in [("1", 1), ("64", 64), ("0", 0)] {
        let dir = TempDir::new("kept-member");
        assert_eq!(with_member(&dir, Some(m)).unwrap().cache_mb, want, "{m}");
    }
}

#[test]
fn a_wrong_member_is_a_config_error_naming_cache_mb() {
    for bad in ["\"big\"", "-1", "1.5", "true", "null", "99999999999999999999999"] {
        let dir = TempDir::new("kept-bad");
        match with_member(&dir, Some(bad)) {
            Err(Error::Config(d)) => assert!(d.contains("cache_mb"), "{bad}: {d}"),
            other => panic!("{bad}: {:?}", other.map(|c| c.cache_mb)),
        }
    }
}

#[test]
fn the_environment_overrides_the_file_in_load() {
    let dir = TempDir::new("kept-env");
    common::in_dir_050(dir.path()).unwrap();
    // `DATUMESH_HOME` is the one directory `Config::load` reads and installs into.
    std::env::set_var("DATUMESH_HOME", dir.path());
    std::env::remove_var("DATUMESH_CACHE_MB");
    assert_eq!(Config::load().unwrap().cache_mb, 256);
    std::env::set_var("DATUMESH_CACHE_MB", "32");
    assert_eq!(Config::load().unwrap().cache_mb, 32);
    std::env::set_var("DATUMESH_CACHE_MB", "0");
    assert_eq!(Config::load().unwrap().cache_mb, 0);
    for bad in ["", "abc", "-1", "1.5", "99999999999999999999999"] {
        std::env::set_var("DATUMESH_CACHE_MB", bad);
        match Config::load() {
            Err(Error::Config(d)) => assert!(d.contains("DATUMESH_CACHE_MB"), "{bad:?}: {d}"),
            other => panic!("{bad:?}: {:?}", other.map(|c| c.cache_mb)),
        }
    }
    // The file's member, with the environment unset, and beaten by the environment.
    std::env::remove_var("DATUMESH_CACHE_MB");
    let p = dir.path().join("config.json");
    let text = std::fs::read_to_string(&p)
        .unwrap()
        .replace(r#""aliases_file": null"#, r#""aliases_file": null, "cache_mb": 8"#);
    std::fs::write(&p, text).unwrap();
    assert_eq!(Config::load().unwrap().cache_mb, 8);
    std::env::set_var("DATUMESH_CACHE_MB", "2");
    assert_eq!(Config::load().unwrap().cache_mb, 2);
    std::env::remove_var("DATUMESH_CACHE_MB");
    std::env::remove_var("DATUMESH_HOME");
}

/// A resolver with `cache_mb`, one stored `rate(day)` and a computed `curve(day) = rate(day) * 2`, the computed answers
/// asked twice; the bytes the engine's memo then holds.
fn kept_after_reads(cache_mb: usize, tag: &str) -> usize {
    let up = upstream();
    let dir = TempDir::new(tag);
    let tmp = TempDir::new(&format!("{tag}-tmp"));
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let mut c = config(&dir, &up);
    c.cache_mb = cache_mb;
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

// ---- the member is not written to a new home ------------------------------------------------------------------------------

/// The lines of a config.json that are not comments (a line whose first non-blank characters are `//` is one).
fn without_comments(text: &str) -> String {
    text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// A home made new (nothing there: the first run installs the default files): its config.json has no `cache_mb` (nor the old
/// `kept_mb`), and the default, 256, is in force. Without the change the installed file has the line `"cache_mb": 256`.
#[test]
fn a_new_home_has_no_cache_mb_and_uses_the_default() {
    let dir = TempDir::new("cache-new-home");
    let c = Config::in_dir(dir.path().join("home")).unwrap();
    let text = std::fs::read_to_string(dir.path().join("home").join("config.json")).unwrap();
    let live = without_comments(&text);
    assert!(!live.contains("cache_mb"), "no member in the file of a new home: {live}");
    assert!(!live.contains("kept_mb"), "{live}");
    json::parse(live.as_bytes()).unwrap_or_else(|e| panic!("the file is JSON without its comments: {e:?}: {live}"));
    assert_eq!(c.cache_mb, DEFAULT_CACHE_MB);
    assert_eq!(c.cache_mb, 256);
    assert!(
        !without_comments(datumesh_local::config::DEFAULT_CONFIG).contains("cache_mb"),
        "nor the file it is installed from"
    );
}

/// A value the user writes there is read, and kept: opening the home again installs nothing over it and reads it again.
#[test]
fn a_value_the_user_writes_is_read_and_kept() {
    let dir = TempDir::new("cache-new-home-written");
    let home = dir.path().join("home");
    Config::in_dir(&home).unwrap();
    let p = home.join("config.json");
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(r#""aliases_file": null"#));
    let written = text.replace(r#""aliases_file": null"#, r#""aliases_file": null, "cache_mb": 8"#);
    std::fs::write(&p, &written).unwrap();
    for _ in 0..2 {
        assert_eq!(Config::in_dir(&home).unwrap().cache_mb, 8, "read");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), written, "kept: the file is as the user left it");
    }
}

/// An old `kept_mb` line is an unknown member as any other: the file is refused, naming it.
#[test]
fn an_old_kept_mb_line_is_an_unknown_member_as_any_other() {
    for member in ["kept_mb", "no_such_member"] {
        let dir = TempDir::new("cache-new-home-old");
        let home = dir.path().join("home");
        Config::in_dir(&home).unwrap();
        let p = home.join("config.json");
        let text = std::fs::read_to_string(&p).unwrap();
        std::fs::write(
            &p,
            text.replace(r#""aliases_file": null"#, &format!(r#""aliases_file": null, "{member}": 256"#)),
        )
        .unwrap();
        match Config::in_dir(&home) {
            Err(Error::Config(d)) => assert!(d.contains(&format!("unknown member {member}")), "{member}: {d}"),
            other => panic!("{member}: {:?}", other.map(|c| c.cache_mb)),
        }
    }
}
