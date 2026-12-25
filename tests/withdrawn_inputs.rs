//! `{"withdrawn": "<reason>"}` in a test's `inputs` (the mesh's form and checks; written 25 Dec, tests unreleased, source not
//! compiled when written): `local/fact(n)` = `if n <= 1 then 1 else n * local.invalid/fact(n: n - 1)`.
//! (a) with tests for n = 1, n = 3 (6), a negative n and `{"call":"local/fact(n: 3)","inputs":{"local/fact(n: 2)":
//!     {"withdrawn":"no earlier step"}},"expect":{"fault":"E_FORMULA_ABSENT"}}` it defines, roots and imports; the rooted fact(3)
//!     is 6; the input's call in the bundle names the rooted function.
//! (b) `define` refuses what the mesh refuses: an empty reason, one over 1,024 bytes, one with a control character, a reason
//!     that is no string, a second member beside `withdrawn`; and `withdrawn` on a slice.
//! (c) the public check (the mesh's, at import): with the withdrawn test `fact` is complete; without it the import is refused
//!     with `E_TESTS_MISSING` listing absent(fact); the balance of `rooting_self_read.rs` with its 5 January test is complete.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::{Resolver, RootPlan};

const T: &str = "2026-11-15T12:00:00.000000Z";
const NS: &str = "mesh-test.datumesh.com/scratch_1_8b";
const FACT_SIG: &str = r#"{"args": {"n": {"type": "number", "unit": "1", "valid": false}}, "order": ["n"], "returns": {"type": "number", "unit": "1"}}"#;
const FACT: &str = "if n <= 1 then 1 else n * local.invalid/fact(n: n - 1)";

fn sig() -> Value {
    json::parse(FACT_SIG.as_bytes()).unwrap()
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
    let dir = TempDir::new("withdrawn-inputs");
    let tmp = TempDir::new("withdrawn-inputs-tmp");
    let clock = ManualClock::new(T);
    let r = resolver_at(&dir, &up, &clock);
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

fn tests(extra: &str) -> Value {
    json::parse(
        format!(
            r#"[{{"call":"local/fact(n: 1)","expect":"1"}},{{"call":"local/fact(n: 3)","expect":"6"}},{{"call":"local/fact(n: -2)","expect":"1"}}{extra}]"#
        )
        .as_bytes(),
    )
    .unwrap()
}

const WITHDRAWN_TEST: &str = r#",{"call":"local/fact(n: 3)","inputs":{"local/fact(n: 2)":{"withdrawn":"no earlier step"}},"expect":{"fault":"E_FORMULA_ABSENT"}}"#;

// (a) -------------------------------------------------------------------------------------------------------------------------

#[test]
fn a_test_with_a_withdrawn_input_defines_roots_and_imports() {
    let t = setup();
    t.r.define_formula_with_tests("local/fact", FACT, &sig(), &tests(WITHDRAWN_TEST))
        .unwrap_or_else(|e| panic!("a withdrawn input in a test: {e:?}"));
    let export = t.tmp.path().join("export.json");
    t.r.root(&plan(&t, &["local/fact"], Some(export.clone()))).unwrap_or_else(|e| panic!("{e:?}"));
    let bytes = std::fs::read(&export).unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    assert!(text.contains(&format!("{NS}/fact(n: 2)")), "the input's call names the rooted function: {text}");
    assert!(!text.contains("local.invalid/fact(n: 2)"), "{text}");
    assert!(text.contains("no earlier step"), "the reason travels with it: {text}");
    let c = ManualClock::new("2026-11-15T12:00:10.000000Z");
    let owned: Vec<String> = Vec::new();
    datumesh_http::bundle::import_signed(&*t.up.store, HOST, &owned, &*c, &bytes)
        .unwrap_or_else(|e| panic!("the mesh imports it: {e:?}"));
    t.up.mesh.clear_memo();
    t.clock.set("2026-11-15T12:00:11.000000Z");
    let d = t.r.get(&format!("{NS}/fact(n: 3)")).unwrap();
    assert_eq!(d.status, 200, "{}", String::from_utf8_lossy(&d.body));
    assert_eq!(s(&receipt(&d.body), "value"), "6");
}

/// A plain value for the function's own cell as an input, at its first definition: `{"local/fact(n: 2)": "2"}`.
#[test]
fn a_plain_value_for_the_functions_own_cell_is_an_input_at_first_definition() {
    let t = setup();
    let extra = r#",{"call":"local/fact(n: 3)","inputs":{"local/fact(n: 2)":"2"},"expect":"6"}"#;
    t.r.define_formula_with_tests("local/fact", FACT, &sig(), &tests(extra))
        .unwrap_or_else(|e| panic!("a plain value as the input of the function's own cell: {e:?}"));
}

// (b) -------------------------------------------------------------------------------------------------------------------------

fn refused(withdrawn_input: &str, text: &str) {
    let t = setup();
    let extra = format!(
        r#",{{"call":"local/fact(n: 3)","inputs":{{"local/fact(n: 2)":{withdrawn_input}}},"expect":{{"fault":"E_FORMULA_ABSENT"}}}}"#
    );
    let e = t.r.define_formula_with_tests("local/fact", FACT, &sig(), &tests(&extra)).expect_err(withdrawn_input);
    assert!(format!("{e:?}").contains(text), "{withdrawn_input}: {e:?}");
}

#[test]
fn define_refuses_what_the_mesh_refuses() {
    let shape = "withdrawn is a non-empty string of at most 1024 bytes without control characters";
    refused(r#"{"withdrawn":""}"#, shape);
    refused(&format!(r#"{{"withdrawn":"{}"}}"#, "x".repeat(1025)), shape);
    refused(r#"{"withdrawn":"a\u0001b"}"#, shape);
    refused(r#"{"withdrawn":5}"#, shape);
    refused(r#"{"withdrawn":"reason","value":"1"}"#, "a withdrawn input has the member withdrawn and no other");
}

/// `withdrawn` on a slice input is refused too.
#[test]
fn a_withdrawn_slice_input_is_refused() {
    let t = setup();
    let extra = r#",{"call":"local/fact(n: 3)","inputs":{"local/fact(n: *)":{"withdrawn":"gone"}},"expect":{"fault":"E_FORMULA_ABSENT"}}"#;
    let e = t.r.define_formula_with_tests("local/fact", FACT, &sig(), &tests(extra)).expect_err("a slice");
    assert!(!format!("{e:?}").is_empty());
}

// (c) -------------------------------------------------------------------------------------------------------------------------

/// The mesh's public check at import: without the withdrawn test `absent(fact)` is listed, E_TESTS_MISSING.
#[test]
fn without_the_withdrawn_test_the_import_lists_absent() {
    let t = setup();
    t.r.define_formula_with_tests("local/fact", FACT, &sig(), &tests("")).unwrap();
    let export = t.tmp.path().join("export.json");
    t.r.root(&plan(&t, &["local/fact"], Some(export.clone()))).unwrap();
    let bytes = std::fs::read(&export).unwrap();
    let c = ManualClock::new("2026-11-15T12:00:10.000000Z");
    let owned: Vec<String> = Vec::new();
    let e = datumesh_http::bundle::import_signed(&*t.up.store, HOST, &owned, &*c, &bytes).expect_err("tests missing");
    let text = format!("{e:?}");
    assert!(text.contains("E_TESTS_MISSING") && text.contains("absent(") && text.contains("fact"), "{text}");
}
