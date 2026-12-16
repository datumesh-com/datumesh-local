//! Python functions, stage P1, stop 2: the Python runtime in datumesh-local, behind the cargo feature `python`
//! (DRAFT-spec-python-p1.md: SPEC 7 `lang: python` with `code.sandbox_checksum`, section 17; CONTRACT-python-functions.md
//! 1-3 and 8; ADDENDUM-python-files-and-route2.md 1). Written before the implementation. Every name is provisional
//! until the owner approves it. Without the feature this file is empty; `python_p1_nofeature.rs` is its counterpart.
//!
//! The component. The tests need the built sandbox component (sha256 8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c below, 80 MB). They find it by the
//! test-only env var `DATUMESH_TEST_PY_COMPONENT` (a file path) and skip with a printed note when it is unset. A test
//! home gets it by a symlink at `<home>/components/<sha256>.wasm` (never a copy). The mesh looks for a component there,
//! checks its hash, and fails clearly when it is absent or wrong (fetching a published component comes later).
//!
//! What the implementer must add (names and signatures the tests use; none exists yet):
//!
//! * Cargo feature `python` of datumesh-local (off by default; implies `resolver`).
//! * `datumesh_local::cli::run_with_clock(args: &[String], out: &mut dyn Write, err: &mut dyn Write,
//!   clock: Arc<dyn datumesh_engine::Clock + Send + Sync>) -> i32`: `cli::run` with `Resolver::open_with_clock(config,
//!   clock)` for every "now" of the command (tx, asof, issued, binding starts, key `valid_from`). The determinism and
//!   the memoisation tests need a clock they set. It exists with and without the feature.
//! * Command `datumesh import-file <path> --function <name> [--key k=v]... --media <type> (--own | --relayed-from <name>
//!   <url> [--retrieved <instant>]) [--licence <id>] [--summary <text>]`. The file's bytes go in the store by hash; one
//!   signed stored cell is written (the function `<name>` is bound from the clock's now, with string key arguments, one
//!   per `--key`, in the order given, and the return type `blob`). The cell's value is `<sha256>:<length>:<media>`.
//!   Usage errors exit 2, as import-table's do ("whose data", `--own`, `--relayed-from`, "exclude each other").
//!   Exit 0 on success; stdout may carry a report line (the tests do not read it).
//! * `datumesh define <name> --python <file.py> --signature <json> --input <name>...` (`--input` may repeat). The
//!   descriptor stored is `{"code": {"body": <source>, "lang": "python", "sandbox_checksum": "sha256:<component sha>"},
//!   "inputs": ["local.invalid/<...>"], "signature": ...}`; its `sandbox_checksum` is the one component hash the build knows.
//!   Every `--input` must be a bound function (else refused, naming it). The command prints the same line as the other
//!   defines (`fn_hash`, `name`, `bound`, `tests`). Defining does not need the component in the cache.
//! * `define --descriptor` of a python descriptor without `code.sandbox_checksum`, or with one not `sha256:<64 lowercase hex>`,
//!   is refused `E_SCHEMA`; a `code.sandbox_checksum` on a language other than python is refused.
//! * `Config::python_fuel: u64` and the config member `python_fuel` (a whole number in config.json): the Python fuel
//!   budget of one evaluation, in WebAssembly instructions. The default is the implementer's (it must let an 80-line
//!   pandas job finish). Past it: `E_PY_BUDGET`.
//! * `get` of any output cell of a python function evaluates `f` once, in column mode, as of the call's asof, and
//!   stores every row. The answers are the envelopes of `get` for computed cells: `outcome` `ok` with a `receipt`;
//!   a fault is `outcome` `not_covered` with the code in `fault` (or `error`); a failure is `outcome` `error`.
//! * Script names. A script reads data by the names the descriptor lists in `inputs`, in either spelling of a local
//!   name (`local/f` and `local.invalid/f`), as D24 reads them.
//! * Receipts of an output cell: `inputs` is the sorted, duplicate-free list of the gate reads (a blob or `read`: the
//!   cell's receipt hash; a `slice`: one entry `slice:<id>:<members hash>`); `cell.fn_hash` is the descriptor's.
//! * A python function the build cannot run (no feature, or a runtime the build does not know) answers
//!   `E_EVAL_UNAVAILABLE` (see python_p1_nofeature.rs).
//! * The missing-component error names the checksum and the cache path (`<home>/components/<sha256>.wasm`); a file
//!   there that does not hash to the name is refused naming the checksum too. Neither panics.

#![cfg(all(unix, feature = "python"))]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::{s, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::{Config, Resolver};
use files_host::{envelope, jcs, q, receipt_of, write_fixed_key};

const COMPONENT_SHA: &str = "8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c";
const T0: &str = "2026-10-01T00:00:00.000000Z";
const T1: &str = "2026-11-01T10:00:00.000000Z";
const T2: &str = "2026-11-02T10:00:00.000000Z";

const SALES_CSV: &str = "customer,amount\nC1,10.50\nC1,2.25\nC2,3\nC3,100.10\nC3,0.20\n";
const SIG: &str = r#"{"args": {"customer": {"type": "string", "valid": false}}, "order": ["customer"], "returns": {"type": "number", "unit": "1"}}"#;
const KSIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;

/// Totals per customer of the `local/f` blob (key `name=sales`), as Decimals.
const TOTALS: &str = r#"import datumesh
from decimal import Decimal


def f():
    text = datumesh.file("local/f", name="sales").decode("utf-8")
    totals = {}
    for line in text.splitlines()[1:]:
        customer, amount = line.split(",")
        totals[customer] = totals.get(customer, Decimal(0)) + Decimal(amount)
    return [{"customer": c, "value": v} for c, v in sorted(totals.items())]
"#;

// ---------------------------------------------------------------------------------------------------------------------
// The world of a test

/// The component's path from the env var, or a printed note.
fn component() -> Option<PathBuf> {
    match std::env::var("DATUMESH_TEST_PY_COMPONENT") {
        Ok(p) if !p.is_empty() => Some(PathBuf::from(p)),
        _ => {
            eprintln!("note: DATUMESH_TEST_PY_COMPONENT is unset: this test is skipped");
            None
        }
    }
}

macro_rules! need_component {
    () => {
        match component() {
            Some(p) => p,
            None => return,
        }
    };
}

/// A fresh home with the fixed key and a clock the test sets.
struct World {
    _dir: TempDir,
    dir: PathBuf,
    home: PathBuf,
    clock: Arc<ManualClock>,
}

struct Got {
    code: i32,
    out: String,
    err: String,
    env: Value,
}

impl Got {
    fn all(&self) -> String {
        format!("{}\n{}", self.out, self.err)
    }
    fn outcome(&self) -> String {
        s(&self.env, "outcome")
    }
    /// The fault's code, else the error's.
    fn code(&self) -> String {
        match (self.env.get("fault"), self.env.get("error")) {
            (Some(Value::String(f)), _) => f.clone(),
            (_, Some(Value::String(e))) => e.clone(),
            _ => panic!("no code: {}", self.all()),
        }
    }
    fn receipt(&self) -> Value {
        self.env.get("receipt").cloned().unwrap_or_else(|| panic!("a receipt: {}", self.all()))
    }
    fn value(&self) -> String {
        s(&self.receipt(), "value")
    }
    fn inputs(&self) -> Vec<String> {
        match self.receipt().get("inputs") {
            Some(Value::Array(a)) => a.iter().map(|x| x.as_str().unwrap().to_string()).collect(),
            other => panic!("inputs: {other:?}"),
        }
    }
}

impl World {
    /// `with_component`: the component is linked into the home's cache.
    fn new(name: &str, with_component: bool) -> World {
        let dir = TempDir::new(name);
        let path = dir.path().to_path_buf();
        let home = path.join("home");
        Config::in_dir(&home).unwrap();
        write_fixed_key(&home.join("machine.key"));
        let w = World { _dir: dir, dir: path, home, clock: ManualClock::new(T0) };
        if with_component {
            w.link_component();
        }
        w
    }

    fn cache_file(&self) -> PathBuf {
        self.home.join("components").join(format!("{COMPONENT_SHA}.wasm"))
    }

    fn link_component(&self) {
        let src = component().expect("the component path");
        std::fs::create_dir_all(self.home.join("components")).unwrap();
        std::os::unix::fs::symlink(src, self.cache_file()).unwrap();
    }

    fn unlink_component(&self) {
        std::fs::remove_file(self.cache_file()).unwrap();
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let mut all = vec!["--home".to_string(), self.home.to_string_lossy().into_owned()];
        all.extend(args.iter().map(|a| a.to_string()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let clock: Arc<dyn datumesh_engine::Clock + Send + Sync> = self.clock.clone();
        let code = datumesh_local::cli::run_with_clock(&all, &mut out, &mut err, clock);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, out, err) = self.run(args);
        assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
        out
    }

    fn file(&self, name: &str, text: &str) -> String {
        let p = self.dir.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }

    /// `import-file` of `text` as `function` with the keys `k=v`, the publisher's own.
    fn import_file(&self, function: &str, keys: &[&str], text: &str) {
        let path = self.file(&format!("{}.csv", function.replace('/', "_")), text);
        let mut args = vec!["import-file", path.as_str(), "--function", function];
        for k in keys {
            args.extend(["--key", k]);
        }
        args.extend(["--media", "text/csv", "--own", "--licence", "CC0-1.0", "--summary", "A test file."]);
        self.ok(&args);
    }

    /// The usual input: `local/f` with the sales file under `name=sales`.
    fn sales(&self) {
        self.import_file("local/f", &["name=sales"], SALES_CSV);
    }

    /// `define <name> --python <script> --signature <sig> --input ...`; the define line's fn_hash.
    fn define_py(&self, name: &str, script: &str, sig: &str, inputs: &[&str]) -> String {
        let (code, out, err) = self.try_define_py(name, script, sig, inputs);
        assert_eq!(code, 0, "define {name}\nstdout: {out}\nstderr: {err}");
        s(&envelope(&out), "fn_hash")
    }

    fn try_define_py(&self, name: &str, script: &str, sig: &str, inputs: &[&str]) -> (i32, String, String) {
        let path = self.file(&format!("{}.py", name.replace('/', "_")), script);
        let mut args = vec!["define", name, "--python", path.as_str(), "--signature", sig];
        for i in inputs {
            args.extend(["--input", i]);
        }
        self.run(&args)
    }

    fn get(&self, call: &str) -> Got {
        let (code, out, err) = self.run(&["get", call]);
        let env = match out.lines().next() {
            Some(l) if l.starts_with('{') => json::parse(l.as_bytes()).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        Got { code, out, err, env }
    }

    /// The `get` of `local/totals(customer: "<c>")`.
    fn total(&self, c: &str) -> Got {
        self.get(&format!(r#"local/totals(customer: "{c}")"#))
    }

    fn resolver(&self) -> Resolver {
        Resolver::open(Config::in_dir(&self.home).unwrap()).unwrap()
    }

    /// Whether `receipt` verifies (offline, here).
    fn verifies(&self, receipt: &Value) {
        let v = self.resolver().verify(&receipt.to_jcs());
        assert_eq!(v.get("ok"), Some(&Value::Bool(true)), "verify: {}", jcs(&v));
    }

    /// The receipt hash of the stored cell of `call`.
    fn hash_of(&self, call: &str) -> String {
        let g = self.get(call);
        assert_eq!(g.code, 0, "{}", g.all());
        receipt_of(&g.env).1
    }

    /// Sets a member of the home's config.json.
    fn set_config(&self, key: &str, value: Value) {
        let p = self.home.join("config.json");
        // The default config.json carries `//` comment lines: strip them before parsing.
        let text = String::from_utf8(std::fs::read(&p).unwrap()).unwrap();
        let text: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        let Value::Object(mut m) = json::parse(text.as_bytes()).unwrap() else { panic!("an object") };
        m.retain(|(k, _)| k != key);
        m.push((key.to_string(), value));
        std::fs::write(&p, jcs(&Value::Object(m))).unwrap();
    }
}

fn whole(n: u64) -> Value {
    json::parse(n.to_string().as_bytes()).unwrap()
}

fn sha_hex(bytes: &[u8]) -> String {
    datumesh_core::sha256_hex(bytes)
}

// =====================================================================================================================
// 1. import-file

#[test]
fn import_file_stores_the_bytes_by_hash_and_one_signed_cell_whose_value_is_the_blob_string() {
    let w = World::new("py-import-file", false);
    let path = w.file("ledger.csv", SALES_CSV);
    let out = w.ok(&[
        "import-file",
        &path,
        "--function",
        "local/f",
        "--key",
        "name=sales",
        "--key",
        "part=q1",
        "--media",
        "text/csv",
        "--own",
        "--licence",
        "CC0-1.0",
        "--summary",
        "A sales file.",
    ]);
    let _ = out;
    let g = w.get(r#"local/f(name: "sales", part: "q1")"#);
    assert_eq!(g.code, 0, "{}", g.all());
    let want = format!("{}:{}:text/csv", sha_hex(SALES_CSV.as_bytes()), SALES_CSV.len());
    let rc = g.receipt();
    assert_eq!(s(&rc, "type"), "blob");
    assert_eq!(s(&rc, "value"), want, "the value is the blob string");
    assert_eq!(s(&rc, "licence"), "CC0-1.0");
    assert!(s(&rc, "summary").contains("A sales file."), "{}", jcs(&rc));
    assert_eq!(rc.get("inputs").map(jcs).unwrap_or_else(|| "[]".into()), "[]", "a stored cell has no inputs");
    w.verifies(&rc);
    // The bytes are in the store, by their hash.
    let resolver = w.resolver();
    let held = resolver.store().blob(&sha_hex(SALES_CSV.as_bytes())).unwrap();
    assert_eq!(held.as_deref(), Some(SALES_CSV.as_bytes()));
    // One cell, one version: the file's bytes did not make a cell each.
    let c =
        rusqlite::Connection::open_with_flags(w.home.join("store.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let n: i64 = c.query_row("SELECT count(*) FROM versions", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "one stored cell");
}

#[test]
fn import_file_takes_the_same_whose_data_rule_as_import_table() {
    let w = World::new("py-import-file-whose", false);
    let path = w.file("a.csv", SALES_CSV);
    let base = ["import-file", path.as_str(), "--function", "local/f", "--media", "text/csv"];
    // Neither: a usage error naming both flags, nothing written.
    let (code, out, err) = w.run(&base);
    assert_eq!(code, 2, "stdout: {out}\nstderr: {err}");
    let line = err.lines().next().unwrap_or("");
    assert!(line.contains("whose data") && line.contains("--own") && line.contains("--relayed-from"), "{line}");
    assert!(w.get("local/f()").code != 0);
    // Both: refused.
    let mut both = base.to_vec();
    both.extend(["--own", "--relayed-from", "example.org", "https://example.org/a.csv"]);
    let (code, _, err) = w.run(&both);
    assert_eq!(code, 2, "{err}");
    let line = err.lines().next().unwrap_or("");
    assert!(line.contains("--own") && line.contains("--relayed-from") && line.contains("exclude each other"), "{line}");
    // Relayed: the source member says where the file came from.
    let mut relayed = base.to_vec();
    relayed.extend([
        "--relayed-from",
        "example.org",
        "https://example.org/a.csv",
        "--retrieved",
        "2026-09-28T00:00:00.000000Z",
        "--licence",
        "CC0-1.0",
        "--summary",
        "A relayed file.",
    ]);
    w.ok(&relayed);
    let g = w.get("local/f()");
    assert_eq!(g.code, 0, "{}", g.all());
    let source = g.receipt().get("source").cloned().unwrap_or_else(|| panic!("a source: {}", g.all()));
    assert_eq!(s(&source, "name"), "example.org");
    assert_eq!(s(&source, "url"), "https://example.org/a.csv");
    assert_eq!(s(&source, "retrieved"), "2026-09-28T00:00:00.000000Z");
}

// =====================================================================================================================
// 2. define --python

#[test]
fn define_python_stores_a_descriptor_with_the_source_and_the_runtime_and_describe_shows_it() {
    let w = World::new("py-define", false);
    w.sales();
    let hash = w.define_py("local/totals", TOTALS, SIG, &["local/f"]);
    assert_eq!(hash.len(), 64, "{hash}");
    let resolver = w.resolver();
    let d = resolver.store().descriptor(&hash).unwrap();
    let d = json::parse(&d).unwrap();
    let code = d.get("code").unwrap_or_else(|| panic!("code: {}", jcs(&d)));
    assert_eq!(s(code, "lang"), "python");
    assert_eq!(s(code, "body"), TOTALS, "the body is the source text");
    assert_eq!(s(code, "sandbox_checksum"), format!("sha256:{COMPONENT_SHA}"));
    assert_eq!(jcs(d.get("inputs").unwrap()), r#"["local.invalid/f"]"#);
    let out = w.ok(&["describe", "local/totals"]);
    assert!(out.contains("python"), "{out}");
    assert!(out.contains(&format!("sha256:{COMPONENT_SHA}")), "describe names the runtime: {out}");
    assert!(out.contains("def f():"), "and carries the source: {out}");
}

#[test]
fn define_python_refuses_an_input_that_is_not_bound() {
    let w = World::new("py-define-unbound", false);
    w.sales();
    let (code, out, err) = w.try_define_py("local/totals", TOTALS, SIG, &["local/f", "local/nosuch"]);
    assert_ne!(code, 0, "{out}");
    assert!(format!("{out}{err}").contains("nosuch"), "the refusal names the input: {out}{err}");
    assert_eq!(w.get(r#"local/totals(customer: "C1")"#).outcome(), "not_covered", "nothing was bound");
}

#[test]
fn a_python_descriptor_needs_a_runtime_in_the_form_and_only_python_has_one() {
    let w = World::new("py-define-schema", false);
    w.sales();
    let sig = json::parse(SIG.as_bytes()).unwrap();
    let desc = |lang: &str, runtime: Option<&str>| {
        let rt = runtime.map(|r| format!(r#", "sandbox_checksum": {}"#, q(r))).unwrap_or_default();
        format!(
            r#"{{"code": {{"body": {}, "lang": "{lang}"{rt}}}, "inputs": ["local.invalid/f"], "signature": {}}}"#,
            q(if lang == "python" { TOTALS } else { "upper(\"a\")" }),
            jcs(&sig)
        )
    };
    let define = |name: &str, text: String| {
        let p = w.file(&format!("{name}.json"), &text);
        w.run(&["define", &format!("local/{name}"), "--descriptor", &p])
    };
    for (name, text) in [
        ("norun", desc("python", None)),
        ("badrun1", desc("python", Some("sha256:XYZ"))),
        ("badrun2", desc("python", Some(&format!("sha256:{}", COMPONENT_SHA.to_uppercase())))),
        ("badrun3", desc("python", Some(COMPONENT_SHA))),
        ("fmlrun", desc("formula", Some(&format!("sha256:{COMPONENT_SHA}")))),
    ] {
        let (code, out, err) = define(name, text);
        assert_ne!(code, 0, "{name} is refused: {out}");
        assert!(format!("{out}{err}").contains("E_SCHEMA"), "{name}: E_SCHEMA: {out}{err}");
    }
    // Well formed: bound; the runtime is part of the function (another runtime, another fn_hash).
    let a = format!("sha256:{}", "a".repeat(64));
    let b = format!("sha256:{COMPONENT_SHA}");
    let (c1, o1, e1) = define("rt_a", desc("python", Some(&a)));
    let (c2, o2, e2) = define("rt_b", desc("python", Some(&b)));
    assert_eq!((c1, c2), (0, 0), "{o1}{e1}{o2}{e2}");
    assert_ne!(s(&envelope(&o1), "fn_hash"), s(&envelope(&o2), "fn_hash"), "the sandbox_checksum is in fn_hash");
}

// =====================================================================================================================
// 3. get runs the job in column mode

#[test]
fn get_evaluates_f_once_stores_every_row_and_lineage_is_the_blob_cells_receipt() {
    let _c = need_component!();
    let w = World::new("py-get", true);
    w.sales();
    let blob_hash = w.hash_of(r#"local/f(name: "sales")"#);
    let fn_hash = w.define_py("local/totals", TOTALS, SIG, &["local/f"]);
    w.clock.set(T1);
    let first = w.total("C3");
    assert_eq!(first.code, 0, "{}", first.all());
    assert_eq!(first.outcome(), "ok");
    assert_eq!(first.value(), "100.3", "Decimal 100.30 in its canonical form");
    assert_eq!(s(&first.receipt(), "type"), "number");
    assert_eq!(first.inputs(), vec![blob_hash.clone()], "exactly the blob cell's receipt");
    assert_eq!(s(first.receipt().get("cell").unwrap(), "fn_hash"), fn_hash);
    w.verifies(&first.receipt());
    // Every row was stored by that one evaluation: the others are answered from the store, not computed again. A
    // second evaluation would be at T2 (its tx, asof and issued would say so).
    w.clock.set(T2);
    let tx = s(&first.receipt(), "tx");
    for (c, v) in [("C1", "12.75"), ("C2", "3"), ("C3", "100.3")] {
        let g = w.total(c);
        assert_eq!(g.code, 0, "{c}: {}", g.all());
        assert_eq!(g.value(), v, "{c}");
        assert_eq!(s(&g.receipt(), "tx"), tx, "{c} was stored by the first evaluation");
        assert_eq!(s(&g.receipt(), "asof"), s(&first.receipt(), "asof"), "{c}");
        assert_eq!(g.inputs(), vec![blob_hash.clone()], "{c}");
        w.verifies(&g.receipt());
    }
    let issued = s(&first.receipt(), "issued");
    assert!(issued.starts_with("2026-11-01"), "issued is the first evaluation's clock: {issued}");
    // A customer the table does not have has no cell.
    let none = w.total("C9");
    assert_ne!(none.code, 0, "{}", none.all());
    assert_eq!(none.outcome(), "not_covered", "{}", none.all());
}

#[test]
fn fn_hash_covers_the_body_and_the_script_may_spell_its_input_either_way() {
    let w = World::new("py-fnhash", false);
    w.sales();
    let a = w.define_py("local/totals", TOTALS, SIG, &["local/f"]);
    let b = w.define_py("local/totals_b", &format!("{TOTALS}# a comment is a change of body\n"), SIG, &["local/f"]);
    assert_ne!(a, b, "another body is another function");
    let c = w.define_py("local/totals_c", TOTALS, SIG, &["local/f"]);
    assert_eq!(a, c, "the same body, runtime, signature and inputs: the same function");
}

#[test]
fn a_script_reads_a_local_input_by_its_full_name_too() {
    let _c = need_component!();
    let w = World::new("py-fullname", true);
    w.sales();
    let script = TOTALS.replace(r#"datumesh.file("local/f""#, r#"datumesh.file("local.invalid/f""#);
    assert_ne!(script, TOTALS);
    w.define_py("local/totals", &script, SIG, &["local/f"]);
    let g = w.total("C1");
    assert_eq!((g.code, g.value()), (0, "12.75".to_string()), "{}", g.all());
}

// =====================================================================================================================
// 4. The stop-2 shape: an ~80-line pandas script, one CSV, a table of Decimal totals, fresh home, end to end

#[test]
fn stop_two_a_pandas_script_reads_one_csv_and_returns_a_table_of_decimal_totals() {
    let _c = need_component!();
    let w = World::new("py-stop2", true);
    let ledger = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/python-p1/ledger.csv");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/python-p1/stop2.py");
    let csv = std::fs::read_to_string(&ledger).unwrap();
    w.import_file("local/ledger", &["name=ledger"], &csv);
    let blob_hash = w.hash_of(r#"local/ledger(name: "ledger")"#);
    let sig = r#"{"args": {"customer": {"type": "string", "valid": false}}, "order": ["customer"], "returns": {"type": "number", "unit": "EUR"}}"#;
    let (code, out, err) = w.run(&[
        "define",
        "local/owed",
        "--python",
        &script.to_string_lossy(),
        "--signature",
        sig,
        "--input",
        "local/ledger",
    ]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    // Gross = net + VAT (20 %, to the cent, half to even); a Decimal's canonical form has no trailing zeros.
    for (c, v) in [("Acme", "104.9"), ("Birch", "194.44"), ("Cedar", "139.401"), ("Delta", "15.597")] {
        let g = w.get(&format!(r#"local/owed(customer: "{c}")"#));
        assert_eq!(g.code, 0, "{c}: {}", g.all());
        assert_eq!(g.value(), v, "{c}");
        assert_eq!(g.inputs(), vec![blob_hash.clone()], "one file, one input entry");
        w.verifies(&g.receipt());
    }
}

// =====================================================================================================================
// 5. Slices as inputs

#[test]
fn a_table_read_through_slice_is_one_slice_entry_in_inputs() {
    let _c = need_component!();
    let w = World::new("py-slice", true);
    let csv = table_import::data("co2.csv");
    let mut args: Vec<String> = table_import::trial_flags_now(table_import::CO2_LOCAL);
    let at = args.iter().position(|a| a == "--relayed-from").unwrap();
    args.drain(at..at + 5);
    args.push("--own".into());
    args.push("--publish".into());
    let mut all: Vec<&str> = vec!["import-table", csv.to_str().unwrap()];
    all.extend(args.iter().map(String::as_str));
    w.ok(&all);
    let script = r#"import datumesh
from decimal import Decimal


def f():
    df = datumesh.slice("local/co2/annual", country="*", year="*")
    return [
        {"k": "rows", "value": Decimal(len(df))},
        {"k": "total", "value": sum(df.iloc[:, -1], Decimal(0))},
    ]
"#;
    w.define_py("local/co2sum", script, KSIG, &["local/co2/annual"]);
    let rows = w.get(r#"local/co2sum(k: "rows")"#);
    assert_eq!(rows.code, 0, "{}", rows.all());
    assert_eq!(rows.value(), "12");
    let total = w.get(r#"local/co2sum(k: "total")"#);
    assert_eq!(total.code, 0, "{}", total.all());
    assert_eq!(total.value(), "150289.783");
    let inputs = rows.inputs();
    assert_eq!(inputs.len(), 1, "one entry for the slice, not one per member: {inputs:?}");
    assert!(inputs[0].starts_with("slice:"), "{inputs:?}");
    assert_eq!(total.inputs(), inputs, "both cells read the same slice");
    w.verifies(&rows.receipt());
}

// =====================================================================================================================
// 6. Faults and failures

/// A world with `local/f` and `local/secret` (declared nowhere), and `local/totals` defined by `script` over `local/f`.
fn job(name: &str, script: &str) -> World {
    let w = World::new(name, true);
    w.sales();
    w.import_file("local/secret", &["k=a"], "hidden\n");
    w.define_py("local/totals", script, SIG, &["local/f"]);
    w
}

const ONE_ROW: &str = "from decimal import Decimal\nimport datumesh\n";

#[test]
fn an_undeclared_read_is_a_memoised_fault() {
    let _c = need_component!();
    let w = job(
        "py-undeclared",
        &format!("{ONE_ROW}\ndef f():\n    datumesh.file(\"local/secret\", k=\"a\")\n    return [{{\"customer\": \"C1\", \"value\": Decimal(1)}}]\n"),
    );
    let g = w.total("C1");
    assert_ne!(g.code, 0, "{}", g.all());
    assert_eq!(g.outcome(), "not_covered", "{}", g.all());
    assert_eq!(g.code(), "E_PY_INPUT_UNDECLARED");
    assert!(
        g.all().contains("local.invalid/secret") || g.all().contains("local/secret"),
        "it names the read: {}",
        g.all()
    );
    // Memoised: answered again with the component gone.
    w.unlink_component();
    let again = w.total("C1");
    assert_eq!((again.outcome(), again.code()), ("not_covered".to_string(), "E_PY_INPUT_UNDECLARED".to_string()));
}

#[test]
fn a_raise_is_a_memoised_fault_with_the_type_and_message() {
    let _c = need_component!();
    let w = job("py-raise", "def f():\n    raise ValueError(\"boom\")\n");
    let g = w.total("C1");
    assert_eq!((g.outcome(), g.code()), ("not_covered".to_string(), "E_PY_RAISED".to_string()), "{}", g.all());
    assert!(g.all().contains("ValueError: boom"), "{}", g.all());
    w.unlink_component();
    let again = w.total("C1");
    assert_eq!((again.outcome(), again.code()), ("not_covered".to_string(), "E_PY_RAISED".to_string()));
}

#[test]
fn a_float_is_e_py_value() {
    let _c = need_component!();
    let w = job("py-float", "def f():\n    return [{\"customer\": \"C1\", \"value\": 1.5}]\n");
    let g = w.total("C1");
    assert_eq!((g.outcome(), g.code()), ("not_covered".to_string(), "E_PY_VALUE".to_string()), "{}", g.all());
    assert!(g.all().contains("Decimal"), "it says to return a Decimal: {}", g.all());
}

#[test]
fn a_table_that_does_not_fit_the_signature_is_e_py_output() {
    let _c = need_component!();
    for (name, body) in [
        ("missing-value", "return [{\"customer\": \"C1\"}]"),
        ("extra-column", "return [{\"customer\": \"C1\", \"value\": Decimal(1), \"extra\": 1}]"),
        ("missing-key", "return [{\"value\": Decimal(1)}]"),
        (
            "repeated-row",
            "return [{\"customer\": \"C1\", \"value\": Decimal(1)}, {\"customer\": \"C1\", \"value\": Decimal(2)}]",
        ),
    ] {
        let w = job(&format!("py-output-{name}"), &format!("{ONE_ROW}\ndef f():\n    {body}\n"));
        let g = w.total("C1");
        assert_eq!(
            (g.outcome(), g.code()),
            ("not_covered".to_string(), "E_PY_OUTPUT".to_string()),
            "{name}: {}",
            g.all()
        );
    }
}

#[test]
fn a_trap_is_a_failure_that_is_not_memoised() {
    let _c = need_component!();
    // Traps at the first clock (a failed allocation in numpy), not at the second.
    let script = format!(
        "{ONE_ROW}import numpy as np\n\n\ndef f():\n    if datumesh.asof().startswith(\"2026-11-01\"):\n        np.fft.fft(np.ones(16777213))\n    return [{{\"customer\": \"C1\", \"value\": Decimal(7)}}]\n"
    );
    let w = job("py-trap", &script);
    w.clock.set(T1);
    let g = w.total("C1");
    assert_ne!(g.code, 0, "{}", g.all());
    assert_eq!(g.outcome(), "error", "{}", g.all());
    assert_eq!(g.code(), "E_EVAL_UNAVAILABLE");
    assert!(g.all().contains("E_PY_TRAP"), "the trap's own code is in the detail: {}", g.all());
    // Not memoised: the next get evaluates again, and succeeds.
    w.clock.set(T2);
    let next = w.total("C1");
    assert_eq!(next.code, 0, "{}", next.all());
    assert_eq!(next.value(), "7");
}

#[test]
fn fuel_exhausted_is_e_py_budget_and_not_memoised() {
    let _c = need_component!();
    let script = format!(
        "{ONE_ROW}\ndef f():\n    if datumesh.asof().startswith(\"2026-11-01\"):\n        while True:\n            pass\n    return [{{\"customer\": \"C1\", \"value\": Decimal(5)}}]\n"
    );
    let w = job("py-fuel", &script);
    w.set_config("python_fuel", whole(300_000_000));
    w.clock.set(T1);
    let g = w.total("C1");
    assert_ne!(g.code, 0, "{}", g.all());
    assert_ne!(g.outcome(), "ok");
    assert!(g.all().contains("E_PY_BUDGET"), "{}", g.all());
    w.clock.set(T2);
    let next = w.total("C1");
    assert_eq!(next.code, 0, "a failure is the evaluator's, not memoised: {}", next.all());
    assert_eq!(next.value(), "5");
}

// =====================================================================================================================
// 7. Determinism

#[test]
fn two_fresh_homes_with_the_same_key_and_clock_give_byte_identical_receipts() {
    let _c = need_component!();
    let mut seen: Vec<Vec<Vec<u8>>> = Vec::new();
    for n in 0..2 {
        let w = World::new(&format!("py-determinism-{n}"), true);
        w.sales();
        w.define_py("local/totals", TOTALS, SIG, &["local/f"]);
        let mut receipts = vec![receipt_of(&w.get(r#"local/f(name: "sales")"#).env).0];
        for c in ["C1", "C2", "C3"] {
            let g = w.total(c);
            assert_eq!(g.code, 0, "{}", g.all());
            receipts.push(receipt_of(&g.env).0);
        }
        seen.push(receipts);
    }
    assert_eq!(seen[0], seen[1], "the same bits in two homes");
}

// =====================================================================================================================
// 8. One instance per evaluation

#[test]
fn a_script_that_changes_builtins_does_not_touch_the_next_job() {
    let _c = need_component!();
    let w = World::new("py-instance", true);
    w.sales();
    let body = |tag: &str| {
        format!(
            "import builtins\nfrom decimal import Decimal\n\n# {tag}\ndef f():\n    n = getattr(builtins, \"datumesh_counter\", 0) + 1\n    builtins.datumesh_counter = n\n    return [{{\"k\": \"n\", \"value\": Decimal(n)}}]\n"
        )
    };
    w.define_py("local/ctr1", &body("one"), KSIG, &["local/f"]);
    w.define_py("local/ctr2", &body("two"), KSIG, &["local/f"]);
    for name in ["local/ctr1", "local/ctr2", "local/ctr1"] {
        w.clock.set(T0);
        let g = w.get(&format!(r#"{name}(k: "n")"#));
        assert_eq!(g.code, 0, "{}", g.all());
        assert_eq!(g.value(), "1", "{name}: a fresh instance, so the counter starts at zero");
    }
}

// =====================================================================================================================
// 9. The component is missing

#[test]
fn a_missing_component_is_a_clear_error_naming_the_checksum_and_the_cache_path() {
    let w = World::new("py-nocomponent", false);
    w.sales();
    w.define_py("local/totals", TOTALS, SIG, &["local/f"]);
    // The sandbox is released on GitHub, so a plain run would download it. With the test switches, point this home at a
    // local address that refuses connections (the failed download's message ends with the cache path, which has the
    // checksum and "components" in it); without them, the same home is offline.
    #[cfg(feature = "test-switches")]
    let (_lock, _base, g) = {
        let lock = download::SANDBOX_BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let base = download::Base::set(&w, &format!("http://127.0.0.1:{port}"));
        let g = w.total("C1");
        (lock, base, g)
    };
    #[cfg(not(feature = "test-switches"))]
    let g = {
        let (code, out, err) = w.run(&["--offline", "get", r#"local/totals(customer: "C1")"#]);
        let env = match out.lines().next() {
            Some(l) if l.starts_with('{') => json::parse(l.as_bytes()).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        Got { code, out, err, env }
    };
    assert_ne!(g.code, 0, "{}", g.all());
    let all = g.all();
    assert!(all.contains(COMPONENT_SHA), "names the checksum: {all}");
    assert!(all.contains("components"), "and where it looks: {all}");
    assert!(all.contains(&w.cache_file().to_string_lossy().into_owned()), "the cache path in full: {all}");
    assert!(!all.contains("panicked"), "{all}");
    assert_ne!(g.outcome(), "ok");
    // Nothing else is hurt: the stored function answers.
    assert_eq!(w.get(r#"local/f(name: "sales")"#).code, 0);
}

#[test]
fn a_component_in_the_cache_that_does_not_hash_to_its_name_is_refused() {
    let w = World::new("py-badcomponent", false);
    w.sales();
    w.define_py("local/totals", TOTALS, SIG, &["local/f"]);
    std::fs::create_dir_all(w.home.join("components")).unwrap();
    std::fs::write(w.cache_file(), b"this is not the component").unwrap();
    let g = w.total("C1");
    assert_ne!(g.code, 0, "{}", g.all());
    assert!(g.all().contains(COMPONENT_SHA), "names the checksum: {}", g.all());
    assert!(!g.all().contains("panicked"), "{}", g.all());
    assert_ne!(g.outcome(), "ok");
}

// =====================================================================================================================
// 10. An extra column's message (D2)

#[test]
fn an_extra_column_is_e_py_output_and_the_message_says_how_to_return_more_than_one_measure() {
    let _c = need_component!();
    let w = job(
        "py-extra-pnl",
        &format!(
            "{ONE_ROW}\ndef f():\n    return [{{\"customer\": \"C1\", \"value\": Decimal(1), \"pnl\": Decimal(2)}}]\n"
        ),
    );
    let g = w.total("C1");
    assert_eq!((g.outcome(), g.code()), ("not_covered".to_string(), "E_PY_OUTPUT".to_string()), "{}", g.all());
    let all = g.all();
    for part in ["pnl", "one value a row", "one function for each", "one long table with the measure as a key"] {
        assert!(all.contains(part), "the detail has {part:?}: {all}");
    }
    // Two extra columns: both names, sorted (whatever order the script gave them in).
    let w = job(
        "py-extra-two",
        &format!(
            "{ONE_ROW}\ndef f():\n    return [{{\"customer\": \"C1\", \"zeta\": 1, \"value\": Decimal(1), \"alpha\": 2}}]\n"
        ),
    );
    let all = w.total("C1").all();
    let (a, z) = (all.find("alpha"), all.find("zeta"));
    assert!(a.is_some() && z.is_some() && a < z, "both names, sorted: {all}");
}

// =====================================================================================================================
// 11. The compiled component's cache (D3)
//
// The first evaluation in a home compiles the component (about a minute) and keeps the compiled form under
// `<home>/components/`, next to `<sha>.wasm`. The file's name is not pinned: it is the new file there that is not the
// `.wasm`.
//
// Assumed seam: the runtime keeps a compiled engine in the process (`COMPILED`, not public), and the tests of one
// binary share the process. The tests defeat it with the environment variable `DATUMESH_PY_FRESH_ENGINE`, whose value
// is a home directory: an evaluation of that home neither takes nor leaves an in-process engine, so it reads the file
// cache or compiles, as a new process would. (The value is the home, so tests running side by side do not meet.)

/// `DATUMESH_PY_FRESH_ENGINE` is one variable for the whole process; the four tests that set it take this lock.
static FRESH_ENGINE_LOCK: Mutex<()> = Mutex::new(());

const WAITING: &str =
    "python: preparing the sandbox for this machine, once only (about a minute); later runs start at once";

impl World {
    /// Makes the next evaluations in this home behave as in a new process.
    fn new_process(&self) {
        std::env::set_var("DATUMESH_PY_FRESH_ENGINE", &self.home);
    }

    /// The files in `components/` that are not the `.wasm`.
    fn compiled_files(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(self.home.join("components"))
            .map(|d| d.map(|e| e.unwrap().path()).collect())
            .unwrap_or_default();
        v.retain(|p| p != &self.cache_file());
        v
    }

    /// A job that evaluates (a function not evaluated before), named by `n`; its answer for C3.
    fn fresh_job(&self, n: u32) -> Got {
        let name = format!("local/cache{n}");
        self.define_py(&name, &format!("{TOTALS}\n# {n}\n"), SIG, &["local/f"]);
        self.clock.set(T1);
        self.get(&format!(r#"{name}(customer: "C3")"#))
    }
}

fn waiting_lines(g: &Got) -> usize {
    g.err.lines().filter(|l| *l == WAITING).count()
}

fn cache_world(name: &str) -> World {
    let w = World::new(name, true);
    w.sales();
    w.new_process();
    w
}

#[test]
fn the_first_evaluation_in_a_fresh_home_says_it_is_preparing_the_sandbox_once() {
    let _lock = FRESH_ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _c = need_component!();
    let w = cache_world("py-cache-line");
    assert!(w.compiled_files().is_empty());
    let g = w.fresh_job(1);
    assert_eq!(g.code, 0, "{}", g.all());
    assert_eq!(g.value(), "100.3");
    assert_eq!(waiting_lines(&g), 1, "the waiting line, exactly once: {}", g.err);
    assert_eq!(w.compiled_files().len(), 1, "the compiled form is kept: {:?}", w.compiled_files());
}

#[test]
fn a_new_process_uses_the_cache_and_starts_at_once() {
    let _lock = FRESH_ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _c = need_component!();
    let w = cache_world("py-cache-used");
    let first = w.fresh_job(1);
    assert_eq!(first.code, 0, "{}", first.all());
    let kept = w.compiled_files();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let bytes = std::fs::read(&kept[0]).unwrap();
    w.new_process();
    let t = std::time::Instant::now();
    let g = w.fresh_job(2);
    let took = t.elapsed();
    assert_eq!(g.code, 0, "{}", g.all());
    assert_eq!(g.value(), "100.3");
    assert_eq!(waiting_lines(&g), 0, "no waiting line: {}", g.err);
    assert!(took < std::time::Duration::from_secs(15), "started at once, took {took:?}");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), bytes, "the cache file is left as it was");
}

#[test]
fn a_damaged_cache_file_is_recompiled_and_replaced() {
    let _lock = FRESH_ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _c = need_component!();
    let w = cache_world("py-cache-damaged");
    assert_eq!(w.fresh_job(1).code, 0);
    let kept = w.compiled_files();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let good = std::fs::read(&kept[0]).unwrap();
    let mut bad = good.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0xff;
    std::fs::write(&kept[0], &bad).unwrap();
    w.new_process();
    let g = w.fresh_job(2);
    assert_eq!(g.code, 0, "{}", g.all());
    assert_eq!(g.value(), "100.3", "the right answer still");
    assert_eq!(waiting_lines(&g), 1, "it recompiled, so it says so again: {}", g.err);
    let now = w.compiled_files();
    assert_eq!(now.len(), 1, "{now:?}");
    let after = std::fs::read(&now[0]).unwrap();
    assert_ne!(after, bad, "the damaged file is replaced");
}

#[test]
fn without_permission_to_write_components_nothing_is_kept_and_every_run_says_it_is_preparing() {
    let _lock = FRESH_ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // Root ignores directory permissions, so the directory could not be made unwritable: skip as root.
    if std::fs::metadata("/proc/self").map(|m| m.uid() == 0).unwrap_or(false) {
        eprintln!("note: running as root, which ignores permissions: this test is skipped");
        return;
    }
    let _c = need_component!();
    let w = cache_world("py-cache-readonly");
    let dir = w.home.join("components");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let results: Vec<Got> = (1..=2)
        .map(|n| {
            w.new_process();
            w.fresh_job(n)
        })
        .collect();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    for g in &results {
        assert_eq!(g.code, 0, "{}", g.all());
        assert_eq!(g.value(), "100.3");
        assert_eq!(waiting_lines(g), 1, "the line appears every time: {}", g.err);
    }
    assert!(w.compiled_files().is_empty(), "nothing could be kept: {:?}", w.compiled_files());
}

// =====================================================================================================================
// 12. `datumesh run <name>` (owner: "run, and get still runs it")
//
// `run` runs a Python function's job on purpose and shows its result:
//   written:  stdout `run <name>: <n> rows written in <secs> s, fuel used <n>, as of <asof>` (secs: two decimals), exit 0;
//   current:  stdout `run <name>: <n> rows are current as of <asof>; nothing to run`, exit 0, nothing evaluated or stored;
//   a fault:  stderr `run <name>: <code>: <detail> (no rows written; the fault is kept until an input changes)`, exit 1;
//             the fault is memoised, so a second `run` prints the same line without evaluating;
//   a failure (E_PY_TRAP, E_PY_BUDGET): exit 1 with the code and the detail; a second `run` evaluates again;
//   a name that is not a Python function: exit 2, `run: <name> is not a Python function`.
// "Without evaluating" is seen as the other tests see it: the component is taken away, or the clock's stamps stay.

/// What a `run` line says in place of `, as of <asof>` when the job reads nothing.
const NO_TIME_TAIL: &str = "; they do not depend on the time (the job reads nothing)";

/// `run <name>: <n> rows written in <secs> s, fuel used <n>, as of <asof>` taken apart: (n, fuel, asof).
/// For a job that reads nothing the tail is `; they do not depend on the time (the job reads nothing)`; asof is "".
fn parse_written(line: &str, name: &str) -> (u64, u64, String) {
    let rest = line.strip_prefix(&format!("run {name}: ")).unwrap_or_else(|| panic!("a `run {name}: ` line: {line:?}"));
    let (n, rest) = rest.split_once(" rows written in ").unwrap_or_else(|| panic!("rows written: {line:?}"));
    let (secs, rest) = rest.split_once(" s, fuel used ").unwrap_or_else(|| panic!("secs and fuel: {line:?}"));
    if let Some((fuel, "")) = rest.split_once(NO_TIME_TAIL) {
        // A job that reads nothing does not depend on the time: the line says so in place of an asof.
        return (n.parse().unwrap(), fuel.parse().unwrap(), String::new());
    }
    let (fuel, asof) = rest.split_once(", as of ").unwrap_or_else(|| panic!("fuel and asof: {line:?}"));
    let (whole_part, frac) = secs.split_once('.').unwrap_or_else(|| panic!("secs has a point: {line:?}"));
    assert!(!whole_part.is_empty() && whole_part.bytes().all(|b| b.is_ascii_digit()), "secs is a number: {line:?}");
    assert!(frac.len() == 2 && frac.bytes().all(|b| b.is_ascii_digit()), "secs has two decimals: {line:?}");
    assert!(!asof.is_empty() && asof.starts_with("20") && !asof.contains(' '), "an asof: {line:?}");
    (n.parse().unwrap(), fuel.parse().unwrap(), asof.to_string())
}

/// `run <name>: <n> rows are current as of <asof>; nothing to run` taken apart: (n, asof).
fn parse_current(line: &str, name: &str) -> (u64, String) {
    let rest = line.strip_prefix(&format!("run {name}: ")).unwrap_or_else(|| panic!("a `run {name}: ` line: {line:?}"));
    let (n, rest) = rest.split_once(" rows are current as of ").unwrap_or_else(|| panic!("rows are current: {line:?}"));
    let asof = rest.strip_suffix("; nothing to run").unwrap_or_else(|| panic!("nothing to run: {line:?}"));
    assert!(!asof.is_empty() && asof.starts_with("20") && !asof.contains(' '), "an asof: {line:?}");
    (n.parse().unwrap(), asof.to_string())
}

const OWED_SIG: &str = r#"{"args": {"customer": {"type": "string", "valid": false}}, "order": ["customer"], "returns": {"type": "number", "unit": "EUR"}}"#;
const OWED_CUSTOMERS: [&str; 4] = ["Acme", "Birch", "Cedar", "Delta"];

fn ledger_csv() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/python-p1/ledger.csv")).unwrap()
}

/// A home with the ledger and `local/owed` defined (the stop-2 job: four rows), clock at T0, nothing computed.
fn owed_world(name: &str) -> World {
    let w = World::new(name, true);
    w.import_file("local/ledger", &["name=ledger"], &ledger_csv());
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/python-p1/stop2.py");
    let (code, out, err) = w.run(&[
        "define",
        "local/owed",
        "--python",
        &script.to_string_lossy(),
        "--signature",
        OWED_SIG,
        "--input",
        "local/ledger",
    ]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    w
}

fn owed(w: &World, c: &str) -> Got {
    w.get(&format!(r#"local/owed(customer: "{c}")"#))
}

fn one_line(out: &str) -> &str {
    assert_eq!(out.lines().count(), 1, "exactly one line on stdout: {out:?}");
    out.lines().next().unwrap()
}

#[test]
fn run_of_a_table_not_yet_computed_stores_every_row_and_get_then_answers_from_the_store() {
    let _c = need_component!();
    let w = owed_world("py-run-fresh");
    w.clock.set(T1);
    let (code, out, err) = w.run(&["run", "local/owed"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let (rows, _fuel, asof) = parse_written(one_line(&out), "local/owed");
    assert_eq!(rows, 4, "{out}");
    assert!(!asof.is_empty());
    // Every row is stored: get answers with the component gone and the clock moved on, with the run's stamps.
    w.unlink_component();
    w.clock.set(T2);
    let mut by_run = Vec::new();
    for c in OWED_CUSTOMERS {
        let g = owed(&w, c);
        assert_eq!(g.code, 0, "{c}: {}", g.all());
        assert_eq!(g.outcome(), "ok", "{c}");
        assert!(s(&g.receipt(), "issued").starts_with("2026-11-01"), "{c}: stored by the run at T1");
        by_run.push(receipt_of(&g.env).0);
        w.verifies(&g.receipt());
    }
    // The receipts are the ones a get-triggered evaluation stores in a second fresh home (same key, same clock).
    let w2 = owed_world("py-run-fresh-get");
    w2.clock.set(T1);
    let mut by_get = Vec::new();
    for c in OWED_CUSTOMERS {
        let g = owed(&w2, c);
        assert_eq!(g.code, 0, "{c}: {}", g.all());
        by_get.push(receipt_of(&g.env).0);
    }
    assert_eq!(by_run, by_get, "run and get store the same bits");
}

#[test]
fn run_of_a_table_that_is_current_evaluates_nothing_and_stores_nothing() {
    let _c = need_component!();
    let w = owed_world("py-run-current");
    w.clock.set(T1);
    let (code, out, err) = w.run(&["run", "local/owed"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let (_, _, asof) = parse_written(one_line(&out), "local/owed");
    let before: Vec<Vec<u8>> = OWED_CUSTOMERS.iter().map(|c| receipt_of(&owed(&w, c).env).0).collect();
    // Nothing to run, at the same clock and later; with the component gone nothing could be evaluated.
    w.unlink_component();
    for now in [T1, T2] {
        w.clock.set(now);
        let (code, out, err) = w.run(&["run", "local/owed"]);
        assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
        let (rows, current_asof) = parse_current(one_line(&out), "local/owed");
        assert_eq!(rows, 4, "{out}");
        if now == T1 {
            assert_eq!(current_asof, asof, "current as of the run's own asof");
        }
    }
    let after: Vec<Vec<u8>> = OWED_CUSTOMERS.iter().map(|c| receipt_of(&owed(&w, c).env).0).collect();
    assert_eq!(before, after, "nothing was stored");
    // A get that computed the table makes it current too.
    let w2 = owed_world("py-run-current-by-get");
    w2.clock.set(T1);
    assert_eq!(owed(&w2, "Acme").code, 0);
    let (code, out, err) = w2.run(&["run", "local/owed"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(parse_current(one_line(&out), "local/owed").0, 4, "{out}");
}

/// A job whose first key is the zero of its type (0, or the empty string) is a table that really holds that row:
/// `run` runs it, a second `run` says "current", and the row holds what the script returned.
fn run_of_a_job_whose_first_key_is_zero(name: &str, key_type: &str, key_cell: &str, other_cell: &str, call: &str) {
    let w = World::new(name, true);
    w.import_file("local/ledger", &["name=ledger"], &ledger_csv());
    let sig = format!(
        r#"{{"args": {{"k": {{"type": "{key_type}", "valid": false}}}}, "order": ["k"], "returns": {{"type": "number", "unit": "1"}}}}"#
    );
    let other_cell =
        if other_cell.is_empty() { String::new() } else { format!(", {{\"k\": {other_cell}, \"value\": Decimal(7)}}") };
    let n_rows = if other_cell.is_empty() { 1 } else { 2 };
    let script = format!(
        "from decimal import Decimal\nimport datumesh\n\n\ndef f():\n    datumesh.file(\"local/ledger\", name=\"ledger\")\n    return [{{\"k\": {key_cell}, \"value\": Decimal(42)}}{other_cell}]\n"
    );
    w.define_py("local/zero", &script, &sig, &["local/ledger"]);
    w.clock.set(T1);
    let (code, out, err) = w.run(&["run", "local/zero"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let (rows, _, _) = parse_written(one_line(&out), "local/zero");
    assert_eq!(rows, n_rows, "{out}");
    w.clock.set(T2);
    let (code, out, err) = w.run(&["run", "local/zero"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(parse_current(one_line(&out), "local/zero").0, n_rows, "{out}");
    // The row with the zero key is stored, with the value the script returned; the component is gone, so it is read.
    w.unlink_component();
    let g = w.get(call);
    assert_eq!(g.code, 0, "{}", g.all());
    assert_eq!(g.outcome(), "ok", "{}", g.all());
    assert_eq!(g.value(), "42", "{}", g.all());
    assert!(s(&g.receipt(), "issued").starts_with("2026-11-01"), "stored by the first run: {}", g.all());
}

#[test]
fn run_of_a_job_whose_first_key_is_the_integer_0_runs_and_the_second_run_is_current() {
    let _c = need_component!();
    run_of_a_job_whose_first_key_is_zero("py-run-key-int0", "integer", "0", "1", "local/zero(k: 0)");
}

#[test]
fn run_of_a_job_whose_only_row_has_the_integer_key_0_runs_and_the_second_run_is_current() {
    let _c = need_component!();
    run_of_a_job_whose_first_key_is_zero("py-run-key-only0", "integer", "0", "", "local/zero(k: 0)");
}

#[test]
fn run_of_a_job_whose_first_key_is_the_empty_string_runs_and_the_second_run_is_current() {
    let _c = need_component!();
    run_of_a_job_whose_first_key_is_zero("py-run-key-empty", "string", "\"\"", "\"x\"", r#"local/zero(k: "")"#);
}

#[test]
fn run_of_a_job_that_reads_nothing_says_it_does_not_depend_on_the_time_and_stores_the_zero_stamps() {
    let _c = need_component!();
    let w = World::new("py-run-reads-nothing", true);
    let sig = r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;
    let script = format!("{ONE_ROW}\ndef f():\n    return [{{\"k\": \"a\", \"value\": Decimal(1)}}, {{\"k\": \"b\", \"value\": Decimal(2)}}]\n");
    w.define_py("local/nothing", &script, sig, &[]);
    w.clock.set(T1);
    let (code, out, err) = w.run(&["run", "local/nothing"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let line = one_line(&out);
    let rest = line.strip_prefix("run local/nothing: 2 rows written in ").unwrap_or_else(|| panic!("{line:?}"));
    let rest = rest
        .strip_suffix("; they do not depend on the time (the job reads nothing)")
        .unwrap_or_else(|| panic!("{line:?}"));
    let (secs, fuel) = rest.split_once(" s, fuel used ").unwrap_or_else(|| panic!("{line:?}"));
    let (whole_part, frac) = secs.split_once('.').unwrap_or_else(|| panic!("{line:?}"));
    assert!(!whole_part.is_empty() && whole_part.bytes().all(|b| b.is_ascii_digit()) && frac.len() == 2, "{line:?}");
    assert!(frac.bytes().all(|b| b.is_ascii_digit()) && fuel.parse::<u64>().is_ok(), "{line:?}");
    assert_eq!(parse_written(line, "local/nothing"), (2, fuel.parse().unwrap(), String::new()));
    // A second run: current, with no time in the line, and nothing to run.
    w.clock.set(T2);
    let (code, out, err) = w.run(&["run", "local/nothing"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(
        one_line(&out),
        "run local/nothing: 2 rows are current; they do not depend on the time (the job reads nothing); nothing to run"
    );
    // The stored receipts carry the zero time (SPEC 8), and a get gives the same receipt byte for byte.
    let zero = "0001-01-01T00:00:00.000000Z";
    for k in ["a", "b"] {
        let call = format!(r#"local/nothing(k: "{k}")"#);
        let g = w.get(&call);
        assert_eq!(g.code, 0, "{}", g.all());
        assert_eq!(g.outcome(), "ok", "{}", g.all());
        assert_eq!(s(&g.receipt(), "asof"), zero, "{k}");
        assert_eq!(s(&g.receipt(), "tx"), zero, "{k}");
        let again = w.get(&call);
        assert_eq!(receipt_of(&g.env).0, receipt_of(&again.env).0, "{k}: the same receipt, byte for byte");
        w.verifies(&g.receipt());
    }
}

#[test]
fn run_after_an_input_has_changed_evaluates_again() {
    let _c = need_component!();
    let w = owed_world("py-run-changed");
    w.clock.set(T1);
    let (code, out, err) = w.run(&["run", "local/owed"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    parse_written(one_line(&out), "local/owed");
    let before = receipt_of(&owed(&w, "Delta").env).0;
    // The ledger changes (Delta's last line: 3 units become 4), a new cell of the input.
    w.clock.set(T2);
    w.import_file(
        "local/ledger",
        &["name=ledger"],
        &ledger_csv().replace("Delta,2026-03-21,3,", "Delta,2026-03-21,4,"),
    );
    let (code, out, err) = w.run(&["run", "local/owed"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let (rows, _, _) = parse_written(one_line(&out), "local/owed");
    assert_eq!(rows, 4, "{out}");
    let g = owed(&w, "Delta");
    assert_eq!(g.code, 0, "{}", g.all());
    assert!(s(&g.receipt(), "issued").starts_with("2026-11-02"), "evaluated again at T2: {}", g.all());
    assert_ne!(receipt_of(&g.env).0, before, "the row was written again");
}

#[test]
fn run_of_a_fault_exits_1_names_it_and_a_second_run_does_not_evaluate() {
    let _c = need_component!();
    let w = job("py-run-fault", "def f():\n    raise ValueError(\"boom\")\n");
    w.clock.set(T1);
    let (code, out, err) = w.run(&["run", "local/totals"]);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(out.is_empty(), "nothing on stdout: {out:?}");
    let line =
        err.lines().find(|l| l.starts_with("run local/totals: ")).unwrap_or_else(|| panic!("the run line: {err}"));
    assert!(line.starts_with("run local/totals: E_PY_RAISED: "), "{line}");
    assert!(line.contains("ValueError: boom"), "{line}");
    assert!(line.ends_with(" (no rows written; the fault is kept until an input changes)"), "{line}");
    // The fault is kept: with the component gone, and the clock moved, the same line, so nothing was evaluated.
    w.unlink_component();
    w.clock.set(T2);
    let (code2, out2, err2) = w.run(&["run", "local/totals"]);
    assert_eq!(code2, 1, "stdout: {out2}\nstderr: {err2}");
    assert!(err2.lines().any(|l| l == line), "the same line again: {err2:?} vs {line:?}");
}

/// A failure is the evaluator's: `run` exits 1 with the code and the detail, and a second `run` evaluates again
/// (here the script is fine at the second clock, so the evaluation shows in the "rows written" line).
fn run_of_a_failure(name: &str, script: &str, code_word: &str, fuel: Option<u64>) {
    let w = job(name, script);
    if let Some(f) = fuel {
        w.set_config("python_fuel", whole(f));
    }
    w.clock.set(T1);
    let (code, out, err) = w.run(&["run", "local/totals"]);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    let line =
        err.lines().find(|l| l.starts_with("run local/totals: ")).unwrap_or_else(|| panic!("the run line: {err}"));
    assert!(line.contains(code_word), "{line}");
    assert!(line.len() > "run local/totals: ".len() + code_word.len() + 2, "a detail follows the code: {line}");
    assert!(!line.contains("the fault is kept"), "a failure is not kept: {line}");
    w.clock.set(T2);
    let (code, out, err) = w.run(&["run", "local/totals"]);
    assert_eq!(code, 0, "evaluated again, and now fine: stdout: {out}\nstderr: {err}");
    let (rows, _, _) = parse_written(one_line(&out), "local/totals");
    assert_eq!(rows, 1, "{out}");
}

#[test]
fn run_of_a_trap_exits_1_and_a_second_run_evaluates_again() {
    let _c = need_component!();
    let script = format!(
        "{ONE_ROW}import numpy as np\n\n\ndef f():\n    if datumesh.asof().startswith(\"2026-11-01\"):\n        np.fft.fft(np.ones(16777213))\n    return [{{\"customer\": \"C1\", \"value\": Decimal(7)}}]\n"
    );
    run_of_a_failure("py-run-trap", &script, "E_PY_TRAP", None);
}

#[test]
fn run_of_an_exhausted_budget_exits_1_and_a_second_run_evaluates_again() {
    let _c = need_component!();
    let script = format!(
        "{ONE_ROW}\ndef f():\n    if datumesh.asof().startswith(\"2026-11-01\"):\n        while True:\n            pass\n    return [{{\"customer\": \"C1\", \"value\": Decimal(5)}}]\n"
    );
    run_of_a_failure("py-run-budget", &script, "E_PY_BUDGET", Some(300_000_000));
}

#[test]
fn run_of_a_name_that_is_not_a_python_function_exits_2() {
    let w = World::new("py-run-notpy", false);
    w.sales();
    let (code, out, err) = w.run(&["run", "local/f"]);
    assert_eq!(code, 2, "stdout: {out}\nstderr: {err}");
    assert!(format!("{out}{err}").lines().any(|l| l == "run: local/f is not a Python function"), "{out}{err}");
}

#[test]
fn the_help_lists_run() {
    let w = World::new("py-run-help", false);
    let (code, out, err) = w.run(&["--help"]);
    let all = format!("{out}{err}");
    assert!(code == 0 || code == 2, "{all}");
    assert!(
        all.lines().any(|l| l.trim() == "run <name>   run a Python function's job now and store its rows"),
        "the help has the run line: {all}"
    );
}

// =====================================================================================================================
// 13. Downloading the sandbox (a GitHub release asset)
//
// The address is `https://github.com/datumesh-com/datumesh-python-sandbox/releases/download/sha256-<64 hex>/sandbox.wasm`.
// The tests point the base at a local HTTP server with `DATUMESH_TEST_SANDBOX_BASE=<home dir>=http://127.0.0.1:<port>` (home-scoped) (so the
// file is `<base>/sha256-<hex>/sandbox.wasm`); the variable is read only in a build with the cargo feature
// `test-switches`, which is why these tests are gated on it.
//
// In a home with no component the first evaluation downloads it, checks it against the function's sandbox_checksum,
// keeps it as `components/<hex>.wasm`, and says once on stderr
// `python: downloading the sandbox (<n> MB) from <url>; it is checked against the function's sandbox_checksum, sha256:<hex>`.
// A served file with another hash: failure `E_PY_SANDBOX_CHECKSUM`, both sums in the detail, nothing kept in
// `components/`. A server that is down: a failure naming the URL; a later run with the server up succeeds.
// `--offline`: nothing is downloaded; the answer says the sandbox is not in the cache and names the path.
//
// The switch applies only to evaluations of the home it names; every other home behaves as in a release build (it goes
// to github.com, which fails with no network). The variable is one per process, so the download tests take
// `SANDBOX_BASE_LOCK` among themselves; the other tests never see the server.

#[cfg(feature = "test-switches")]
mod download {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};

    pub(super) static SANDBOX_BASE_LOCK: Mutex<()> = Mutex::new(());

    /// Sets `DATUMESH_TEST_SANDBOX_BASE` for its lifetime.
    pub(super) struct Base;
    impl Base {
        /// The switch is home-scoped, like DATUMESH_PY_FRESH_ENGINE: `<home dir>=<base url>`; every other home is as in a release.
        pub(super) fn set(w: &World, url: &str) -> Base {
            std::env::set_var("DATUMESH_TEST_SANDBOX_BASE", format!("{}={url}", w.home.display()));
            Base
        }
    }
    impl Drop for Base {
        fn drop(&mut self) {
            std::env::remove_var("DATUMESH_TEST_SANDBOX_BASE");
        }
    }

    /// A local HTTP server of one file at `/sha256-<hex>/sandbox.wasm`; every other path is 404.
    struct Server {
        addr: SocketAddr,
        body: Arc<Mutex<Vec<u8>>>,
        seen: Arc<Mutex<Vec<String>>>,
        stop: Arc<AtomicBool>,
    }

    impl Server {
        fn start(port: u16, body: Vec<u8>) -> Server {
            let l = TcpListener::bind(("127.0.0.1", port)).unwrap();
            l.set_nonblocking(true).unwrap();
            let addr = l.local_addr().unwrap();
            let body = Arc::new(Mutex::new(body));
            let seen = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let (b, sn, st) = (body.clone(), seen.clone(), stop.clone());
            std::thread::spawn(move || {
                while !st.load(Ordering::Relaxed) {
                    match l.accept() {
                        Ok((c, _)) => {
                            let (b, sn) = (b.clone(), sn.clone());
                            std::thread::spawn(move || serve(c, &b, &sn));
                        }
                        Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
                    }
                }
            });
            Server { addr, body, seen, stop }
        }
        fn base(&self) -> String {
            format!("http://{}", self.addr)
        }
        fn set_body(&self, body: Vec<u8>) {
            *self.body.lock().unwrap() = body;
        }
        fn requests(&self) -> Vec<String> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    fn serve(mut c: TcpStream, body: &Mutex<Vec<u8>>, seen: &Mutex<Vec<String>>) {
        c.set_nonblocking(false).unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            match c.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
        }
        let text = String::from_utf8_lossy(&head).into_owned();
        let mut first = text.lines().next().unwrap_or("").split(' ');
        let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or("").to_string());
        seen.lock().unwrap().push(format!("{method} {path}"));
        let want = format!("/sha256-{COMPONENT_SHA}/sandbox.wasm");
        if path != want {
            let _ = c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        let body = body.lock().unwrap().clone();
        let _ = c.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/wasm\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .as_bytes(),
        );
        if method != "HEAD" {
            let _ = c.write_all(&body);
        }
    }

    fn component_bytes(path: &Path) -> Vec<u8> {
        std::fs::read(path).unwrap()
    }

    fn download_line(url: &str, mb: u64) -> String {
        format!(
            "python: downloading the sandbox ({mb} MB) from {url}; it is checked against the function's sandbox_checksum, sha256:{COMPONENT_SHA}"
        )
    }

    fn url_of(base: &str) -> String {
        format!("{base}/sha256-{COMPONENT_SHA}/sandbox.wasm")
    }

    /// A home with no component in its cache, the sales file and the totals job defined.
    fn bare_world(name: &str) -> World {
        let w = World::new(name, false);
        w.sales();
        w.define_py("local/totals", TOTALS, SIG, &["local/f"]);
        w.clock.set(T1);
        w
    }

    /// The files left in `components/` (the directory may not exist).
    fn kept(w: &World) -> Vec<PathBuf> {
        std::fs::read_dir(w.home.join("components")).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default()
    }

    #[test]
    fn the_first_evaluation_in_a_home_without_the_component_downloads_checks_and_keeps_it() {
        let _lock = SANDBOX_BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let src = need_component!();
        let bytes = component_bytes(&src);
        let mb = (bytes.len() as f64 / 1e6).round() as u64;
        assert_eq!(mb, 80, "the test component is 80 MB");
        let server = Server::start(0, bytes.clone());
        let w = bare_world("py-dl-ok");
        let _base = Base::set(&w, &server.base());
        assert!(!w.cache_file().exists());
        let g = w.total("C3");
        assert_eq!(g.code, 0, "{}", g.all());
        assert_eq!(g.value(), "100.3");
        let line = download_line(&url_of(&server.base()), mb);
        assert_eq!(g.err.lines().filter(|l| *l == line).count(), 1, "the download line, exactly once: {}", g.err);
        assert_eq!(server.requests(), vec![format!("GET /sha256-{COMPONENT_SHA}/sandbox.wasm")]);
        let held = std::fs::read(w.cache_file()).unwrap();
        assert_eq!(sha_hex(&held), COMPONENT_SHA, "kept as components/<hex>.wasm, checked");
        assert_eq!(held.len(), bytes.len());
        // Kept: the next evaluation in this home does not download again.
        w.clock.set(T2);
        w.define_py("local/totals2", &format!("{TOTALS}\n# two\n"), SIG, &["local/f"]);
        let again = w.get(r#"local/totals2(customer: "C3")"#);
        assert_eq!(again.code, 0, "{}", again.all());
        assert!(!again.err.contains("downloading the sandbox"), "{}", again.err);
        assert_eq!(server.requests().len(), 1, "{:?}", server.requests());
    }

    #[test]
    fn a_served_file_with_the_wrong_hash_is_refused_not_memoised_and_not_kept() {
        let _lock = SANDBOX_BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let src = need_component!();
        let wrong = b"\0asm this is not the sandbox".to_vec();
        let wrong_sha = sha_hex(&wrong);
        let server = Server::start(0, wrong);
        let w = bare_world("py-dl-wrong");
        let _base = Base::set(&w, &server.base());
        let g = w.total("C3");
        assert_ne!(g.code, 0, "{}", g.all());
        assert_eq!(g.outcome(), "error", "a failure, not a fault: {}", g.all());
        assert!(g.all().contains("E_PY_SANDBOX_CHECKSUM"), "{}", g.all());
        assert!(g.all().contains(COMPONENT_SHA), "names the expected sum: {}", g.all());
        assert!(g.all().contains(&wrong_sha), "and the sum it got: {}", g.all());
        assert!(!g.all().contains("panicked"), "{}", g.all());
        assert!(kept(&w).is_empty(), "nothing is kept in components/: {:?}", kept(&w));
        // Not memoised: with the right file served, the next answer is computed.
        server.set_body(component_bytes(&src));
        w.clock.set(T2);
        let next = w.total("C3");
        assert_eq!(next.code, 0, "{}", next.all());
        assert_eq!(next.value(), "100.3");
        assert_eq!(sha_hex(&std::fs::read(w.cache_file()).unwrap()), COMPONENT_SHA);
    }

    #[test]
    fn a_server_that_is_down_is_a_failure_naming_the_url_and_a_later_run_succeeds() {
        let _lock = SANDBOX_BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let src = need_component!();
        // A port nothing listens on.
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let base = format!("http://127.0.0.1:{port}");
        let w = bare_world("py-dl-down");
        let _base = Base::set(&w, &base);
        let g = w.total("C3");
        assert_ne!(g.code, 0, "{}", g.all());
        assert_eq!(g.outcome(), "error", "{}", g.all());
        assert!(g.all().contains(&url_of(&base)), "names the URL: {}", g.all());
        assert!(!g.all().contains("panicked"), "{}", g.all());
        assert!(kept(&w).is_empty(), "{:?}", kept(&w));
        // The server comes up on that port: the same function, asked again, succeeds.
        let server = Server::start(port, component_bytes(&src));
        w.clock.set(T2);
        let next = w.total("C3");
        assert_eq!(next.code, 0, "{}", next.all());
        assert_eq!(next.value(), "100.3");
        assert_eq!(server.requests().len(), 1, "{:?}", server.requests());
    }

    #[test]
    fn offline_downloads_nothing_and_says_the_sandbox_is_not_in_the_cache() {
        let _lock = SANDBOX_BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let src = need_component!();
        let server = Server::start(0, component_bytes(&src));
        let w = bare_world("py-dl-offline");
        let _base = Base::set(&w, &server.base());
        let (code, out, err) = w.run(&["--offline", "get", r#"local/totals(customer: "C3")"#]);
        let all = format!("{out}\n{err}");
        assert_ne!(code, 0, "{all}");
        assert!(all.contains("not in the cache"), "says so: {all}");
        assert!(all.contains(&w.cache_file().to_string_lossy().into_owned()), "names the path: {all}");
        assert!(!all.contains("downloading the sandbox"), "{all}");
        assert!(!all.contains("panicked"), "{all}");
        assert!(server.requests().is_empty(), "nothing was asked of the server: {:?}", server.requests());
        assert!(kept(&w).is_empty(), "{:?}", kept(&w));
    }

    #[test]
    fn the_download_goes_only_to_the_one_fixed_place() {
        let _lock = SANDBOX_BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let src = need_component!();
        let server = Server::start(0, component_bytes(&src));
        let other = Server::start(0, component_bytes(&src));
        let w = bare_world("py-dl-fixed");
        let _base = Base::set(&w, &server.base());
        // A descriptor with an unknown member in `code` that names a URL: refused E_SCHEMA by core, or else ignored.
        let sig = json::parse(SIG.as_bytes()).unwrap();
        let text = format!(
            r#"{{"code": {{"body": {}, "lang": "python", "sandbox_checksum": "sha256:{COMPONENT_SHA}", "sandbox_url": "{}/x.wasm"}}, "inputs": ["local.invalid/f"], "signature": {}}}"#,
            q(TOTALS),
            other.base(),
            jcs(&sig)
        );
        let p = w.file("withurl.json", &text);
        let (code, out, err) = w.run(&["define", "local/withurl", "--descriptor", &p]);
        assert_ne!(code, 0, "an unknown member in code is refused: {out}{err}");
        assert!(format!("{out}{err}").contains("E_SCHEMA"), "E_SCHEMA: {out}{err}");
        // config.json with a URL-like member of any name: config refuses unknown members, so the URL is never read.
        let config = w.home.join("config.json");
        let original = std::fs::read(&config).unwrap();
        for k in ["sandbox_url", "sandbox_base", "url", "sandbox"] {
            w.set_config(k, Value::String(format!("{}/x.wasm", other.base())));
            let (code, out, err) = w.run(&["get", r#"local/totals(customer: "C3")"#]);
            assert_ne!(code, 0, "{k}: an unknown config member is refused: {out}{err}");
            assert!(format!("{out}{err}").contains("unknown member"), "{k}: {out}{err}");
            std::fs::write(&config, &original).unwrap();
        }
        let g = w.total("C3");
        assert_eq!(g.code, 0, "{}", g.all());
        assert_eq!(g.value(), "100.3");
        assert_eq!(server.requests(), vec![format!("GET /sha256-{COMPONENT_SHA}/sandbox.wasm")]);
        assert!(other.requests().is_empty(), "the second server saw nothing: {:?}", other.requests());
    }
}
