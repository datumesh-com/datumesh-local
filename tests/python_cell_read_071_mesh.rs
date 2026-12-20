//! datumesh-local 0.7.1, item 8, the mesh peer (the test writer's, written before the code). The files peer is
//! `python_cell_read_071.rs`; the fixture is `support/python_cell.rs`.
//!
//! A mesh (datumesh-http on loopback, the comparison mesh of the files tests: `files_mesh`) holds a Python function's
//! cell: its descriptor, binding, receipt and version. A mesh is a datumesh-store; a mesh that holds a Python function
//! got its descriptor by `Store::put_descriptor_hashed` (store 0.8.2: the hash checked on the JCS form, no schema
//! parse; `put_descriptor` refuses `lang: python` in a build without core's `python` feature, as the files tests pin).
//! A reader without the feature reads that cell with `get`: `import_descriptor` (fetch.rs:651) fetches the descriptor
//! by hash and stores it by the same method.
//!
//! ANOTHER CHANGE THIS NEEDS (found while writing it): the reader fetches the descriptor with datumesh-http 0.7.0's
//! `Client::descriptor` (client.rs:475), which parses it with `FunctionDescriptor::from_json` and so refuses `lang:
//! python` in a build without core's `python` feature, before local's `import_descriptor` stores anything (checked: with
//! the store method in place, `prefetch example.org/pyleaf` still says `E_SCHEMA at $.code.lang: this build does not take
//! Python functions`). The mesh peer therefore needs datumesh-http's client to check the hash on the JCS form too (or
//! local to fetch the bytes without `Client::descriptor`); the plan names only local and the store. The same parse is in
//! `Client::slice_from` (client.rs:636, the descriptor of a slice call), not touched by this file's cell read.
//!
//! This file needs the new store method to COMPILE (it fills the mesh's store with it): before the store change it does
//! not compile, which is the right reason; local builds against store 0.8.1 from crates.io until the store is released,
//! and with a temporary `[patch.crates-io]` path to the store worktree until then.
//!
//! The test: the cell is read from the mesh (`ok`, the stored value, the receipt by hash), a second read offline answers
//! from the reader's store, and the leaf receipt verifies at `signed`. The wrong-hash refusal is pinned for the files
//! peer (`files_import_descriptor` and `import_descriptor` share the check, and a mesh built on the real store cannot be
//! made to serve a descriptor under another hash); the store's own refusal is also asserted in this file's setup.

#![cfg(all(unix, not(feature = "python")))]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/python_cell.rs"]
mod python_cell;

use common::TempDir;
use datumesh_core::json::{self, Value};
use datumesh_core::Resolver;
use datumesh_store::Store;
use files_host::*;
use python_cell::*;

/// A mesh of `example.org` that holds `SRC` (stored, one function line) and the Python function `LEAF` with its cell
/// `C1` = 42, the cell's receipt signed with the fixed key, and a reader's home on it.
struct World {
    dir: TempDir,
    mesh: FilesMesh,
    leaf: (PyFn, PyCell),
}

fn world(what: &str) -> World {
    let dir = TempDir::new(what);
    let mesh = files_mesh(&[function_line(SRC, SIG)]);
    let f = py_fn(LEAF, LEAF_BODY, &[]);
    let c = py_cell(&f, "C1", "42", &[]);
    let s = &mesh.store;
    // A wrong hash is refused by the store: nothing of the tampered descriptor can be held.
    assert!(s.put_descriptor_hashed(&f.descriptor, &"0".repeat(64)).is_err());
    assert!(s.descriptor(&"0".repeat(64)).is_none());
    assert_eq!(s.put_descriptor_hashed(&f.descriptor, &f.hash).unwrap(), f.hash);
    s.bind_name(LEAF, &f.hash, BOUND).unwrap();
    let h = s.put_receipt(&c.bytes).unwrap();
    assert_eq!(h, c.hash());
    s.put_version(&c.cell.id(), T_PY, &h).unwrap();
    World { dir, mesh, leaf: (f, c) }
}

fn reader(w: &World) -> std::path::PathBuf {
    reader_home(w.dir.path(), "mesh-reader", &w.mesh.origin)
}

#[test]
fn python_cell_read_mesh_peer_feature_off() {
    let w = world("py-read-mesh");
    let home = reader(&w);
    let (code, out, err) = dm(&home, &["get", &call(LEAF, "C1")]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(!out.contains("panicked") && !err.contains("panicked"), "{out}{err}");
    let env = envelope(&out);
    assert_eq!(st(&env, "outcome"), "ok", "{out}");
    assert_eq!(st(env.get("receipt").unwrap(), "value"), "42");
    let (bytes, hash) = receipt_of(&env);
    assert_eq!(hash, w.leaf.1.hash());
    assert_eq!(bytes, w.leaf.1.bytes);

    // The reader holds it: a second read offline answers from its store.
    let (code, out, err) = dm(&home, &["--offline", "get", &call(LEAF, "C1")]);
    assert_eq!(code, 0, "{out}{err}");
    let again = envelope(&out);
    assert_eq!(st(&again, "outcome"), "ok", "{out}");
    assert_eq!(receipt_of(&again).1, hash);

    // The receipt of a leaf cell verifies at `signed` (the other file pins the same for a folder).
    let file = w.dir.path().join("leaf.json");
    std::fs::write(&file, &bytes).unwrap();
    let (code, out, err) = dm(&home, &["verify", &file.to_string_lossy()]);
    let v = json::parse(out.lines().next().unwrap_or_default().as_bytes()).unwrap_or(Value::Null);
    assert_eq!((code, v.get("level").and_then(Value::as_str)), (0, Some("signed")), "{out}{err}");
}
