//! datumesh-local 0.7.1, item 8 (the test writer's, written before the code): a default build (no cargo feature
//! `python`) can read a Python function's published cell, from a files host (this file) and from a mesh
//! (`python_cell_read_071_mesh.rs`). PLAN-071-python-cell-read.md, with the decisions of 20 Dec.
//!
//! Today a reader without the feature cannot read such a cell at all: core 0.4.1 refuses `lang: python` in every parse of
//! a descriptor, `files_import_descriptor` calls `function_hash` (a parse) and then `put_descriptor` (a parse), so the
//! name is never bound and `get` fails with `E_FILES_DOC ... this build does not take Python functions`.
//!
//! What must hold afterwards (feature OFF; the fixture is `support/python_cell.rs`: two Python functions' signed
//! cells, built by hand, since a feature-off build cannot run one):
//! * `get` of the cell answers `ok` with the stored value, the receipt verified by the folder's key document, and the
//!   descriptor kept by the hash check on its JCS form (no schema parse).
//! * `verify` of a leaf receipt (no `inputs`) is at level `signed`; of a computed one (with `inputs`), also `signed`:
//!   the recompute needs the descriptor parsed, which this build cannot do, so it says what it did not do and never
//!   claims `recomputed`.
//! * A descriptor whose bytes do not hash to the name's `fn_hash` is `E_FILES_DOC`, and says so (the hash mismatch),
//!   not that the build refuses Python.
//! * `define` of a Python descriptor, `define --python` and `run` are still refused; a cell the folder does not hold
//!   is not computed; `describe` of the imported function does not crash.
//! * A second read, offline, answers from the store.
//!
//! What these tests do and do not do today (build without the feature, before the change): the first, second, third,
//! fourth, seventh and eighth fail (the cell cannot be read). The wrong-hash test fails (the message is the refusal's, not
//! the mismatch's). The define/run test passes (it pins what must not change).

#![cfg(all(unix, not(feature = "python")))]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/python_cell.rs"]
mod python_cell;

use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::*;
use python_cell::*;

struct World {
    dir: TempDir,
    f: PyFolder,
    server: StaticServer,
    n: std::cell::Cell<usize>,
}

impl World {
    fn new(what: &str) -> World {
        let dir = TempDir::new(what);
        let f = build_folder(dir.path());
        let server = StaticServer::start(&f.folder);
        World { dir, f, server, n: std::cell::Cell::new(0) }
    }

    /// A fresh reader's home on the static server (nothing held). Its allowlist is `example.org` only.
    fn reader(&self) -> PathBuf {
        self.n.set(self.n.get() + 1);
        reader_home(self.dir.path(), &format!("reader-{}", self.n.get()), &self.server.origin())
    }
}

fn get(home: &Path, call: &str) -> (i32, String, String) {
    dm(home, &["get", call])
}

fn all(out: &str, err: &str) -> String {
    format!("{out}{err}")
}

/// `get` that must answer `ok`: the envelope.
fn get_ok(home: &Path, call: &str) -> (Value, String) {
    let (code, out, err) = get(home, call);
    assert_eq!(code, 0, "{call}\nstdout: {out}\nstderr: {err}");
    assert!(!out.contains("panicked") && !err.contains("panicked"), "{out}{err}");
    let env = envelope(&out);
    assert_eq!(st(&env, "outcome"), "ok", "{out}");
    (env, err)
}

fn value_of(env: &Value) -> String {
    st(env.get("receipt").unwrap(), "value")
}

/// `verify` of a receipt written to a file: the exit status and the JSON line.
fn verify(home: &Path, dir: &Path, name: &str, bytes: &[u8]) -> (i32, Value, String) {
    let file = dir.join(name);
    std::fs::write(&file, bytes).unwrap();
    let (code, out, err) = dm(home, &["verify", &file.to_string_lossy()]);
    assert!(!out.contains("panicked") && !err.contains("panicked"), "{out}{err}");
    let v = json::parse(out.lines().next().unwrap_or_else(|| panic!("a JSON line: {out:?} {err:?}")).as_bytes())
        .unwrap_or_else(|e| panic!("{e}: {out}"));
    (code, v, format!("{out}{err}"))
}

#[test]
fn python_cell_read_files_peer_feature_off() {
    let w = World::new("py-read-files");
    let home = w.reader();
    let (env, err) = get_ok(&home, &call(LEAF, "C1"));
    assert_eq!(value_of(&env), "42", "the stored value");
    assert_eq!(st(env.get("receipt").unwrap(), "type"), "number");
    let (bytes, hash) = receipt_of(&env);
    assert_eq!(hash, w.f.leaf.1.hash(), "the receipt the folder holds");
    assert_eq!(bytes, w.f.leaf.1.bytes, "byte for byte");
    assert!(err.contains("read from the files at"), "the output names the source: {err}");
    // The computed one too.
    let (env, _) = get_ok(&home, &call(TOT, "C1"));
    assert_eq!(value_of(&env), "52");
    assert_eq!(receipt_of(&env).1, w.f.tot.1.hash());
    // The folder was read by the documents of 9.10 only (a files host has no query endpoint).
    for p in w.server.paths() {
        assert!(!p.starts_with("/cell") && !p.starts_with("/slice"), "{p}");
    }
    // The descriptor was asked for by its hash.
    assert!(w.server.paths().contains(&format!("/descriptors/{}.json", w.f.leaf.0.hash)), "{:?}", w.server.paths());
}

#[test]
fn python_receipt_signed_level_feature_off() {
    let w = World::new("py-read-signed");
    let home = w.reader();
    // The reader holds the folder's key document once it has read from the host.
    get_ok(&home, &call(LEAF, "C1"));
    let (code, v, text) = verify(&home, w.dir.path(), "leaf.json", &w.f.leaf.1.bytes);
    assert_eq!(code, 0, "{text}");
    assert_eq!(v.get("ok"), Some(&Value::Bool(true)), "{text}");
    assert_eq!(st(&v, "level"), "signed", "a leaf receipt is checked by its signature: {text}");
    assert_eq!(st(&v, "hash"), w.f.leaf.1.hash(), "{text}");
    // The envelope `get` wrote verifies the same way.
    let (code, out, err) = get(&home, &call(LEAF, "C1"));
    assert_eq!(code, 0, "{out}{err}");
    let (code, v, text) = verify(&home, w.dir.path(), "envelope.json", out.lines().next().unwrap().as_bytes());
    assert_eq!((code, st(&v, "level")), (0, "signed".to_string()), "{text}");
}

#[test]
fn python_computed_receipt_reports_signed_not_recomputed() {
    let w = World::new("py-read-computed");
    let home = w.reader();
    get_ok(&home, &call(TOT, "C1"));
    let (code, v, text) = verify(&home, w.dir.path(), "tot.json", &w.f.tot.1.bytes);
    assert_ne!(st(&v, "level"), "recomputed", "this build cannot run Python, so it never says it recomputed: {text}");
    // The recompute is unavailable, not failed: the receipt is reported at `signed` (plan, point 3), not refused.
    assert_eq!(code, 0, "{text}");
    assert_eq!(v.get("ok"), Some(&Value::Bool(true)), "{text}");
    assert_eq!(st(&v, "level"), "signed", "{text}");
    assert_eq!(st(&v, "hash"), w.f.tot.1.hash(), "{text}");
    // The stored input it names is the folder's receipt of SRC's cell, which does recompute-free verify too.
    let inputs = match json::parse(&w.f.tot.1.bytes).unwrap().get("inputs") {
        Some(Value::Array(a)) => a.iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>(),
        other => panic!("inputs: {other:?}"),
    };
    assert_eq!(inputs, vec![w.f.src_receipt.clone()]);
}

#[test]
fn python_import_wrong_hash_refused() {
    let w = World::new("py-read-wronghash");
    // The descriptor file of LEAF under its hash holds another Python function's descriptor (its body changed by a
    // character): the bytes do not hash to the name.
    let other = py_fn(LEAF, &LEAF_BODY.replace("42", "43"), &[]);
    assert_ne!(other.hash, w.f.leaf.0.hash);
    std::fs::write(w.f.descriptor_file(&w.f.leaf.0), &other.descriptor).unwrap();
    let home = w.reader();
    let (code, out, err) = get(&home, &call(LEAF, "C1"));
    let text = all(&out, &err);
    assert_ne!(code, 0, "{text}");
    assert!(text.contains("E_FILES_DOC"), "{text}");
    assert!(text.contains(&other.hash), "it says the descriptor is another one (the hash it has): {text}");
    assert!(!text.contains("does not take Python functions"), "a mismatch is not the build's refusal: {text}");
    assert!(!text.contains("panicked"), "{text}");
    // Nothing was imported: the name is not bound and the function not held.
    let (code, _, _) = dm(&home, &["describe", LEAF]);
    assert_ne!(code, 0, "nothing was bound");
    let (code, _, _) = get(&home, &call(LEAF, "C1"));
    assert_ne!(code, 0);

    // Bytes that are not JSON at all: the same refusal, not a crash.
    std::fs::write(w.f.descriptor_file(&w.f.leaf.0), b"not json").unwrap();
    let (code, out, err) = get(&w.reader(), &call(LEAF, "C1"));
    let text = all(&out, &err);
    assert_ne!(code, 0, "{text}");
    assert!(text.contains("E_FILES_DOC"), "{text}");
    assert!(!text.contains("panicked"), "{text}");
}

#[test]
fn python_define_and_run_still_refused_feature_off() {
    let w = World::new("py-read-refused");
    let home = w.reader();
    // After the read, so that the refusals are of a reader that holds a Python function.
    let after_read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| get(&home, &call(LEAF, "C1"))));
    assert!(after_read.is_ok(), "get does not panic");

    // define of a descriptor with lang python: E_SCHEMA, nothing bound (as python_p1_nofeature.rs pins for a fresh home).
    let (code, _, _) = dm(&home, &["define", "local/f", "--stored", "--signature", SIG]);
    assert_eq!(code, 0);
    let text = std::str::from_utf8(&w.f.leaf.0.descriptor)
        .unwrap()
        .replace("\"inputs\":[]", "\"inputs\":[\"local.invalid/f\"]");
    let file = w.dir.path().join("mine.json");
    std::fs::write(&file, text).unwrap();
    let (code, out, err) = dm(&home, &["define", "local/mine", "--descriptor", &file.to_string_lossy()]);
    let text = all(&out, &err);
    assert_ne!(code, 0, "{text}");
    assert!(text.contains("E_SCHEMA") && text.contains("this build does not take Python functions"), "{text}");
    let (code, _, _) = dm(&home, &["describe", "local/mine"]);
    assert_ne!(code, 0, "nothing was bound");

    // define --python names the cargo feature.
    let script = w.dir.path().join("s.py");
    std::fs::write(&script, LEAF_BODY).unwrap();
    let (code, out, err) = dm(
        &home,
        &["define", "local/py", "--python", &script.to_string_lossy(), "--signature", SIG, "--input", "local/f"],
    );
    let text = all(&out, &err).to_lowercase();
    assert_ne!(code, 0, "{text}");
    assert!(text.contains("python") && text.contains("feature"), "{text}");

    // run of a Python function (the imported one, or any) is refused: no runtime.
    for name in [LEAF, "local/py", "local/f"] {
        let (code, out, err) = dm(&home, &["run", name]);
        let text = all(&out, &err).to_lowercase();
        assert_ne!(code, 0, "{name}: {text}");
        assert!(text.contains("python") && text.contains("feature"), "{name}: {text}");
        assert!(!text.contains("panicked"), "{text}");
    }
}

#[test]
fn python_cell_the_folder_does_not_hold_is_not_computed() {
    let w = World::new("py-read-notheld");
    let home = w.reader();
    get_ok(&home, &call(LEAF, "C1"));
    // The function is held now, bound, with a descriptor this build cannot run: a cell the folder lacks is not
    // evaluated (it is `not_covered`, or an error), never an `ok` and never a panic.
    let (code, out, err) = get(&home, &call(LEAF, "C2"));
    let text = all(&out, &err);
    assert!(!text.contains("panicked"), "{text}");
    let ok = out
        .lines()
        .next()
        .and_then(|l| json::parse(l.as_bytes()).ok())
        .is_some_and(|e| e.get("outcome").and_then(Value::as_str) == Some("ok"));
    assert!(!ok, "no value for a cell nobody published: {text}");
    assert_ne!(code, 0, "{text}");
}

#[test]
fn python_descriptor_not_parsed_by_describe() {
    let w = World::new("py-read-describe");
    let home = w.reader();
    get_ok(&home, &call(LEAF, "C1"));
    // describe of the imported function neither panics nor claims what it cannot know. It answers (a function this
    // build holds), or says plainly that it cannot show a Python function; both say the name.
    let (code, out, err) = dm(&home, &["describe", LEAF]);
    let text = all(&out, &err);
    assert!(!text.contains("panicked"), "{text}");
    assert!(text.contains(LEAF) || text.contains("pyleaf"), "{text}");
    assert!(code == 0 || text.to_lowercase().contains("python"), "an error that says why: {text}");
    // And the explain of the cell does not crash either.
    let (_, out, err) = dm(&home, &["explain", &call(LEAF, "C1")]);
    assert!(!out.contains("panicked") && !err.contains("panicked"), "{out}{err}");
}

#[test]
fn python_cell_read_a_second_time_offline_answers_from_the_store() {
    let w = World::new("py-read-offline");
    let home = w.reader();
    let (first, _) = get_ok(&home, &call(LEAF, "C1"));
    let before = w.server.paths().len();
    let (code, out, err) = dm(&home, &["--offline", "get", &call(LEAF, "C1")]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("panicked") && !err.contains("panicked"), "{out}{err}");
    let again = envelope(&out);
    assert_eq!(st(&again, "outcome"), "ok", "{out}");
    assert_eq!(value_of(&again), value_of(&first));
    assert_eq!(receipt_of(&again).1, receipt_of(&first).1);
    assert_eq!(w.server.paths().len(), before, "nothing was asked of the host");
}
