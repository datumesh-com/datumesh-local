//! Rooting a set with a method-less formula that reads ITSELF (`balance(day)` = `... balance(day - 1 d) + moves(day)`), the
//! implementer's request of 25 Dec. By the reading of `src/rooting.rs` the set was refused as "the formulas of the set read
//! each other (a cycle)", since a function's own name is among its inputs. Wanted: such a set roots; the rooted body reads the
//! ROOTED name (not the local one); the figure is right after the bundle is imported (60 on the 3rd); and two formulas that
//! read each other stay refused.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::{Resolver, RootPlan};

const T: &str = "2026-11-15T12:00:00.000000Z";
const T_IMPORT: &str = "2026-11-15T12:00:01.000000Z";
const CELLS_TX: &str = "2026-11-15T11:00:00.000000Z";
const NS: &str = "mesh-test.datumesh.com/scratch_1_8b";
const SIG: &str = r#"{"args": {"day": {"type": "date", "valid": true}}, "order": ["day"], "returns": {"type": "number", "unit": "1"}}"#;

fn sig() -> Value {
    json::parse(SIG.as_bytes()).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

struct Setup {
    up: Upstream,
    tmp: TempDir,
    clock: Arc<ManualClock>,
    r: Resolver,
    key: PathBuf,
    /// The resolver's home: declared last, so that the resolver is dropped before its home is removed.
    _dir: TempDir,
}

fn setup() -> Setup {
    let up = upstream();
    let dir = TempDir::new("rooting-self");
    let tmp = TempDir::new("rooting-self-tmp");
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = resolver_at(&dir, &up, &clock);
    r.define_stored("local/moves", &sig()).unwrap();
    let line = |day: &str, v: &str| {
        format!(
            r#"{{"cell": {{"fn": "local/moves", "args": {{"day": {{"type": "date", "value": "{day}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{CELLS_TX}", "asof": "{CELLS_TX}", "licence": "CC0-1.0", "summary": "A figure."}}"#
        )
    };
    let f =
        jsonl(&tmp, "moves.jsonl", &[&line("2026-01-01", "10"), &line("2026-01-02", "20"), &line("2026-01-03", "30")]);
    r.publish(&f).unwrap();
    clock.set(T);
    let key = tmp.path().join("namespace.key");
    std::fs::write(&key, format!("{}\n", hex(&[42u8; 32]))).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    Setup { up, tmp, clock, r, key, _dir: dir }
}

fn plan(t: &Setup, names: &[&str], export: Option<PathBuf>) -> RootPlan {
    RootPlan {
        namespace: NS.to_string(),
        key_path: t.key.clone(),
        names: names.iter().map(|n| n.to_string()).collect(),
        export,
    }
}

const BALANCE: &str =
    "if day <= 2026-01-01 then local.invalid/moves(day: day) else local.invalid/balance(day: day - 1 d) + local.invalid/moves(day: day)";

fn define_balance(t: &Setup) {
    let tests = json::parse(
        br#"[{"call":"local/balance(day: 2026-01-01)","expect":"10"},{"call":"local/balance(day: 2026-01-02)","expect":"30"},{"call":"local/balance(day: 2026-01-03)","expect":"60"},{"call":"local/balance(day: 2026-01-05)","expect":{"fault":"E_FORMULA_ABSENT"}},{"call":"local/balance(day: 2025-01-01)","expect":{"fault":"E_FORMULA_ABSENT"}}]"#,
    )
    .unwrap();
    t.r.define_formula_with_tests("local/balance", BALANCE, &sig(), &tests)
        .unwrap_or_else(|e| panic!("a formula that reads itself by its full name: {e:?}"));
}

/// A set with a self-reading formula and the stored function it reads roots (a dry run first), and the rooted function is a
/// formula.
#[test]
fn a_set_with_a_formula_that_reads_itself_roots() {
    let t = setup();
    define_balance(&t);
    let local = t.r.get("local/balance(day: 2026-01-03)").unwrap();
    assert_eq!(local.status, 200, "{}", String::from_utf8_lossy(&local.body));
    assert_eq!(s(&receipt(&local.body), "value"), "60");
    let rooted =
        t.r.root(&plan(&t, &["local/moves", "local/balance"], None))
            .unwrap_or_else(|e| panic!("a self-reading formula is not a cycle of the set: {e:?}"));
    let b = rooted.functions.iter().find(|f| f.to == format!("{NS}/balance")).expect("balance");
    assert_eq!(b.kind.to_string(), "formula");
    assert_ne!(b.to_hash, b.from_hash, "its body names the rooted functions");
}

/// The rooted body reads the rooted name, and after the import the figure is right: 60 on the 3rd, as here.
#[test]
fn the_rooted_body_reads_the_rooted_name_and_the_figure_is_right() {
    let t = setup();
    define_balance(&t);
    let export = t.tmp.path().join("export.json");
    t.r.root(&plan(&t, &["local/moves", "local/balance"], Some(export.clone()))).unwrap();
    let text = String::from_utf8(std::fs::read(&export).unwrap()).unwrap();
    assert!(text.contains(&format!("{NS}/balance(")), "the body reads the rooted name: {text}");
    assert!(!text.contains("local.invalid/balance("), "and not the local one");
    let bytes = std::fs::read(&export).unwrap();
    let c = ManualClock::new(T_IMPORT);
    let owned: Vec<String> = Vec::new();
    datumesh_http::bundle::import_signed(&*t.up.store, HOST, &owned, &*c, &bytes).unwrap();
    t.up.mesh.clear_memo();
    t.clock.set("2026-11-15T12:00:02.000000Z");
    let d = t.r.get(&format!("{NS}/balance(day: 2026-01-03)")).unwrap();
    assert_eq!(d.status, 200, "{}", String::from_utf8_lossy(&d.body));
    assert_eq!(s(&receipt(&d.body), "value"), "60");
    let first = t.r.get(&format!("{NS}/balance(day: 2026-01-01)")).unwrap();
    assert_eq!(s(&receipt(&first.body), "value"), "10");
}

fn tests_for(name: &str, expect: &str) -> Value {
    json::parse(
        format!(
            r#"[{{"call":"{name}(day: 2026-01-01)","expect":"10"}},{{"call":"{name}(day: 2026-01-03)","expect":"{expect}"}},{{"call":"{name}(day: 2026-01-05)","expect":{{"fault":"E_FORMULA_ABSENT"}}}},{{"call":"{name}(day: 2025-01-01)","expect":{{"fault":"E_FORMULA_ABSENT"}}}}]"#
        )
        .as_bytes(),
    )
    .unwrap()
}

/// Two formulas that read each other with the day changed on the way (the owner's C++ rule, 25 Dec): they root; the rooted
/// bodies name each other's ROOTED names, and after the import the figure is right: each step also reads its own day's move (a day with no move is
/// absent, so the case at 2026-01-05 is E_FORMULA_ABSENT, which the public tests rule wants): moves 10, 20, 30 give f1 10, 30, 61
/// and f2 10, 31, 61. (Corrected 25 Dec, tests unreleased: with the bodies before, the day always came down to 1 January, which
/// is recorded, so no call could make the other absent; and the balance set lacked the absent case of 5 January.)
#[test]
fn two_formulas_that_read_each_other_with_a_changed_day_root() {
    let t = setup();
    t.r.define_formula("local/f2", "local.invalid/moves(day: day)", &sig()).unwrap();
    t.clock.set("2026-11-15T12:00:01.000000Z");
    t.r.define_formula(
        "local/f1",
        "if day <= 2026-01-01 then local.invalid/moves(day: day) else local.invalid/f2(day: day - 1 d) + local.invalid/moves(day: day)",
        &sig(),
    )
    .unwrap();
    t.clock.set("2026-11-15T12:00:02.000000Z");
    t.r.define_formula_with_tests(
        "local/f2",
        "if day <= 2026-01-01 then local.invalid/moves(day: day) else local.invalid/f1(day: day - 1 d) + local.invalid/moves(day: day) + 1",
        &sig(),
        &tests_for("local/f2", "61"),
    )
    .unwrap_or_else(|e| panic!("two formulas that read each other with a changed day: {e:?}"));
    // f1 needs its tests for the import too: defined again, as it was, with them
    t.clock.set("2026-11-15T12:00:03.000000Z");
    t.r.define_formula_with_tests(
        "local/f1",
        "if day <= 2026-01-01 then local.invalid/moves(day: day) else local.invalid/f2(day: day - 1 d) + local.invalid/moves(day: day)",
        &sig(),
        &tests_for("local/f1", "61"),
    )
    .unwrap();
    let export = t.tmp.path().join("export.json");
    t.r.root(&plan(&t, &["local/moves", "local/f1", "local/f2"], Some(export.clone())))
        .unwrap_or_else(|e| panic!("a circle that changes the day is not refused: {e:?}"));
    let bytes = std::fs::read(&export).unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    assert!(text.contains(&format!("{NS}/f1(")) && text.contains(&format!("{NS}/f2(")), "{text}");
    assert!(!text.contains("local.invalid/f1(") && !text.contains("local.invalid/f2("), "no local name is left");
    // rooted at the clock of the last definition (12:00:03): imported after it
    let c = ManualClock::new("2026-11-15T12:00:10.000000Z");
    let owned: Vec<String> = Vec::new();
    datumesh_http::bundle::import_signed(&*t.up.store, HOST, &owned, &*c, &bytes).unwrap();
    t.up.mesh.clear_memo();
    t.clock.set("2026-11-15T12:00:11.000000Z");
    for f in ["f1", "f2"] {
        let d = t.r.get(&format!("{NS}/{f}(day: 2026-01-03)")).unwrap();
        assert_eq!(d.status, 200, "{f}: {}", String::from_utf8_lossy(&d.body));
        assert_eq!(s(&receipt(&d.body), "value"), "61", "{f}");
    }
}

/// Two formulas that read each other with NO argument changed stay refused: `f1` reads `f2(day: day)`, which reads `f1(day:
/// day)`. (Where define itself refuses the second reading, there is no such set, and the test has nothing to root.)
#[test]
fn two_formulas_that_read_each_other_unchanged_stay_refused() {
    let t = setup();
    t.r.define_formula("local/f1", "local.invalid/moves(day: day)", &sig()).unwrap();
    t.clock.set("2026-11-15T12:00:01.000000Z");
    t.r.define_formula("local/f2", "local.invalid/f1(day: day) + 1", &sig()).unwrap();
    t.clock.set("2026-11-15T12:00:02.000000Z");
    if t.r.define_formula("local/f1", "local.invalid/f2(day: day)", &sig()).is_err() {
        return;
    }
    let e = t.r.root(&plan(&t, &["local/moves", "local/f1", "local/f2"], None)).expect_err("a cycle is refused");
    assert!(format!("{e:?}").contains("cycle"), "{e:?}");
}
