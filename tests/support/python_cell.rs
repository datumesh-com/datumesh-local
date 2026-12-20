//! The fixture of `python_cell_read_071*.rs` (0.7.1 item 8): the published cells of two Python functions, built at run
//! time, so that a build WITHOUT the cargo feature `python` (which cannot define or run a Python function) can still be
//! given what a Python-capable publisher publishes.
//!
//! What is real and what is made by hand. The descriptors are the JSON a Python publisher writes (`lang: python`,
//! `code.sandbox_checksum`, the source in `code.body`), hashed as the spec says (SHA-256 of their JCS form). The
//! receipts are signed with the fixed key of `files_host` (host `example.org`), which is what a publisher's receipts
//! are; their VALUES were not produced by the sandbox (a feature-off build cannot run it), they are fixed numbers. That
//! does not matter to what is tested: a reader that cannot recompute never looks at how a value was made.
//!
//! * `SRC` is a stored function with one cell (`customer: "C1"` = 10), published by the ordinary `publish --to-folder`.
//! * `LEAF` is a Python function with no inputs, one cell (`C1` = 42): a receipt with no `inputs` (a leaf).
//! * `TOT` is a Python function reading `SRC`, one cell (`C1` = 52): a computed receipt whose `inputs` hold the
//!   receipt of `SRC`'s cell (the lineage the folder carries, as route 2 writes it).
//!
//! The folder files written by hand (descriptors/, bindings/, receipts/, versions/) follow 9.10 and are what
//! `publish --to-folder` writes for a stored function (compared on a real folder); the folder's `members/` and
//! `catalog.json` do not list the Python functions (a reader of one cell does not use them).

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use datumesh_core::json::{self, Value};
use datumesh_core::{sha256_hex, Args, Cell, Receipt, ReceiptBuilder, Scalar, Type};

use crate::common::receipt_bytes;
use crate::files_host::*;

pub const SRC: &str = "example.org/src";
pub const LEAF: &str = "example.org/pyleaf";
pub const TOT: &str = "example.org/pytot";
pub const SANDBOX: &str = "sha256:8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c";
pub const SIG: &str = r#"{"args": {"customer": {"type": "string", "valid": false}}, "order": ["customer"], "returns": {"type": "number", "unit": "1"}}"#;
pub const T_SRC: &str = "2026-10-01T16:00:00.000000Z";
pub const T_PY: &str = "2026-10-02T16:00:00.000000Z";
pub const ISSUED: &str = "2026-10-03T00:00:00.000000Z";
pub const LEAF_BODY: &str =
    "from decimal import Decimal\n\n\ndef f():\n    return [{\"customer\": \"C1\", \"value\": Decimal(42)}]\n";
pub const TOT_BODY: &str = "import datumesh\nfrom decimal import Decimal\n\n\ndef f():\n    s = datumesh.read(\"example.org/src\", customer=\"C1\")\n    return [{\"customer\": \"C1\", \"value\": s + Decimal(42)}]\n";

pub fn call(name: &str, customer: &str) -> String {
    format!(r#"{name}(customer: "{customer}")"#)
}

/// A Python function's descriptor (JCS bytes) and its hash.
pub struct PyFn {
    pub name: String,
    pub descriptor: Vec<u8>,
    pub hash: String,
}

pub fn py_fn(name: &str, body: &str, inputs: &[&str]) -> PyFn {
    let inputs: Vec<String> = inputs.iter().map(|i| q(i)).collect();
    let text = format!(
        r#"{{"code": {{"body": {}, "lang": "python", "sandbox_checksum": "{SANDBOX}"}}, "inputs": [{}], "signature": {SIG}}}"#,
        q(body),
        inputs.join(", ")
    );
    let descriptor = json::parse(text.as_bytes()).unwrap().to_jcs();
    let hash = sha256_hex(&descriptor);
    PyFn { name: name.to_string(), descriptor, hash }
}

/// One signed cell of a Python function.
pub struct PyCell {
    pub cell: Cell,
    pub receipt: Receipt,
    pub bytes: Vec<u8>,
}

impl PyCell {
    pub fn hash(&self) -> &str {
        self.receipt.hash()
    }
}

pub fn py_cell(f: &PyFn, customer: &str, value: &str, inputs: &[String]) -> PyCell {
    let (ns, fn_name) = f.name.split_once('/').unwrap();
    let cell = Cell::from_value(
        &json::parse(
            format!(
                r#"{{"args": {{"customer": {{"type": "string", "value": "{customer}"}}}}, "fn": {}, "fn_hash": "{}", "ns": {}}}"#,
                q(fn_name),
                f.hash,
                q(ns)
            )
            .as_bytes(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut inputs = inputs.to_vec();
    inputs.sort();
    let receipt = ReceiptBuilder::new()
        .cell(cell.clone())
        .value(Scalar::from_lexical(Type::Number, value).unwrap())
        .valid(Args::new())
        .asof(T_PY)
        .tx(T_PY)
        .issued(ISSUED)
        .publisher(ns)
        .signer_host(ns)
        .inputs(inputs)
        .licence("CC-BY-4.0")
        .summary("A cell of a Python function (test data).")
        .sign(&fixed_key())
        .unwrap();
    let bytes = receipt_bytes(&receipt);
    PyCell { cell, receipt, bytes }
}

/// The folder as the tests have it.
pub struct PyFolder {
    pub folder: PathBuf,
    pub src_receipt: String,
    pub src_hash: String,
    pub leaf: (PyFn, PyCell),
    pub tot: (PyFn, PyCell),
}

/// `SRC` and its cell, published with the ordinary `publish --to-folder` and the fixed key (under `dir`, a folder `site`),
/// then the two Python functions written in by hand.
pub fn build_folder(dir: &Path) -> PyFolder {
    let home = publisher_home(dir);
    let key = dir.join("example.org.key");
    write_fixed_key(&key);
    let folder = dir.join("site");
    let lines = vec![
        function_line(SRC, SIG),
        cell_line(SRC, r#"{"customer": {"type": "string", "value": "C1"}}"#, &number("10"), T_SRC, T_SRC),
    ];
    let lines = write_lines(dir, "src-lines.jsonl", &lines);
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&lines]);
    assert_eq!(code, 0, "publish --to-folder\nstdout: {out}\nstderr: {err}");

    // The stored function's binding and its one cell's receipt, as the folder has them.
    let b = json::parse(&std::fs::read(folder.join("bindings/example.org/src.json")).unwrap()).unwrap();
    let src_hash = match b.get("bindings") {
        Some(Value::Array(a)) => st(&a[0], "fn_hash"),
        other => panic!("bindings: {other:?}"),
    };
    let mut versions: Vec<PathBuf> =
        std::fs::read_dir(folder.join("versions")).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(versions.len(), 1, "one cell in the folder so far");
    let v = json::parse(&std::fs::read(versions.pop().unwrap()).unwrap()).unwrap();
    let src_receipt = match v.get("versions") {
        Some(Value::Array(a)) => st(&a[0], "receipt"),
        other => panic!("versions: {other:?}"),
    };

    let leaf_fn = py_fn(LEAF, LEAF_BODY, &[]);
    let leaf_cell = py_cell(&leaf_fn, "C1", "42", &[]);
    let tot_fn = py_fn(TOT, TOT_BODY, &[SRC]);
    let tot_cell = py_cell(&tot_fn, "C1", "52", std::slice::from_ref(&src_receipt));
    let f = PyFolder { folder, src_receipt, src_hash, leaf: (leaf_fn, leaf_cell), tot: (tot_fn, tot_cell) };
    for (func, cell) in [&f.leaf, &f.tot] {
        f.write(func, cell);
    }
    f
}

impl PyFolder {
    /// A Python function's descriptor, binding, receipt and versions file into the folder (9.10).
    fn write(&self, f: &PyFn, c: &PyCell) {
        let put = |rel: String, bytes: &[u8]| {
            let path = self.folder.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        put(format!("descriptors/{}.json", f.hash), &f.descriptor);
        let binding =
            format!(r#"{{"bindings": [{{"fn_hash": "{}", "since": "{BOUND}"}}], "name": {}}}"#, f.hash, q(&f.name));
        put(format!("bindings/{}.json", f.name), &json::parse(binding.as_bytes()).unwrap().to_jcs());
        put(format!("receipts/{}.json", c.hash()), &c.bytes);
        let versions = format!(
            r#"{{"cell": {}, "versions": [{{"asof": "{T_PY}", "receipt": "{}", "tx": "{T_PY}"}}]}}"#,
            jcs(&c.cell.to_value()),
            c.hash()
        );
        put(format!("versions/{}.json", c.cell.id()), &json::parse(versions.as_bytes()).unwrap().to_jcs());
    }

    pub fn descriptor_file(&self, f: &PyFn) -> PathBuf {
        self.folder.join(format!("descriptors/{}.json", f.hash))
    }
}
