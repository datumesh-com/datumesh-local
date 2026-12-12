//! Files publishing, the reader: F5.3, F5.4 and F5.5 (CONTRACT-files-publishing F3 "The reader", F4; SPEC.md 9.10).
//!
//! The folder `publish --to-folder` wrote (with a fixed `--key`) is served by a plain static file server on loopback
//! (`support/files_host.rs`: std only, files by path, the query string ignored, 404 otherwise), and the reader's home
//! maps `example.org` to it through `peers`, as the existing tests reach loopback hosts. The same publish lines are also
//! published by datumesh-http as the mesh of `example.org` with the same key (`files_mesh`), read by a second home.
//!
//! * F5.3: `datumesh get` of a cell, of a cell as of a past instant (the as-of rule of 9.10, D131), and of a slice (the
//!   members file and each member's versions file), and `datumesh calc` of a formula over the files' cells: each answer
//!   verified by section 10 with the key document alone; the output says "read from the files at https://example.org/";
//!   values and receipt hashes equal the mesh's.
//! * F5.4: resolution order (9.10 "Which document"): the mesh document first, the files document only after a 404 there;
//!   neither document is `E_MESH_DOC`; a mesh document that fails otherwise is `E_MESH_DOC` and the files document is not
//!   asked for; a files document that fails its checks is `E_FILES_DOC`. A client of spec-0.7.0 (core's `resolve_mesh`,
//!   which knows the mesh document only) gets `E_MESH_DOC` from the folder's host, never a wrong answer.
//! * F5.5: a tampered receipt on the host is refused (`E_SIGNATURE`, or the hash check's `E_FILES_DOC`); a receipt of
//!   another version under an entry's hash is refused. A removed version is NOT detected: the reader answers with the
//!   version before it. That is the documented limit (F2.7, 9.10: "a rewritten files host can hide a version but cannot
//!   forge one"), asserted here so that it stays stated.
//!
//! Written before the feature: today `publish --to-folder` is a usage error, so every test fails at the first run.

#![cfg(unix)]

mod common;
#[path = "support/files_check.rs"]
mod files_check;
#[path = "support/files_host.rs"]
mod files_host;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_check::*;
use files_host::*;

/// The `get` line's source text: the served origin, then the peers entry for the files host.
fn says(origin: &str) -> String {
    format!("read from the files at {origin}/ (peers entry for example.org")
}

struct World {
    dir: TempDir,
    folder: PathBuf,
    server: StaticServer,
    n: std::cell::Cell<usize>,
}

impl World {
    /// The folder of the first lines, signed with the fixed key, served on loopback.
    fn new(what: &str) -> World {
        let dir = TempDir::new(what);
        let home = publisher_home(dir.path());
        let key = dir.path().join("example.org.key");
        write_fixed_key(&key);
        let folder = dir.path().join("site");
        let lines = write_lines(dir.path(), "lines.jsonl", &first_lines());
        let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&lines]);
        assert_eq!(code, 0, "publish --to-folder\nstdout: {out}\nstderr: {err}");
        let server = StaticServer::start(&folder);
        World { dir, folder, server, n: std::cell::Cell::new(0) }
    }

    /// A fresh reader's home on the static server (nothing held).
    fn reader(&self) -> PathBuf {
        self.n.set(self.n.get() + 1);
        reader_home(self.dir.path(), &format!("files-reader-{}", self.n.get()), &self.server.origin())
    }

    fn keys(&self) -> datumesh_core::Keys {
        keys_of(FILES_HOST, &std::fs::read(self.folder.join(".well-known/datumesh.json")).unwrap())
    }

    fn receipt_file(&self, hash: &str) -> PathBuf {
        self.folder.join(format!("receipts/{hash}.json"))
    }

    /// The versions file of the cell of `call`'s receipt, by the cell id of the mesh's answer.
    fn versions_path(&self, cell_id: &str) -> PathBuf {
        self.folder.join(format!("versions/{cell_id}.json"))
    }

    /// What the as-of rule (D131) picks from the folder's versions file of `cell_id`.
    fn picked(&self, cell_id: &str, asof: Option<&str>) -> Picked {
        let page = std::fs::read(self.versions_path(cell_id)).unwrap();
        let receipt_of = |h: &str| std::fs::read(self.receipt_file(h)).ok();
        pick(&[page], cell_id, FILES_HOST, asof, &receipt_of, &self.keys()).unwrap()
    }
}

/// The comparison: the same lines on the mesh of example.org, and a home reading it.
struct MeshSide {
    _mesh: FilesMesh,
    home: PathBuf,
}

fn mesh_side(w: &World) -> MeshSide {
    let mesh = files_mesh(&first_lines());
    let home = reader_home(w.dir.path(), "mesh-reader", &mesh.origin);
    MeshSide { _mesh: mesh, home }
}

fn get(home: &Path, request: &str) -> (i32, String, String) {
    dm(home, &["get", request])
}

/// A `get` that answers `ok` from the files: the envelope, its receipt (verified with the key document alone) and hash.
fn get_ok_from_files(w: &World, home: &Path, request: &str) -> (Value, String) {
    let (code, out, err) = get(home, request);
    assert_eq!(code, 0, "{request}\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    assert_eq!(st(&env, "outcome"), "ok", "{out}");
    assert!(err.contains(&says(&w.server.origin())), "the output names the source: {err}");
    assert!(err.contains("as published"), "and says the files are as published: {err}");
    let (bytes, hash) = receipt_of(&env);
    assert_eq!(verify_signed(&bytes, &w.keys()).unwrap_or_else(|e| panic!("{request}: {e}")), hash);
    (env, hash)
}

fn get_ok_from_mesh(home: &Path, request: &str) -> (Value, String) {
    let (code, out, err) = get(home, request);
    assert_eq!(code, 0, "the mesh: {request}\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    let (_, hash) = receipt_of(&env);
    (env, hash)
}

fn value_of(env: &Value) -> String {
    jcs(env.get("receipt").unwrap().get("value").unwrap())
}

fn cell_id_of(env: &Value) -> String {
    datumesh_core::Cell::from_value(env.get("receipt").unwrap().get("cell").unwrap()).unwrap().id()
}

// ---------------------------------------------------------------------------------------------------------------------
// F5.3

#[test]
fn get_of_a_cell_reads_the_files_verifies_and_equals_the_mesh() {
    let w = World::new("files-read-cell");
    let m = mesh_side(&w);
    for request in
        [rate_call("EUR", "USD", &day(3)), rate_call("EUR", "USD", &day(0)), rate_call("EUR", "GBP", &day(24))]
    {
        let (fenv, fhash) = get_ok_from_files(&w, &w.reader(), &request);
        let (menv, mhash) = get_ok_from_mesh(&m.home, &request);
        assert_eq!(fhash, mhash, "{request}: the same receipt as the mesh's");
        assert_eq!(value_of(&fenv), value_of(&menv), "{request}: the same value");
        // With no asof, the latest in the files: for the cell with three versions, the third.
        let latest = w.picked(&cell_id_of(&fenv), None);
        assert_eq!(latest.picked.as_deref(), Some(fhash.as_str()), "{request}: the latest in the files");
    }
    // The paths asked for are the documents and files of 9.10, never a mesh endpoint.
    for p in w.server.paths() {
        assert!(!p.starts_with("/cell") && !p.starts_with("/slice"), "a files host has no query endpoint: {p}");
    }
}

#[test]
fn get_of_a_cell_as_of_a_past_instant_takes_the_version_of_the_asof_rule() {
    let w = World::new("files-read-asof");
    let m = mesh_side(&w);
    let usd0 = rate_call("EUR", "USD", &day(0));
    // Between the second and third versions: the second, as the mesh answers.
    let request = format!("{usd0}?asof=2026-10-07T00:00:00.000000Z");
    let (fenv, fhash) = get_ok_from_files(&w, &w.reader(), &request);
    let (menv, mhash) = get_ok_from_mesh(&m.home, &request);
    assert_eq!((fhash.as_str(), value_of(&fenv)), (mhash.as_str(), value_of(&menv)), "{request}");
    assert_eq!(st(fenv.get("receipt").unwrap(), "tx"), USD1_V2);
    // At the third version's tx exactly: the third.
    let request = format!("{usd0}?asof={USD1_V3}");
    let (_, fhash) = get_ok_from_files(&w, &w.reader(), &request);
    assert_eq!(fhash, get_ok_from_mesh(&m.home, &request).1, "{request}");
    // Before the first version: no value as of then, not_covered (exit 3), as the mesh says.
    let request = format!("{usd0}?asof=2026-10-01T12:00:00.000000Z");
    let (code, out, err) = get(&w.reader(), &request);
    assert_eq!(code, 3, "{request}: not covered\nstdout: {out}\nstderr: {err}");
    assert_eq!(st(&envelope(&out), "outcome"), "not_covered", "{out}");
    let (mcode, mout, _) = get(&m.home, &request);
    assert_eq!((mcode, st(&envelope(&mout), "outcome")), (3, "not_covered".to_string()));
    // D131: an entry whose tx is at or before the asof but whose own asof is later states nothing about it yet: the
    // version before it is taken (rate(EUR, GBP, day 1): tx 2026-10-03T16:00, asof 2026-10-06; asked as of 2026-10-04).
    let gbp1 = rate_call("EUR", "GBP", &day(1));
    let request = format!("{gbp1}?asof=2026-10-04T00:00:00.000000Z");
    let (fenv, fhash) = get_ok_from_files(&w, &w.reader(), &request);
    let want = w.picked(&cell_id_of(&fenv), Some("2026-10-04T00:00:00.000000Z"));
    assert_eq!(want.picked.as_deref(), Some(fhash.as_str()));
    assert_eq!(
        st(fenv.get("receipt").unwrap(), "tx"),
        first_tx(&day(1)),
        "the first version, not the one at {GBP2_TX}"
    );
}

/// The members of a slice answer: (call, value, receipt hash) of each.
fn slice_members(out: &str) -> BTreeSet<(String, String, String)> {
    let env = envelope(out);
    assert_eq!(st(&env, "outcome"), "slice", "{out}");
    let Some(Value::Array(ms)) = env.get("members") else { panic!("members in {out}") };
    ms.iter().map(|m| (st(m, "call"), jcs(m.get("value").unwrap()), st(m, "receipt_hash"))).collect()
}

#[test]
fn get_of_a_slice_reads_the_members_file_and_equals_the_mesh() {
    let w = World::new("files-read-slice");
    let m = mesh_side(&w);
    let slice = format!(r#"{RATE}(base: "EUR", quote: "USD", date: *)"#);
    for (request, count) in [(slice.clone(), 25), (format!("{slice}?asof=2026-10-10T00:00:00.000000Z"), 9)] {
        let (code, out, err) = get(&w.reader(), &request);
        assert_eq!(code, 0, "{request}\nstdout: {out}\nstderr: {err}");
        assert!(err.contains(&says(&w.server.origin())), "{err}");
        let files = slice_members(&out);
        assert_eq!(files.len(), count, "{request}: a member is dropped when it has no version as of then");
        let (mcode, mout, merr) = get(&m.home, &request);
        assert_eq!(mcode, 0, "{merr}");
        assert_eq!(files, slice_members(&mout), "{request}: the mesh's members, values and receipts");
        for (call, _, hash) in &files {
            let bytes =
                std::fs::read(w.receipt_file(hash)).unwrap_or_else(|_| panic!("{call}: {hash} is in the folder"));
            assert_eq!(verify_signed(&bytes, &w.keys()).unwrap(), *hash);
        }
    }
    assert!(w.server.paths().iter().any(|p| p == "/members/example.org/fx/rate.json"), "the members file is read");
}

/// The value and the lineage's receipt hashes of a calc answer.
fn calc_answer(out: &str) -> (String, BTreeSet<String>) {
    let v = json::parse(out.lines().next().unwrap().as_bytes()).unwrap_or_else(|e| panic!("{e}: {out}"));
    let Some(Value::Array(lineage)) = v.get("lineage") else { panic!("lineage in {out}") };
    (jcs(v.get("value").unwrap()), lineage.iter().map(|l| st(l, "receipt")).collect())
}

#[test]
fn calc_of_a_formula_over_the_files_cells_equals_the_mesh() {
    let w = World::new("files-read-calc");
    let m = mesh_side(&w);
    let formula = format!("{} + {}", rate_call("EUR", "USD", &day(3)), rate_call("EUR", "USD", &day(4)));
    let usd0 = format!("{} * 2", rate_call("EUR", "USD", &day(0)));
    for args in [
        vec!["calc", formula.as_str()],
        vec!["calc", usd0.as_str(), "--asof", "2026-10-07T00:00:00.000000Z"],
        vec!["calc", usd0.as_str()],
    ] {
        let (code, out, err) = dm(&w.reader(), &args);
        assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
        // Like get, calc names the origin it read and the peers entry (part D, owner approved 12 Dec).
        let said = format!("{}, as published)", says(&w.server.origin()));
        assert!(format!("{out}{err}").contains(&said), "{args:?}: the output names the source: {out}{err}");
        let (fvalue, flineage) = calc_answer(&out);
        let (mcode, mout, merr) = dm(&m.home, &args);
        assert_eq!(mcode, 0, "{merr}");
        let (mvalue, mlineage) = calc_answer(&mout);
        assert_eq!((fvalue, &flineage), (mvalue, &mlineage), "{args:?}: the mesh's value and inputs");
        for hash in &flineage {
            let bytes = std::fs::read(w.receipt_file(hash)).unwrap();
            assert_eq!(verify_signed(&bytes, &w.keys()).unwrap(), *hash, "{args:?}: an input verifies");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// F5.4

const MESH_DOC: &str = "/.well-known/datumesh-mesh.json";
const FILES_DOC: &str = "/.well-known/datumesh-files.json";

#[test]
fn the_mesh_document_is_asked_for_first_and_the_files_document_after_its_404() {
    let w = World::new("files-read-order");
    w.server.clear_log();
    get_ok_from_files(&w, &w.reader(), &rate_call("EUR", "USD", &day(3)));
    let paths = w.server.paths();
    let at = |p: &str| paths.iter().position(|x| x == p).unwrap_or_else(|| panic!("{p} is asked for: {paths:?}"));
    assert!(at(MESH_DOC) < at(FILES_DOC), "the mesh document first, then the files document: {paths:?}");
    at("/.well-known/datumesh.json");
}

fn assert_refused_with(code: i32, out: &str, err: &str, wanted: &[&str]) {
    assert_ne!(code, 0, "refused\nstdout: {out}\nstderr: {err}");
    let all = format!("{out}\n{err}");
    assert!(wanted.iter().any(|c| all.contains(c)), "says {wanted:?}: {all}");
    assert!(!all.contains(r#""outcome":"ok""#), "never an answer: {all}");
}

#[test]
fn a_host_with_neither_document_is_e_mesh_doc() {
    let w = World::new("files-read-neither");
    w.server.answer(FILES_DOC, 404, b"not found\n");
    let (code, out, err) = get(&w.reader(), &rate_call("EUR", "USD", &day(3)));
    assert_refused_with(code, &out, &err, &["E_MESH_DOC"]);
    assert!(w.server.paths().iter().any(|p| p == FILES_DOC), "the files document was asked for after the 404");
}

#[test]
fn a_mesh_document_failing_otherwise_is_e_mesh_doc_and_the_files_document_is_not_asked_for() {
    let w = World::new("files-read-mesh-500");
    w.server.answer(MESH_DOC, 500, b"{\"error\":\"down\"}");
    w.server.clear_log();
    let (code, out, err) = get(&w.reader(), &rate_call("EUR", "USD", &day(3)));
    assert_refused_with(code, &out, &err, &["E_MESH_DOC"]);
    assert!(
        !w.server.paths().iter().any(|p| p == FILES_DOC),
        "only a 404 turns to the files document: {:?}",
        w.server.paths()
    );
}

#[test]
fn a_files_document_failing_its_checks_is_e_files_doc() {
    let w = World::new("files-read-bad-doc");
    let doc = std::fs::read_to_string(w.folder.join(".well-known/datumesh-files.json")).unwrap();
    let other = doc
        .replace("\"host\":\"example.org\"", "\"host\":\"example.net\"")
        .replace("\"host\": \"example.org\"", "\"host\": \"example.net\"");
    assert_ne!(other, doc, "the document names its host");
    w.server.answer(FILES_DOC, 200, other.as_bytes());
    let (code, out, err) = get(&w.reader(), &rate_call("EUR", "USD", &day(3)));
    assert_refused_with(code, &out, &err, &["E_FILES_DOC"]);
}

#[test]
fn a_client_of_spec_0_7_0_gets_e_mesh_doc_from_the_folders_host_never_a_wrong_answer() {
    let w = World::new("files-read-070");
    // What the static host answers, asked as a spec-0.7.0 client asks: the key document, then the mesh document only.
    let keydoc = std::fs::read(w.folder.join(".well-known/datumesh.json")).unwrap();
    assert!(!w.folder.join(".well-known/datumesh-mesh.json").exists(), "a files folder has no mesh document");
    let got = datumesh_core::resolve_mesh(
        FILES_HOST,
        datumesh_core::Retrieval::Response { status: 200, body: Some(&keydoc) },
        datumesh_core::Retrieval::Response { status: 404, body: None },
    );
    let Err(e) = got else { panic!("no mesh") };
    assert_eq!(e.code().as_str(), "E_MESH_DOC");
}

// ---------------------------------------------------------------------------------------------------------------------
// F5.5

/// The cell id and versions of `rate(EUR, USD, day 0)` (three versions), from the mesh-free folder.
fn usd0_versions(w: &World) -> (String, Vec<Version>) {
    let (env, _) = get_ok_from_files(w, &w.reader(), &rate_call("EUR", "USD", &day(0)));
    let id = cell_id_of(&env);
    let (versions, _) = check_versions_page(&std::fs::read(w.versions_path(&id)).unwrap(), &id, FILES_HOST).unwrap();
    assert_eq!(versions.len(), 3);
    (id, versions)
}

#[test]
fn a_tampered_receipt_on_the_host_is_refused() {
    let w = World::new("files-read-tampered");
    let (_id, versions) = usd0_versions(&w);
    let path = w.receipt_file(&versions[2].receipt);
    let Value::Object(mut m) = json::parse(&std::fs::read(&path).unwrap()).unwrap() else { panic!() };
    for (k, v) in m.iter_mut() {
        if k == "value" {
            *v = Value::String("9.99".into());
        }
    }
    std::fs::write(&path, Value::Object(m).to_jcs()).unwrap();
    let (code, out, err) = get(&w.reader(), &rate_call("EUR", "USD", &day(0)));
    assert_refused_with(code, &out, &err, &["E_SIGNATURE", "E_FILES_DOC"]);
    assert!(!out.contains("9.99"), "the tampered value is never shown: {out}");
}

#[test]
fn a_receipt_of_another_version_under_an_entrys_hash_is_refused() {
    let w = World::new("files-read-swapped");
    let (_id, versions) = usd0_versions(&w);
    // The latest entry's file holds the first version's receipt: signed by the host, but not the entry's.
    let first = std::fs::read(w.receipt_file(&versions[0].receipt)).unwrap();
    std::fs::write(w.receipt_file(&versions[2].receipt), first).unwrap();
    let (code, out, err) = get(&w.reader(), &rate_call("EUR", "USD", &day(0)));
    assert_refused_with(code, &out, &err, &["E_FILES_DOC"]);
}

#[test]
fn a_removed_version_is_not_detected_the_documented_limit() {
    let w = World::new("files-read-removed");
    let (id, versions) = usd0_versions(&w);
    // The host drops the latest entry from the versions file (the receipt stays). A reader cannot see a file's history
    // (F2.7, 9.10): it answers with the version before, which verifies. Hiding is possible; forging is not.
    let path = w.versions_path(&id);
    let text = std::fs::read_to_string(&path).unwrap();
    let Value::Object(mut doc) = json::parse(text.as_bytes()).unwrap() else { panic!() };
    for (k, v) in doc.iter_mut() {
        if k == "versions" {
            if let Value::Array(a) = v {
                a.pop();
            }
        }
    }
    std::fs::write(&path, Value::Object(doc).to_jcs()).unwrap();
    let (_env, hash) = get_ok_from_files(&w, &w.reader(), &rate_call("EUR", "USD", &day(0)));
    assert_eq!(hash, versions[1].receipt, "the version before the removed one, undetected (the documented limit)");
}
