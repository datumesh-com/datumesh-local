//! Python functions, stage P1: a build without the cargo feature `python` (see python_p1.rs for the names). It runs only
//! when the feature is off (the default build): the mesh has no Python runtime, so a descriptor with
//! `lang: python` (defined from a descriptor, as it would arrive from elsewhere) is refused at define with
//! `E_SCHEMA at $.code.lang: this build does not take Python functions` (core 0.4.1), nothing is bound, and
//! `define --python` is refused with a message that says the build has no Python runtime and names the feature.

#![cfg(all(unix, not(feature = "python")))]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use common::TempDir;
use datumesh_core::json;
use files_host::{dm, jcs, publisher_home, q};

const SIG: &str = r#"{"args": {"customer": {"type": "string", "valid": false}}, "order": ["customer"], "returns": {"type": "number", "unit": "1"}}"#;
const BODY: &str =
    "from decimal import Decimal\n\n\ndef f():\n    return [{\"customer\": \"C1\", \"value\": Decimal(1)}]\n";
const RUNTIME: &str = "sha256:8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c";

#[test]
fn a_python_descriptor_is_refused_without_the_feature() {
    let dir = TempDir::new("py-nofeature-get");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["define", "local/f", "--stored", "--signature", SIG]);
    assert_eq!(code, 0, "{out}{err}");
    let sig = json::parse(SIG.as_bytes()).unwrap();
    let descriptor = format!(
        r#"{{"code": {{"body": {}, "lang": "python", "sandbox_checksum": "{RUNTIME}"}}, "inputs": ["local.invalid/f"], "signature": {}}}"#,
        q(BODY),
        jcs(&sig)
    );
    let file = dir.path().join("totals.json");
    std::fs::write(&file, descriptor).unwrap();
    let (code, out, err) = dm(&home, &["define", "local/totals", "--descriptor", &file.to_string_lossy()]);
    assert_ne!(code, 0, "core refuses a python descriptor at define: {out}{err}");
    let all = format!("{out}{err}");
    assert!(all.contains("E_SCHEMA"), "{all}");
    assert!(all.contains("this build does not take Python functions"), "{all}");
    assert!(!all.contains("panicked"), "{all}");
    // Nothing was bound.
    let (code, _, _) = dm(&home, &["describe", "local/totals"]);
    assert_ne!(code, 0, "nothing was defined");
    let (code, out, err) = dm(&home, &["get", r#"local/totals(customer: "C1")"#]);
    assert_ne!(code, 0, "{out}{err}");
    assert!(!out.contains("panicked") && !err.contains("panicked"));
}

#[test]
fn define_python_is_refused_without_the_feature_with_a_clear_message() {
    let dir = TempDir::new("py-nofeature-define");
    let home = publisher_home(dir.path());
    let (code, _, err) = dm(&home, &["define", "local/f", "--stored", "--signature", SIG]);
    assert_eq!(code, 0, "{err}");
    let script = dir.path().join("s.py");
    std::fs::write(&script, BODY).unwrap();
    let (code, out, err) = dm(
        &home,
        &["define", "local/totals", "--python", &script.to_string_lossy(), "--signature", SIG, "--input", "local/f"],
    );
    assert_ne!(code, 0, "{out}{err}");
    let all = format!("{out}{err}").to_lowercase();
    assert!(all.contains("python") && all.contains("feature"), "says this build has no Python runtime: {all}");
    assert!(!all.contains("panicked"), "{all}");
    // Nothing was bound.
    let (code, _, _) = dm(&home, &["describe", "local/totals"]);
    assert_ne!(code, 0, "nothing was defined");
}
