//! A cold `get` over a files peer that reads two different slices of one remote table through two local callees
//! (datumesh-local 0.6.2; reproduced on CLI 0.6.1). Written before the code.
//!
//! A 4-row table `example.org/w(p, k, f)` is published with `import-table --to-folder` and served over HTTP/1.1. A
//! fresh home with `peers add` and `allow add` defines `local/n(p, g) = count(example.org/w(p: p, k: *, f: g))` and
//! `local/d(p) = local/n(p: p, g: "a") - local/n(p: p, g: "b")`. On 0.6.1 a cold `get 'local/d(p: "A")'` gives
//! `E_EVAL_UNAVAILABLE` with no detail; after one `get 'local/n(p: "A", g: "a")'` the same `get` gives 2. The same slice
//! twice and two counts in one body work cold. The controls pin that; the first test is the fault.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::path::PathBuf;

use common::TempDir;
use datumesh_core::json::Value;
use files_host::*;
use table_import::{import, import_report, path_str};

const W: &str = "example.org/w";
const N_SIG: &str = r#"{"args":{"p":{"type":"string","valid":false},"g":{"type":"string","valid":false}},"order":["p","g"],"returns":{"type":"number","unit":"count"}}"#;
const P_SIG: &str =
    r#"{"args":{"p":{"type":"string","valid":false}},"order":["p"],"returns":{"type":"number","unit":"count"}}"#;

struct World {
    dir: TempDir,
    server: StaticServer,
}

impl World {
    fn new(what: &str) -> World {
        let dir = TempDir::new(what);
        let csv_path = dir.path().join("w.csv");
        std::fs::write(&csv_path, "p,k,f,v\nA,1,a,1\nA,2,a,2\nA,3,b,3\nA,4,a,4\n").unwrap();
        let key = dir.path().join("example.org.key");
        write_fixed_key(&key);
        let site = dir.path().join("site");
        let args: Vec<String> = [
            "--own",
            "--licence",
            "CC0-1.0",
            "--summary",
            "test table",
            "--function",
            W,
            "--key",
            "p=p:string",
            "--key",
            "k=k:integer",
            "--key",
            "f=f:string",
            "--value",
            "v:number",
            "--unit",
            "1",
            "--signing-key",
            &path_str(&key),
            "--to-folder",
            &path_str(&site),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (code, out, err) = import(&publisher_home(dir.path()), &path_str(&csv_path), &args);
        assert_eq!(code, 0, "import-table --to-folder\nstdout: {out}\nstderr: {err}");
        assert_eq!(import_report(&out).get("written").and_then(Value::as_str), Some("4"));
        let server = StaticServer::start(&site);
        World { dir, server }
    }

    /// A fresh home with the peer, the allowlist entry, the licence, and `local/n`.
    fn reader(&self, name: &str) -> PathBuf {
        let home = self.dir.path().join(name);
        datumesh_local::Config::in_dir(&home).unwrap();
        for args in [
            vec!["peers", "add", FILES_HOST, &self.server.origin()],
            vec!["allow", "add", FILES_HOST],
            vec!["licence", "accept", "CC0-1.0"],
        ] {
            let (code, out, err) = dm(&home, &args);
            assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
        }
        self.define(&home, "local/n", N_SIG, "count(example.org/w(p: p, k: *, f: g))");
        home
    }

    fn define(&self, home: &std::path::Path, name: &str, sig: &str, formula: &str) {
        let (code, out, err) = dm(home, &["define", name, "--signature", sig, "--formula", formula]);
        assert_eq!(code, 0, "define {name}\nstdout: {out}\nstderr: {err}");
    }
}

/// Checks that a `get` is ok with the value `want`, and returns the number of entries in its receipt's inputs.
fn ok_with(home: &std::path::Path, call: &str, want: i64) -> usize {
    let (code, out, err) = dm(home, &["get", call]);
    assert_eq!(code, 0, "get {call}\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    assert_eq!(env.get("outcome").and_then(Value::as_str), Some("ok"), "{out}{err}");
    let receipt = env.get("receipt").unwrap_or_else(|| panic!("a receipt: {out}"));
    let shown = receipt.get("value").and_then(Value::as_str).unwrap_or_else(|| panic!("a value: {out}"));
    assert_eq!(shown, want.to_string(), "the value: {out}");
    match receipt.get("inputs") {
        Some(Value::Array(a)) => a.len(),
        _ => panic!("inputs in the receipt: {out}"),
    }
}

const D: &str = r#"local/n(p: p, g: "a") - local/n(p: p, g: "b")"#;

#[test]
fn a_cold_get_over_two_slices_of_one_remote_table_through_two_callees_is_ok() {
    let w = World::new("cold-two-slices");
    let home = w.reader("reader");
    w.define(&home, "local/d", P_SIG, D);
    let inputs = ok_with(&home, r#"local/d(p: "A")"#, 2);
    assert_eq!(inputs, 2, "two inputs (the two counts)");
}

#[test]
fn control_a_the_same_get_after_a_warm_up_get_of_the_callee_is_ok() {
    let w = World::new("cold-two-slices-warm");
    let home = w.reader("reader");
    w.define(&home, "local/d", P_SIG, D);
    ok_with(&home, r#"local/n(p: "A", g: "a")"#, 3);
    let inputs = ok_with(&home, r#"local/d(p: "A")"#, 2);
    assert_eq!(inputs, 2, "two inputs (the two counts)");
}

#[test]
fn control_b_the_same_slice_twice_through_two_callees_is_ok_cold() {
    let w = World::new("cold-same-slice");
    let home = w.reader("reader");
    w.define(&home, "local/e", P_SIG, r#"local/n(p: p, g: "a") - local/n(p: p, g: "a")"#);
    ok_with(&home, r#"local/e(p: "A")"#, 0);
}

#[test]
fn control_c_two_counts_in_one_body_are_ok_cold() {
    let w = World::new("cold-two-counts");
    let home = w.reader("reader");
    w.define(
        &home,
        "local/c",
        P_SIG,
        r#"count(example.org/w(p: p, k: *, f: "a")) - count(example.org/w(p: p, k: *, f: "b"))"#,
    );
    ok_with(&home, r#"local/c(p: "A")"#, 2);
}
