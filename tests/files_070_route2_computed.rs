//! Route 2, part (a) (datumesh-local 0.7.0; ADDENDUM-python-files-and-route2.md section 3): computed cells (formulas and
//! slice sums) published to a folder under a named host. Written before the code.
//!
//! The names the owner approved on 13 Dec: the folders `manifest/` (a slice manifest at
//! `manifest/<slice id>/<members hash>`, no extension) and `blobs/` (not part of this job). The outputs are chosen with
//! no new flag: every held cell of the functions the publish lines name goes. The seam assumed here: a formula's held
//! outputs are the calls over the arguments its callees' stored cells have (`dbl(x: u)` for each `n(x: u)`; `s(p: a)`
//! for each `p` of `t`), computed under the named host's key, so `computed_by` is `example.org#<key id>`.
//!
//! What the folder carries for a computed output: the formula's descriptor and binding, the computed receipt (with its
//! versions file and a members file, as for a stored function), every input receipt down to the stored cells, and a
//! manifest for each slice input. `check-folder` resolves each `inputs` entry in the folder and verifies it, and checks
//! the descriptor's hash against `cell.fn_hash`.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use datumesh_core::{Cell, Manifest};
use files_host::*;

const N: &str = "example.org/n";
const DBL: &str = "example.org/dbl";
const INC: &str = "example.org/inc";
const T: &str = "example.org/t";
const S: &str = "example.org/s";

const X_SIG: &str = r#"{"args": {"x": {"type": "string", "valid": false}}, "order": ["x"], "returns": {"type": "number", "unit": "1"}}"#;
const T_SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}, "p": {"type": "string", "valid": false}}, "order": ["p", "k"], "returns": {"type": "number", "unit": "1"}}"#;
const S_SIG: &str = r#"{"args": {"p": {"type": "string", "valid": false}}, "order": ["p"], "returns": {"type": "number", "unit": "1"}}"#;

fn x_args(x: &str) -> String {
    format!(r#"{{"x": {{"type": "string", "value": "{x}"}}}}"#)
}

fn t_args(p: &str, k: &str) -> String {
    format!(r#"{{"k": {{"type": "string", "value": "{k}"}}, "p": {{"type": "string", "value": "{p}"}}}}"#)
}

fn formula_line(name: &str, source: &str, sig: &str) -> String {
    format!(r#"{{"bound": "{BOUND}", "formula": {}, "signature": {sig}, "source": {}}}"#, q(name), q(source))
}

/// A chain: `n` (stored: u = 10, v = 20), `dbl = n * 2`, `inc = dbl + 1`.
fn chain_lines() -> Vec<String> {
    let tx = first_tx(&day(0));
    vec![
        function_line(N, X_SIG),
        cell_line(N, &x_args("u"), &number("10"), &tx, &tx),
        cell_line(N, &x_args("v"), &number("20"), &tx, &tx),
        formula_line(DBL, "example.org/n(x: x) * 2", X_SIG),
        formula_line(INC, "example.org/dbl(x: x) + 1", X_SIG),
    ]
}

/// A table `t(p, k)` (a: 1, 2, 3; b: 10, 20, 30) and `s(p) = sum(t(p: p, k: *))`.
fn slice_lines() -> Vec<String> {
    let tx = first_tx(&day(0));
    let mut lines = vec![function_line(T, T_SIG)];
    for (p, vals) in [("a", [1, 2, 3]), ("b", [10, 20, 30])] {
        for (i, v) in vals.iter().enumerate() {
            lines.push(cell_line(T, &t_args(p, &format!("{}", i + 1)), &number(&v.to_string()), &tx, &tx));
        }
    }
    lines.push(formula_line(S, "sum(example.org/t(p: p, k: *))", S_SIG));
    lines
}

struct Published {
    dir: TempDir,
    folder: PathBuf,
    stderr: String,
}

fn publish(what: &str, lines: &[String]) -> Published {
    let dir = TempDir::new(what);
    let home = publisher_home(dir.path());
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let folder = dir.path().join("site");
    let file = write_lines(dir.path(), "lines.jsonl", lines);
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&file]);
    assert_eq!(code, 0, "publish --to-folder with computed functions (route 2)\nstdout: {out}\nstderr: {err}");
    Published { dir, folder, stderr: err }
}

fn check(dir: &Path, folder: &Path) -> (i32, String, String) {
    let home = dir.join("checker-home");
    datumesh_local::Config::in_dir(&home).unwrap();
    dm(&home, &["check-folder", &folder.to_string_lossy()])
}

/// Every receipt of the folder: (path, parsed receipt).
fn receipts(folder: &Path) -> BTreeMap<String, Value> {
    snapshot(folder)
        .into_iter()
        .filter(|(p, _)| p.starts_with("receipts/"))
        .map(|(p, b)| (p, json::parse(&b).unwrap()))
        .collect()
}

/// The receipts of the cells of function `name` (the receipt's `ns/fn`): (hash, receipt), by the cell's first argument
/// value text.
fn of_function(folder: &Path, name: &str) -> BTreeMap<String, (String, Value)> {
    let (ns, f) = name.rsplit_once('/').unwrap();
    let mut out = BTreeMap::new();
    for (path, r) in receipts(folder) {
        let cell = r.get("cell").unwrap();
        if cell.get("ns").and_then(Value::as_str) == Some(ns) && cell.get("fn").and_then(Value::as_str) == Some(f) {
            let hash = path.strip_prefix("receipts/").unwrap().strip_suffix(".json").unwrap().to_string();
            let args = cell.get("args").unwrap().as_object().unwrap();
            let key = args.iter().map(|(_, v)| st(v, "value")).collect::<Vec<_>>().join(",");
            out.insert(key, (hash, r));
        }
    }
    out
}

fn inputs(r: &Value) -> Vec<String> {
    match r.get("inputs") {
        Some(Value::Array(a)) => a.iter().map(|x| x.as_str().unwrap().to_string()).collect(),
        other => panic!("inputs: an array, not {other:?}"),
    }
}

fn binding_hash(folder: &Path, name: &str) -> String {
    let files = snapshot(folder);
    let text = files.get(&format!("bindings/{name}.json")).unwrap_or_else(|| panic!("a bindings file for {name}"));
    let doc = json::parse(text).unwrap();
    match doc.get("bindings") {
        Some(Value::Array(a)) if a.len() == 1 => st(&a[0], "fn_hash"),
        other => panic!("{name}: one binding, not {other:?}"),
    }
}

fn cell_id(r: &Value) -> String {
    Cell::from_value(r.get("cell").unwrap()).unwrap().id()
}

// ---------------------------------------------------------------------------------------------------------------------
// 1. A formula chain publishes

#[test]
fn a_formula_chain_publishes_with_descriptors_bindings_computed_receipts_and_every_input_receipt() {
    let p = publish("route2-chain", &chain_lines());
    let files = snapshot(&p.folder);
    // The formula descriptors and the bindings.
    let stored_hash = binding_hash(&p.folder, N);
    for name in [DBL, INC] {
        let h = binding_hash(&p.folder, name);
        assert_ne!(h, stored_hash, "{name} is bound to a descriptor of its own");
        assert!(files.contains_key(&format!("descriptors/{h}.json")), "the descriptor of {name} is in the folder");
    }
    // The computed receipts: two outputs each, signed by example.org's key (not local.invalid).
    let (n, dbl, inc) = (of_function(&p.folder, N), of_function(&p.folder, DBL), of_function(&p.folder, INC));
    assert_eq!((n.len(), dbl.len(), inc.len()), (2, 2, 2), "every held output of the named functions goes");
    let key_id = st(&n["u"].1, "computed_by");
    assert!(key_id.starts_with("example.org#"), "{key_id}");
    for (name, set, want) in [(DBL, &dbl, [("u", "20"), ("v", "40")]), (INC, &inc, [("u", "21"), ("v", "41")])] {
        for (x, value) in want {
            let (_, r) = &set[x];
            assert_eq!(st(r, "computed_by"), key_id, "{name}({x}) is computed under the host's key");
            assert!(!st(r, "computed_by").contains("local.invalid"));
            assert_eq!(st(r, "value"), value, "{name}({x})");
            assert_eq!(st(r.get("cell").unwrap(), "fn_hash"), binding_hash(&p.folder, name));
        }
    }
    // The lineage, down to the stored cells, every receipt present in the folder.
    for x in ["u", "v"] {
        assert_eq!(inputs(&inc[x].1), vec![dbl[x].0.clone()], "inc({x}) reads dbl({x})");
        assert_eq!(inputs(&dbl[x].1), vec![n[x].0.clone()], "dbl({x}) reads n({x})");
        assert!(inputs(&n[x].1).is_empty(), "a stored cell has no inputs");
        for h in [&n[x].0, &dbl[x].0, &inc[x].0] {
            assert!(files.contains_key(&format!("receipts/{h}.json")), "receipt {h} is in the folder");
        }
    }
    // A computed cell is read like a stored one: its versions file.
    for (_, r) in dbl.values().chain(inc.values()) {
        assert!(files.contains_key(&format!("versions/{}.json", cell_id(r))), "a versions file for a computed cell");
    }
    // The folder as a whole checks.
    let (code, _, err) = check(p.dir.path(), &p.folder);
    assert_eq!(code, 0, "check-folder\n{err}\npublish said: {}", p.stderr);
    assert!(err.contains("6 of 6 receipts verify"), "{err}");
}

// ---------------------------------------------------------------------------------------------------------------------
// 2. A slice sum publishes with its manifest

#[test]
fn a_slice_sum_publishes_its_outputs_and_the_manifest_at_manifest_slice_id_members_hash() {
    let p = publish("route2-slice", &slice_lines());
    let files = snapshot(&p.folder);
    let (t, s) = (of_function(&p.folder, T), of_function(&p.folder, S));
    assert_eq!((t.len(), s.len()), (6, 2), "six stored cells, and s(a), s(b)");
    assert_eq!(st(&s["a"].1, "value"), "6");
    assert_eq!(st(&s["b"].1, "value"), "60");
    assert!(st(&s["a"].1, "computed_by").starts_with("example.org#"));
    for (p_arg, members) in [("a", ["1", "2", "3"]), ("b", ["1", "2", "3"])] {
        let ins = inputs(&s[p_arg].1);
        assert_eq!(ins.len(), 1, "s({p_arg}) has one input: its slice");
        let entry = &ins[0];
        let rest = entry.strip_prefix("slice:").unwrap_or_else(|| panic!("a slice entry, not {entry}"));
        let (slice_id, members_hash) = rest.split_once(':').unwrap();
        let path = format!("manifest/{slice_id}/{members_hash}");
        let bytes = files.get(&path).unwrap_or_else(|| panic!("{path} is in the folder"));
        let m = Manifest::from_json(bytes).unwrap();
        assert_eq!(m.entry(), *entry, "the manifest is the one the entry cites");
        let mut want: Vec<String> = members.iter().map(|k| t[&format!("{k},{p_arg}")].0.clone()).collect();
        want.sort();
        assert_eq!(m.members(), want.as_slice(), "the manifest lists the three receipts of position {p_arg}");
        for h in m.members() {
            assert!(files.contains_key(&format!("receipts/{h}.json")), "member receipt {h} is in the folder");
        }
    }
    let (code, _, err) = check(p.dir.path(), &p.folder);
    assert_eq!(code, 0, "check-folder\n{err}");
}

// ---------------------------------------------------------------------------------------------------------------------
// 3. check-folder verifies the computed receipts

fn rewrite(folder: &Path, rel: &str, f: impl FnOnce(Vec<u8>) -> Vec<u8>) {
    let path = folder.join(rel);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
    std::fs::write(&path, f(bytes)).unwrap();
}

fn refused(p: &Published, code_word: &str, what: &str) {
    let (code, out, err) = check(p.dir.path(), &p.folder);
    assert_eq!(code, 1, "{what}: check-folder refuses\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(code_word), "{what}: says {code_word}: {err}");
}

#[test]
fn check_folder_refuses_a_changed_byte_in_an_input_receipt() {
    let p = publish("route2-tamper-input", &chain_lines());
    let n = of_function(&p.folder, N);
    rewrite(&p.folder, &format!("receipts/{}.json", n["u"].0), |mut b| {
        let at = String::from_utf8_lossy(&b).find("\"sig\":\"").unwrap() + 7;
        b[at] = if b[at] == b'0' { b'1' } else { b'0' };
        b
    });
    refused(&p, "E_SIGNATURE", "a changed byte of an input receipt");
}

#[test]
fn check_folder_refuses_an_input_receipt_the_folder_does_not_hold() {
    let p = publish("route2-missing-input", &chain_lines());
    let dbl = of_function(&p.folder, DBL);
    let n = of_function(&p.folder, N);
    // Only the stored cell's receipt goes (and its versions entry stays): dbl(u) names an input the folder lacks.
    std::fs::remove_file(p.folder.join(format!("receipts/{}.json", n["u"].0))).unwrap();
    let (code, _, err) = check(p.dir.path(), &p.folder);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_INPUT_UNAVAILABLE"), "{err}");
    assert!(
        err.contains(&format!("receipts/{}.json", dbl["u"].0)),
        "names the computed receipt whose input is gone: {err}"
    );
}

#[test]
fn check_folder_refuses_a_missing_manifest() {
    let p = publish("route2-missing-manifest", &slice_lines());
    let manifests: Vec<String> = snapshot(&p.folder).into_keys().filter(|k| k.starts_with("manifest/")).collect();
    assert_eq!(manifests.len(), 2, "one manifest per position: {manifests:?}");
    std::fs::remove_file(p.folder.join(&manifests[0])).unwrap();
    let (code, _, err) = check(p.dir.path(), &p.folder);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_INPUT_UNAVAILABLE") && err.contains(&manifests[0]), "{err}");
}

#[test]
fn check_folder_refuses_a_manifest_whose_members_hash_does_not_match_its_name() {
    let p = publish("route2-bad-manifest", &slice_lines());
    let manifests: Vec<String> = snapshot(&p.folder).into_keys().filter(|k| k.starts_with("manifest/")).collect();
    // Drop one member: the file is a manifest, but not the one its name (and the receipt's entry) cites.
    rewrite(&p.folder, &manifests[0], |b| {
        let m = Manifest::from_json(&b).unwrap();
        let slice = m.slice().clone();
        Manifest::new(slice, m.members()[1..].to_vec()).unwrap().canonical()
    });
    let (code, _, err) = check(p.dir.path(), &p.folder);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_INPUT_UNAVAILABLE") && err.contains(&manifests[0]), "{err}");
}

#[test]
fn check_folder_refuses_a_descriptor_whose_hash_does_not_match() {
    let p = publish("route2-bad-descriptor", &chain_lines());
    let dbl_hash = binding_hash(&p.folder, DBL);
    let stored = snapshot(&p.folder)[&format!("descriptors/{}.json", binding_hash(&p.folder, N))].clone();
    // The formula's descriptor file now holds another function's descriptor: its bytes do not hash to its name.
    rewrite(&p.folder, &format!("descriptors/{dbl_hash}.json"), |_| stored);
    refused(&p, "E_DESCRIPTOR_HASH", "a descriptor that does not hash to its name");
}

#[test]
fn check_folder_refuses_a_computed_receipt_whose_descriptor_is_not_in_the_folder() {
    let p = publish("route2-no-descriptor", &chain_lines());
    std::fs::remove_file(p.folder.join(format!("descriptors/{}.json", binding_hash(&p.folder, INC)))).unwrap();
    refused(&p, "E_DESCRIPTOR_MISSING", "a computed receipt with no descriptor");
}

// ---------------------------------------------------------------------------------------------------------------------
// 4. A third party checks offline

struct Reader {
    home: PathBuf,
    server: StaticServer,
    dead: String,
}

fn third_party(p: &Published) -> Reader {
    let server = StaticServer::start(&p.folder);
    let home = reader_home(p.dir.path(), "third-party", &server.origin());
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}", l.local_addr().unwrap().port())
    };
    Reader { home, server, dead }
}

impl Reader {
    /// "Stops" the server: the home's peers entry names a port nothing listens on.
    fn stop(&self) {
        let path = self.home.join("config.json");
        let text = std::fs::read_to_string(&path).unwrap();
        let moved = text.replace(&self.server.origin(), &self.dead);
        assert_ne!(moved, text);
        std::fs::write(&path, moved).unwrap();
    }
}

fn get_then_verify_offline(p: &Published, call: &str, value: &str) {
    let r = third_party(p);
    let (code, out, err) = dm(&r.home, &["get", call]);
    assert_eq!(code, 0, "get {call} from the folder\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    let (bytes, _) = receipt_of(&env);
    assert_eq!(st(env.get("receipt").unwrap(), "value"), value, "{call}");
    assert!(st(env.get("receipt").unwrap(), "computed_by").starts_with("example.org#"));
    assert!(err.contains("read from the files at"), "answered from the folder: {err}");
    let file = p.dir.path().join("answer.json");
    std::fs::write(&file, &bytes).unwrap();
    r.stop();
    let (code, out, err) = dm(&r.home, &["verify", &file.to_string_lossy()]);
    assert_eq!(code, 0, "verify with the server stopped\nstdout: {out}\nstderr: {err}");
    assert!(out.contains(r#""ok":true"#), "{out}");
}

#[test]
fn a_third_party_gets_a_computed_output_from_the_folder_and_verifies_it_with_the_server_stopped() {
    let p = publish("route2-third-party-chain", &chain_lines());
    get_then_verify_offline(&p, r#"example.org/inc(x: "u")"#, "21");
}

#[test]
fn a_third_party_gets_a_slice_sum_from_the_folder_and_verifies_it_with_the_server_stopped() {
    let p = publish("route2-third-party-slice", &slice_lines());
    get_then_verify_offline(&p, r#"example.org/s(p: "b")"#, "60");
}
