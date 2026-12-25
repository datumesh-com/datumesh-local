//! The engine's [`Runtime`] for `lang: python`, in column mode.
//!
//! The engine asks for one cell at a time; a Python function computes its whole table at once. So `evaluate` keeps the
//! table an evaluation of the body made (in memory, per function hash) and answers each cell from it: the first cell asked
//! runs the body and tells the engine the table's other rows (`datumesh_engine::also_computed`), which the engine then answers in
//! the same request, at the same asof, each from the table: one run of the body stores every row (0.7.1; before, each
//! other row was a request of its own, which read every slice again). Each cell's `inputs` are the reads the body made:
//! for every other row they are made again through the engine's `Inputs` (the table's recorded reads are replayed, and
//! the table is used only when each read still gives what it gave; in the one request they are read once), so every
//! row's receipt lists the lineage and a changed input makes the whole table stale.
//!
//! A fault (a property of the function and its inputs) is kept the same way, in a file beside the store, so it is
//! answered again, with the same reads replayed, with no component and no run. A failure (trap, fuel) is kept nowhere.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use datumesh_core::json::{self, Value};
use datumesh_core::{sha256_hex, Arg, Args, Cell, Fault, FunctionDescriptor, Scalar, Type};
use datumesh_engine::{Budget, EvalError, Inputs, Pattern, Runtime, SlicePattern};

use super::host::{Finished, Prepared, Request, Response};
use super::{sandbox_ref, RunReport, RunResult, COMPONENT_SHA256};
use crate::fetch::note;

/// The process's compiled components, by checksum: compiling takes long, and a test or a server runs many evaluations.
static COMPILED: Mutex<Option<HashMap<String, Arc<Prepared>>>> = Mutex::new(None);

/// A gate call an evaluation made, with what it gave (a receipt hash, a members hash, or the asof).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Read {
    kind: String,
    name: String,
    args: String,
    digest: String,
}

enum Outcome {
    /// The rows, in the order returned, and their index by key (the lexical forms of the arguments, by name).
    Table {
        rows: Vec<(Args, Scalar)>,
        index: HashMap<Vec<String>, usize>,
    },
    Fault {
        fault: Fault,
        detail: String,
    },
}

/// What one evaluation of the body gave, and the reads it rests on.
struct Entry {
    reads: Vec<Read>,
    /// Set when the evaluation read the asof: the entry holds for that asof only.
    asof: Option<String>,
    outcome: Outcome,
}

/// The runtime of `lang: python`.
pub(crate) struct PythonRuntime {
    /// `<data dir>/components`: where the component is looked for.
    components: PathBuf,
    /// `<data dir>/python-faults`: the faults kept.
    faults: PathBuf,
    /// This machine's host: `local/` in a script's names.
    host: String,
    fuel: u64,
    /// The home: `--offline` downloads nothing; the download's timeouts are the configured one.
    offline: bool,
    timeout: std::time::Duration,
    tables: Mutex<HashMap<String, Arc<Entry>>>,
}

impl PythonRuntime {
    pub(crate) fn new(config: &crate::Config) -> PythonRuntime {
        PythonRuntime {
            components: config.data_dir.join("components"),
            faults: config.data_dir.join("python-faults"),
            host: config.host.clone(),
            fuel: config.python_fuel,
            offline: config.offline,
            timeout: config.timeout,
            tables: Mutex::new(HashMap::new()),
        }
    }

    fn cache_path(&self) -> PathBuf {
        self.components.join(format!("{COMPONENT_SHA256}.wasm"))
    }

    /// The component, read from the cache, checked against its hash and compiled (once per process).
    fn prepared(&self) -> Result<Arc<Prepared>, String> {
        let path = self.cache_path();
        let home = self.components.parent().unwrap_or(&self.components);
        let not_there = |e: &std::io::Error, then: &str| {
            format!(
                "E_PY_COMPONENT: the Python sandbox sha256:{COMPONENT_SHA256} is not in the cache ({e}); {then}place the file at {}",
                path.display()
            )
        };
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !self.offline => {
                if let Err(f) =
                    super::download::fetch(home, COMPONENT_SHA256, &path, self.timeout, &|l| super::notice(l))
                {
                    return Err(match f.code {
                        "E_PY_SANDBOX_CHECKSUM" => format!("{}: {}", f.code, f.detail),
                        _ => format!(
                            "{}: {}; it is not in the cache, so place the file at {}",
                            f.code,
                            f.detail,
                            path.display()
                        ),
                    });
                }
                std::fs::read(&path).map_err(|e| not_there(&e, ""))?
            }
            Err(e) => return Err(not_there(&e, if self.offline { "this home is offline; " } else { "" })),
        };
        let got = sha256_hex(&bytes);
        if got != COMPONENT_SHA256 {
            return Err(format!(
                "E_PY_COMPONENT: {} does not hash to its name: it is sha256:{got}, the build needs sha256:{COMPONENT_SHA256}",
                path.display()
            ));
        }
        // Test switch (cargo feature `test-switches`, never in a release): for the home named by DATUMESH_PY_FRESH_ENGINE no engine is taken from or left in the process,
        // as in a new process (the compiled file in the home is still read).
        #[cfg(feature = "test-switches")]
        let fresh = std::env::var_os("DATUMESH_PY_FRESH_ENGINE").is_some_and(|h| std::path::Path::new(&h) == home);
        #[cfg(not(feature = "test-switches"))]
        let fresh = false;
        let prepare = || {
            super::host::prepare(home, COMPONENT_SHA256, &bytes, &mut || super::notice(super::WAITING)).map(Arc::new)
        };
        if fresh {
            return prepare();
        }
        let mut cache = COMPILED.lock().unwrap_or_else(|p| p.into_inner());
        let map = cache.get_or_insert_with(HashMap::new);
        if let Some(p) = map.get(COMPONENT_SHA256) {
            return Ok(p.clone());
        }
        let p = prepare()?;
        map.insert(COMPONENT_SHA256.to_string(), p.clone());
        Ok(p)
    }

    fn cached(&self, fn_hash: &str) -> Option<Arc<Entry>> {
        if let Some(e) = self.tables.lock().unwrap_or_else(|p| p.into_inner()).get(fn_hash) {
            return Some(e.clone());
        }
        let e = Arc::new(load_fault(&self.faults.join(format!("{fn_hash}.json")))?);
        self.tables.lock().unwrap_or_else(|p| p.into_inner()).insert(fn_hash.to_string(), e.clone());
        Some(e)
    }

    fn keep(&self, fn_hash: &str, entry: &Arc<Entry>) {
        self.tables.lock().unwrap_or_else(|p| p.into_inner()).insert(fn_hash.to_string(), entry.clone());
        if let Outcome::Fault { .. } = entry.outcome {
            let _ = std::fs::create_dir_all(&self.faults);
            let _ = std::fs::write(self.faults.join(format!("{fn_hash}.json")), fault_json(entry));
        }
    }
}

fn fault_json(e: &Entry) -> Vec<u8> {
    let Outcome::Fault { fault, detail } = &e.outcome else { return Vec::new() };
    let s = |t: &str| Value::String(t.to_string());
    let reads = e
        .reads
        .iter()
        .map(|r| {
            Value::Object(vec![
                ("args".into(), s(&r.args)),
                ("digest".into(), s(&r.digest)),
                ("kind".into(), s(&r.kind)),
                ("name".into(), s(&r.name)),
            ])
        })
        .collect();
    let mut m = vec![
        ("code".to_string(), s(fault.as_str())),
        ("detail".to_string(), s(detail)),
        ("reads".to_string(), Value::Array(reads)),
    ];
    if let Some(a) = &e.asof {
        m.push(("asof".into(), s(a)));
    }
    Value::Object(m).to_jcs()
}

fn load_fault(path: &std::path::Path) -> Option<Entry> {
    let v = json::parse(&std::fs::read(path).ok()?).ok()?;
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let fault = Fault::from_code(&text(&v, "code")?)?;
    let Some(Value::Array(rs)) = v.get("reads") else { return None };
    let mut reads = Vec::new();
    for r in rs {
        reads.push(Read {
            kind: text(r, "kind")?,
            name: text(r, "name")?,
            args: text(r, "args")?,
            digest: text(r, "digest")?,
        });
    }
    Some(Entry { reads, asof: text(&v, "asof"), outcome: Outcome::Fault { fault, detail: text(&v, "detail")? } })
}

/// What the function's signature says of its table.
struct Plan {
    /// The arguments' names in the order of the signature, then `value`: the columns the body returns.
    outputs: Vec<String>,
    args: Vec<(String, Type)>,
    returns: Type,
}

impl Plan {
    fn of(d: &FunctionDescriptor) -> Plan {
        let names: Vec<String> = d.order.clone().unwrap_or_else(|| d.signature.args.keys().cloned().collect());
        let args: Vec<(String, Type)> =
            names.iter().filter_map(|n| d.signature.args.get(n).map(|a| (n.clone(), a.ty))).collect();
        let mut outputs = names;
        outputs.push("value".to_string());
        Plan { outputs, args, returns: d.signature.returns.ty }
    }
}

fn runtime_error(detail: String) -> EvalError {
    note(|c| c.py_detail = Some(detail.clone()));
    EvalError::Runtime(detail)
}

impl Runtime for PythonRuntime {
    fn lang(&self) -> &str {
        "python"
    }

    fn evaluate(
        &self,
        descriptor: &FunctionDescriptor,
        cell: &Cell,
        inputs: &mut dyn Inputs,
        budget: &mut Budget,
    ) -> Result<Scalar, EvalError> {
        budget.charge(1)?;
        if descriptor.sandbox_checksum.as_deref() != Some(sandbox_ref().as_str()) {
            return Err(runtime_error(format!(
                "E_EVAL_UNAVAILABLE: this build runs only the Python component {}, not {}",
                sandbox_ref(),
                descriptor.sandbox_checksum.as_deref().unwrap_or("none")
            )));
        }
        let plan = Plan::of(descriptor);
        let mut gate = Gate {
            inputs,
            d: descriptor,
            host: &self.host,
            reads: Vec::new(),
            pending: None,
            undeclared: None,
            asof: None,
        };
        if let Some(entry) = self.cached(&cell.fn_hash) {
            if gate.replay(&entry)? {
                return answer(&entry, cell);
            }
            gate.reads.clear();
            gate.asof = None;
        }
        let entry = Arc::new(self.compute(&plan, &mut gate, descriptor)?);
        self.keep(&cell.fn_hash, &entry);
        if let Outcome::Table { rows, .. } = &entry.outcome {
            // Every other row of the table: the engine answers them in this request, from this entry.
            datumesh_engine::also_computed(rows.iter().map(|(a, _)| a.clone()).filter(|a| *a != cell.args).collect());
        }
        answer(&entry, cell)
    }
}

/// The cell's value from the table, or the fault.
fn answer(entry: &Entry, cell: &Cell) -> Result<Scalar, EvalError> {
    match &entry.outcome {
        Outcome::Fault { fault, detail } => {
            note(|c| c.py_detail = Some(format!("{}: {detail}", fault.as_str())));
            Err(EvalError::Fault(*fault))
        }
        Outcome::Table { rows, index } => {
            let key: Vec<String> = cell
                .args
                .values()
                .map(|a| match a {
                    Arg::Value(v) => v.lexical().to_string(),
                    Arg::Slice => "*".to_string(),
                })
                .collect();
            match index.get(&key) {
                Some(i) => Ok(rows[*i].1.clone()),
                None => {
                    note(|c| c.py_detail = Some("the table the function returned has no such row".into()));
                    Err(EvalError::Fault(Fault::Absent))
                }
            }
        }
    }
}

impl PythonRuntime {
    /// Evaluates the body once, and leaves what happened for `datumesh run` (see [`super::take_report`]).
    fn compute(&self, plan: &Plan, gate: &mut Gate<'_>, d: &FunctionDescriptor) -> Result<Entry, EvalError> {
        let mut used = 0;
        let r = self.compute_inner(plan, gate, d, &mut used);
        let result = match &r {
            Ok(Entry { outcome: Outcome::Table { rows, .. }, .. }) => RunResult::Table(rows.len()),
            Ok(Entry { outcome: Outcome::Fault { fault, detail }, .. }) => {
                RunResult::Fault(fault.as_str().to_string(), detail.clone())
            }
            Err(EvalError::Runtime(d)) => RunResult::Failure(d.clone()),
            Err(e) => RunResult::Failure(e.to_string()),
        };
        super::set_report(RunReport { fuel: used, result });
        r
    }

    fn compute_inner(
        &self,
        plan: &Plan,
        gate: &mut Gate<'_>,
        d: &FunctionDescriptor,
        fuel_used: &mut u64,
    ) -> Result<Entry, EvalError> {
        let prepared = self.prepared().map_err(runtime_error)?;
        let (finished, used) = prepared.run(&d.body, &plan.outputs, self.fuel, &mut |r| gate.serve(r));
        *fuel_used = used;
        if let Some(e) = gate.pending.take() {
            return Err(e);
        }
        let reads = std::mem::take(&mut gate.reads);
        let asof = gate.asof.take();
        let fault = |fault: Fault, detail: String| Entry {
            reads: reads.clone(),
            asof: asof.clone(),
            outcome: Outcome::Fault { fault, detail },
        };
        if let Some(name) = gate.undeclared.take() {
            return Ok(fault(
                Fault::PyInputUndeclared,
                format!("the body read {name}, which the function does not declare in `inputs`"),
            ));
        }
        match finished {
            Finished::Trap(kind) => Err(runtime_error(format!("E_PY_TRAP: {kind}"))),
            Finished::OutOfFuel => Err(runtime_error(format!(
                "E_PY_BUDGET: the Python fuel of {} WebAssembly instructions is spent after {used} (config member python_fuel)",
                self.fuel
            ))),
            Finished::Failure { code, detail } => Ok(match code.as_str() {
                "E_PY_INPUT_UNDECLARED" => fault(Fault::PyInputUndeclared, detail),
                "E_PY_VALUE" if detail.contains("lacks the output columns") => fault(Fault::PyOutput, detail),
                "E_PY_VALUE" => fault(Fault::PyValue, detail),
                "E_PY_OUTPUT" => fault(Fault::PyOutput, detail),
                _ => fault(Fault::PyRaised, if code == "E_PY_RAISED" { detail } else { format!("{code}: {detail}") }),
            }),
            Finished::Table(text) => Ok(match decode(&text, plan) {
                Ok((rows, index)) => Entry { reads, asof, outcome: Outcome::Table { rows, index } },
                Err((f, detail)) => fault(f, detail),
            }),
        }
    }
}

type Table = (Vec<(Args, Scalar)>, HashMap<Vec<String>, usize>);

/// The table the body returned, checked against the signature (`E_PY_OUTPUT`: a row that does not fit, a repeated row;
/// `E_PY_VALUE`: a value that is not the return type).
fn decode(text: &str, plan: &Plan) -> Result<Table, (Fault, String)> {
    let out = |m: String| (Fault::PyOutput, m);
    let v = json::parse(text.as_bytes()).map_err(|e| out(format!("the component's table is not JSON: {e}")))?;
    // Columns beyond the signature's (the component passes them through): a function returns one value a row.
    if let Some(Value::Array(columns)) = v.get("columns") {
        let mut extra: Vec<&str> =
            columns.iter().filter_map(Value::as_str).filter(|c| !plan.outputs.iter().any(|o| o == c)).collect();
        if !extra.is_empty() {
            extra.sort_unstable();
            return Err(out(format!(
                "the table has columns the signature does not declare: {}. A function returns one value a row; for more than one measure, define one function for each, or return one long table with the measure as a key column.",
                extra.join(", ")
            )));
        }
    }
    let Some(Value::Array(rows)) = v.get("rows") else { return Err(out("the component's table has no rows".into())) };
    let mut table = Vec::new();
    let mut index: HashMap<Vec<String>, usize> = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        let Value::Array(cells) = row else { return Err(out(format!("row {i} is not a row"))) };
        if cells.len() != plan.outputs.len() {
            return Err(out(format!("row {i} has {} cells, the signature needs {}", cells.len(), plan.outputs.len())));
        }
        let mut args = Args::new();
        for ((name, ty), cell) in plan.args.iter().zip(cells) {
            let s = scalar_of(*ty, cell).map_err(|m| out(format!("row {i}, `{name}`: {m}")))?;
            args.insert(name.clone(), Arg::Value(s));
        }
        let value = scalar_of(plan.returns, &cells[plan.args.len()])
            .map_err(|m| (Fault::PyValue, format!("row {i}, `value`: {m}")))?;
        let key: Vec<String> = args
            .values()
            .map(|a| match a {
                Arg::Value(v) => v.lexical().to_string(),
                Arg::Slice => "*".to_string(),
            })
            .collect();
        if let Some(first) = index.get(&key) {
            return Err(out(format!("row {i} repeats row {first}: the same arguments ({})", key.join(", "))));
        }
        index.insert(key, table.len());
        table.push((args, value));
    }
    Ok((table, index))
}

/// A cell of the component's table (`{"type", "value"}`) as a scalar of `ty`.
fn scalar_of(ty: Type, cell: &Value) -> Result<Scalar, String> {
    let kind = cell.get("type").and_then(Value::as_str).unwrap_or("");
    let text = match cell.get("value") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => return Err("not a cell".into()),
    };
    let fits = match ty {
        Type::Boolean => kind == "bool",
        Type::Number | Type::Integer => kind == "number",
        Type::Date => kind == "date",
        _ => kind == "string" || kind == "number",
    };
    if !fits {
        return Err(format!("the body returned a {kind}, the signature says {}", ty.as_str()));
    }
    Scalar::from_lexical(ty, &text).map_err(|e| format!("{text:?} is not a {}: {e}", ty.as_str()))
}

/// What the guest's gate calls are answered from: the engine's inputs, for the evaluation's asof.
struct Gate<'a> {
    inputs: &'a mut dyn Inputs,
    d: &'a FunctionDescriptor,
    host: &'a str,
    reads: Vec<Read>,
    /// The first error `inputs` returned that the engine records (it ignores what the evaluation returns after one).
    pending: Option<EvalError>,
    /// The first read of a name the descriptor does not declare.
    undeclared: Option<String>,
    asof: Option<String>,
}

enum Out {
    Text(String),
    Bytes(Vec<u8>),
}

struct Fail {
    code: &'static str,
    detail: String,
}

fn fail(detail: String) -> Fail {
    Fail { code: "E_PY_RAISED", detail }
}

impl Gate<'_> {
    fn serve(&mut self, r: Request) -> Response {
        let (kind, name, args) = match r {
            Request::Read { name, args } => ("read", name, args),
            Request::Slice { name, args } => ("slice", name, args),
            Request::Blob { name, args } => ("blob", name, args),
            Request::Asof => ("asof", String::new(), String::new()),
        };
        match self.exec(kind, &name, &args) {
            Ok((out, digest)) => {
                let read = Read { kind: kind.into(), name, args, digest };
                if kind == "asof" {
                    self.asof = Some(read.digest.clone());
                } else {
                    self.reads.push(read);
                }
                match out {
                    Out::Text(t) => Response::Text(t),
                    Out::Bytes(b) => Response::Bytes(b),
                }
            }
            Err(f) => Response::Fail { code: f.code.to_string(), detail: f.detail },
        }
    }

    /// Makes the reads of `entry` again; whether each gave what it gave.
    fn replay(&mut self, entry: &Entry) -> Result<bool, EvalError> {
        if let Some(a) = &entry.asof {
            if self.inputs.asof() != *a {
                return Ok(false);
            }
            self.asof = Some(a.clone());
        }
        for r in &entry.reads {
            match self.exec_for(&r.kind, &r.name, &r.args, false) {
                Ok((_, digest)) if digest == r.digest => {}
                _ => {
                    if let Some(e) = self.pending.take() {
                        return Err(e);
                    }
                    return Ok(false);
                }
            }
            self.reads.push(r.clone());
        }
        Ok(true)
    }

    fn name(&self, name: &str) -> String {
        match name.strip_prefix("local/") {
            Some(rest) => format!("{}/{rest}", self.host),
            None => name.to_string(),
        }
    }

    fn engine_error(&mut self, what: &str, e: EvalError) -> Fail {
        match e {
            EvalError::InvalidInput(c) => fail(format!("{what}: {c}")),
            other => {
                let detail = format!("{what}: {other}");
                self.pending.get_or_insert(other);
                Fail { code: "E_PY_GATE", detail }
            }
        }
    }

    /// A stored value read of `full` is of its declared type (8.1), or the evaluation ends with `E_RETURN_TYPE`, which the
    /// script cannot catch.
    fn typed(&mut self, what: &str, full: &str, declared: Type, value: &Scalar) -> Result<(), Fail> {
        if value.ty() == declared {
            return Ok(());
        }
        let detail = format!(
            "{full} returns {}, and a stored value of it is of type {}",
            declared.as_str(),
            value.ty().as_str()
        );
        self.pending.get_or_insert(EvalError::InvalidInput(datumesh_core::Error::new(
            datumesh_core::ErrorCode::ReturnType,
            "$.value",
            detail.clone(),
        )));
        Err(Fail { code: "E_PY_GATE", detail: format!("{what}: {detail}") })
    }

    /// One gate call, and the digest of what it gave (what a replay compares).
    fn exec(&mut self, kind: &str, name: &str, args_json: &str) -> Result<(Out, String), Fail> {
        self.exec_for(kind, name, args_json, true)
    }

    /// [`Gate::exec`]; with `text` false (a replay, which compares the digest only) a slice's table is not written out.
    fn exec_for(&mut self, kind: &str, name: &str, args_json: &str, text: bool) -> Result<(Out, String), Fail> {
        if kind == "asof" {
            let a = self.inputs.asof();
            return Ok((Out::Text(a.clone()), a));
        }
        let full = self.name(name);
        if !self.d.inputs.contains(&full) {
            self.undeclared.get_or_insert(full.clone());
            return Err(Fail { code: "E_PY_INPUT_UNDECLARED", detail: full });
        }
        let what = format!("{kind} of {full}");
        let binding = match self.inputs.binding_peek(&full, None) {
            Ok(Some(b)) => b,
            Ok(None) => {
                let e = EvalError::NameUnresolved { fn_name: full.clone(), asof: self.inputs.asof() };
                return Err(self.engine_error(&what, e));
            }
            Err(e) => return Err(self.engine_error(&what, e)),
        };
        let target = binding.descriptor.clone();
        let given = match json::parse(args_json.as_bytes()) {
            Ok(Value::Object(m)) => m,
            _ => return Err(fail(format!("{what}: the arguments are not an object"))),
        };
        for (k, _) in &given {
            if !target.signature.args.contains_key(k) {
                return Err(fail(format!("{what}: {full} has no argument `{k}`")));
            }
        }
        let order: Vec<String> =
            target.order.clone().unwrap_or_else(|| target.signature.args.keys().cloned().collect());
        if kind == "slice" {
            let mut pattern = SlicePattern::new();
            for (k, decl) in &target.signature.args {
                let Some((_, v)) = given.iter().find(|(g, _)| g == k) else {
                    return Err(fail(format!("{what}: the argument `{k}` is missing (give a value or \"*\")")));
                };
                let p = match v.as_str() {
                    Some("*") => Pattern::Open,
                    _ => Pattern::Value(arg_scalar(decl.ty, v).map_err(|m| fail(format!("{what}: `{k}`: {m}")))?),
                };
                pattern.insert(k.clone(), p);
            }
            let members = self.inputs.read_slice(&full, &pattern).map_err(|e| self.engine_error(&what, e))?;
            for m in &members {
                self.typed(&what, &full, target.signature.returns.ty, &m.input.value)?;
            }
            if !text {
                let mut digest = String::new();
                for m in &members {
                    digest.push_str(&m.input.receipt_hash);
                    digest.push('\n');
                }
                return Ok((Out::Text(String::new()), sha256_hex(digest.as_bytes())));
            }
            let cols: Vec<Value> = order.iter().cloned().chain(["value".to_string()]).map(Value::String).collect();
            let mut digest = String::new();
            let mut rows = Vec::new();
            for m in &members {
                let mut row: Vec<Value> = Vec::new();
                for k in &order {
                    match m.args.get(k) {
                        Some(Arg::Value(s)) => row.push(cell_json(s)),
                        _ => return Err(fail(format!("{what}: a member lacks the argument `{k}`"))),
                    }
                }
                row.push(cell_json(&m.input.value));
                rows.push(Value::Array(row));
                digest.push_str(&m.input.receipt_hash);
                digest.push('\n');
            }
            let table =
                Value::Object(vec![("columns".into(), Value::Array(cols)), ("rows".into(), Value::Array(rows))]);
            return Ok((Out::Text(text_of(&table)), sha256_hex(digest.as_bytes())));
        }
        let mut cell_args = Args::new();
        for (k, decl) in &target.signature.args {
            let Some((_, v)) = given.iter().find(|(g, _)| g == k) else {
                return Err(fail(format!("{what}: the argument `{k}` is missing")));
            };
            let s = arg_scalar(decl.ty, v).map_err(|m| fail(format!("{what}: `{k}`: {m}")))?;
            cell_args.insert(k.clone(), Arg::Value(s));
        }
        let input = self.inputs.read_cell(&full, &cell_args).map_err(|e| self.engine_error(&what, e))?;
        self.typed(&what, &full, target.signature.returns.ty, &input.value)?;
        if kind == "blob" {
            let Scalar::Blob(b) = &input.value else {
                return Err(fail(format!("{what}: the cell's value is a {}, not a blob", input.value.ty().as_str())));
            };
            let mut parts = b.splitn(3, ':');
            let (sha, len) = (parts.next().unwrap_or(""), parts.next().and_then(|l| l.parse::<u64>().ok()));
            let Some(len) = len else { return Err(fail(format!("{what}: not a blob value"))) };
            return match self.inputs.read_blob(sha, len) {
                Ok(bytes) => Ok((Out::Bytes(bytes), input.receipt_hash)),
                Err(e) => Err(self.engine_error(&what, e)),
            };
        }
        Ok((Out::Text(text_of(&cell_json(&input.value))), input.receipt_hash))
    }
}

fn text_of(v: &Value) -> String {
    String::from_utf8_lossy(&v.to_jcs()).into_owned()
}

/// A gate argument (a JSON string, number or boolean) as the scalar of the declared type.
fn arg_scalar(ty: Type, v: &Value) -> Result<Scalar, String> {
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(_) => v.as_number_text().unwrap_or("").to_string(),
        _ => return Err("not a string, number or boolean".into()),
    };
    Scalar::from_lexical(ty, &text).map_err(|e| format!("{text:?} is not a {}: {e}", ty.as_str()))
}

/// A scalar as the gate's cell (`{"type", "value"}`): instants, years, months and blobs are strings.
fn cell_json(s: &Scalar) -> Value {
    let (ty, value) = match s {
        Scalar::Number(t) => ("number", Value::String(t.clone())),
        Scalar::Integer(t) => ("integer", Value::String(t.clone())),
        Scalar::Boolean(b) => ("bool", Value::Bool(*b)),
        Scalar::Date(t) => ("date", Value::String(t.clone())),
        other => ("string", Value::String(other.lexical().to_string())),
    };
    Value::Object(vec![("type".into(), Value::String(ty.into())), ("value".into(), value)])
}
