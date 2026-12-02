//! The checks the files-publishing tests apply (`support/files_check.rs`) against the spec's own vectors (SPEC.md 9.10,
//! spec-0.7.1, copied to `tests/data/spec-0.7.1/vectors`, see its `SOURCE.txt`): every valid vector passes with the
//! result it states, every invalid one fails with its code. This keeps the tests' reimplementation of `tools/files.py`
//! honest; it passes before the feature exists, since it tests the tests' checker, not the command.
//!
//! Also the one mesh vector of 9.10, `invalid/mesh-files-host-only`: a host that serves a files document and no mesh
//! document, resolved by a client that knows the mesh document only (core 0.3.14's `resolve_mesh`, the client of
//! spec-0.7.0), is `E_MESH_DOC`, never a wrong answer.

#[path = "support/files_check.rs"]
mod files_check;

use std::path::{Path, PathBuf};

use datumesh_core::json::{self, Value};
use files_check::*;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/spec-0.7.1/vectors")
}

/// Every vector of `kind`: the valid ones in `vectors/<kind>/`, the invalid ones in `vectors/invalid/` with that kind.
fn vectors(kind: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir().join(kind)).unwrap().map(|e| e.unwrap().path()).collect();
    paths.extend(std::fs::read_dir(dir().join("invalid")).unwrap().map(|e| e.unwrap().path()));
    paths.sort();
    for p in paths {
        let v = json::parse(&std::fs::read(&p).unwrap()).unwrap();
        if v.get("kind").and_then(Value::as_str) == Some(kind) {
            out.push(v);
        }
    }
    assert!(!out.is_empty(), "no vectors of kind {kind}");
    out
}

fn st<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} in {}", st(v, "id")))
}

fn input(v: &Value) -> Vec<u8> {
    st(v, "input").as_bytes().to_vec()
}

fn valid(v: &Value) -> bool {
    matches!(v.get("valid"), Some(Value::Bool(true)))
}

/// Checks one vector's outcome: a valid vector gives `Ok`, an invalid one fails with its `error`.
fn expect<T: std::fmt::Debug>(v: &Value, got: Checked<T>) -> Option<T> {
    let id = st(v, "id");
    match (valid(v), got) {
        (true, Ok(t)) => Some(t),
        (true, Err(e)) => panic!("{id}: valid, refused with {e}"),
        (false, Ok(t)) => panic!("{id}: invalid ({}), accepted: {t:?}", st(v, "error")),
        (false, Err(e)) => {
            assert_eq!(e.code, st(v, "error"), "{id}: {e}");
            None
        }
    }
}

#[test]
fn files_documents() {
    for v in vectors("files") {
        let env = v.get("env").unwrap();
        let got = resolve_files(
            st(&v, "host"),
            &Retrieved::from_env(env.get("keys")),
            &Retrieved::from_env(env.get("files")),
        );
        if let Some(files) = expect(&v, got) {
            let want: Vec<(String, String)> = v
                .get("files")
                .and_then(Value::as_object)
                .unwrap()
                .iter()
                .map(|(k, x)| (k.clone(), x.as_str().unwrap().to_string()))
                .collect();
            let mut want = want;
            want.sort();
            assert_eq!(files, want, "{}: the known members, unknown ones dropped", st(&v, "id"));
        }
    }
}

#[test]
fn bindings_files() {
    for v in vectors("files-bindings") {
        let asof = v.get("asof").and_then(Value::as_str).unwrap_or("9999-12-31T23:59:59.999999Z");
        let got = check_bindings(&input(&v), st(&v, "name"), asof);
        if let Some(binding) = expect(&v, got) {
            match v.get("binding") {
                Some(Value::Null) => assert_eq!(binding, None, "{}", st(&v, "id")),
                Some(b) => {
                    let binding = binding.unwrap_or_else(|| panic!("{}: a binding", st(&v, "id")));
                    assert_eq!(Some(binding.hash.as_str()), b.get(&binding.kind).and_then(Value::as_str));
                    assert_eq!(Some(binding.since.as_str()), b.get("since").and_then(Value::as_str));
                    assert_eq!(binding.until.as_deref(), b.get("until").and_then(Value::as_str));
                }
                None => {}
            }
        }
    }
}

#[test]
fn versions_files() {
    for v in vectors("files-versions") {
        expect(&v, check_versions_page(&input(&v), st(&v, "cell_id"), st(&v, "host")));
    }
}

#[test]
fn members_files() {
    for v in vectors("files-members") {
        expect(&v, check_members_page(&input(&v), st(&v, "name"), st(&v, "host")));
    }
}

#[test]
fn catalogues() {
    for v in vectors("catalog") {
        expect(&v, check_catalog(&input(&v), st(&v, "host")));
    }
}

#[test]
fn asof_picks() {
    for v in vectors("asof-pick") {
        let host = st(&v, "host");
        let keydoc = v.get("keys").and_then(|k| k.get(host)).unwrap();
        let keydoc = Retrieved::from_env(Some(keydoc)).body.unwrap();
        let keys = keys_of(host, &keydoc);
        let pages: Vec<Vec<u8>> = match v.get("pages") {
            Some(Value::Array(p)) => p.iter().map(|x| x.as_str().unwrap().as_bytes().to_vec()).collect(),
            _ => panic!("pages"),
        };
        let receipts = v.get("receipts").cloned().unwrap_or(Value::Object(vec![]));
        let receipt_of =
            |h: &str| -> Option<Vec<u8>> { receipts.get(h).and_then(Value::as_str).map(|t| t.as_bytes().to_vec()) };
        let asof = v.get("asof").and_then(Value::as_str);
        if let Some(p) = expect(&v, pick(&pages, st(&v, "cell_id"), host, asof, &receipt_of, &keys)) {
            assert_eq!(p.outcome, st(&v, "outcome"), "{}", st(&v, "id"));
            assert_eq!(p.picked.as_deref(), v.get("picked").and_then(Value::as_str), "{}", st(&v, "id"));
        }
    }
}

#[test]
fn a_client_of_spec_0_7_0_gets_e_mesh_doc_from_a_files_host() {
    let v = json::parse(&std::fs::read(dir().join("invalid/mesh-files-host-only.json")).unwrap()).unwrap();
    let env = v.get("env").unwrap();
    let keys = Retrieved::from_env(env.get("keys"));
    let mesh = Retrieved::from_env(env.get("mesh"));
    assert_eq!(mesh.status, Some(404));
    let got = datumesh_core::resolve_mesh(
        st(&v, "host"),
        datumesh_core::Retrieval::Response { status: 200, body: keys.body.as_deref() },
        datumesh_core::Retrieval::Response { status: 404, body: None },
    );
    let Err(e) = got else { panic!("E_MESH_DOC, not a mesh") };
    assert_eq!(e.code().as_str(), st(&v, "error"));
}
