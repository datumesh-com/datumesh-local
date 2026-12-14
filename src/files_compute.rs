//! Computed cells of a folder (route 2, part (a); ADDENDUM-python-files-and-route2.md section 3).
//!
//! A `formula` line of `publish --to-folder` is bound under the named host, and every held output of it is computed
//! with that host's key: the calls over the arguments its callees' cells have. A formula's arguments are found from
//! its body: each read of another function that gives an argument of the formula to an argument of the callee (`dbl(x:
//! x)` reads `n(x: x)`; `s(p)` reads `t(p: p, k: *)`, the open argument left free) takes the callee's members, and a
//! formula's outputs are the argument sets the reads give together. A formula whose callee is itself a formula reads
//! that formula's outputs, which are computed first.
//!
//! The folder carries the whole lineage of what is computed: every input receipt, recursively, and the manifest of every
//! slice an output reads.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::Arc;

use datumesh_core::json::Value;
use datumesh_core::{Cell, Manifest, Receipt};
use datumesh_engine::{Answer, Clock, Engine};
use datumesh_formula::definition::{define_function, Callee, Callees};
use datumesh_formula::{Node, NodeId, ReadArg};
use datumesh_store::Store;

use crate::files::FixedClock;
use crate::key::MachineKey;
use crate::Error;

/// One formula line of the run: its name, source, signature and the instant its binding starts.
pub(crate) struct FormulaLine<'a> {
    pub(crate) name: &'a str,
    pub(crate) source: &'a str,
    pub(crate) signature: &'a Value,
    pub(crate) bound: &'a str,
    /// The folder already binds it (it is not a line of this run): one that cannot be defined again is left out.
    pub(crate) in_folder: bool,
}

/// What computing the outputs found: the hashes of every receipt of the outputs' lineage (the outputs included), and
/// the manifests (by their path in the folder, `manifest/<slice id>/<members hash>`).
#[derive(Default)]
pub(crate) struct Outputs {
    pub(crate) receipts: BTreeSet<String>,
    pub(crate) manifests: BTreeMap<String, Vec<u8>>,
}

/// The store as the callee source of a define.
struct StoreCallees(Arc<dyn Store + Send + Sync>);

impl Callees for StoreCallees {
    fn callee(&self, name: &str, at: &str) -> Result<Option<Callee>, String> {
        (*self.0).callee(name, at)
    }
}

/// The children of a node, for the walk of a body.
fn kids(n: &Node) -> Vec<NodeId> {
    match n {
        Node::Op { args, .. } => args.clone(),
        Node::If { cond, then, els } => vec![*cond, *then, *els],
        Node::Let { value, body, .. } => vec![*value, *body],
        Node::Read { args, .. } => args
            .iter()
            .flat_map(|(_, a)| match a {
                ReadArg::Expr(e) => vec![*e],
                ReadArg::Range(lo, hi) => vec![*lo, *hi],
                ReadArg::Open => Vec::new(),
            })
            .collect(),
        Node::Dispatch { on, args, .. } => std::iter::once(*on).chain(args.iter().map(|(_, n)| *n)).collect(),
        Node::Call { args, named, .. } => args.iter().copied().chain(named.iter().map(|(_, n)| *n)).collect(),
        Node::Lambda { body, .. } => vec![*body],
        _ => Vec::new(),
    }
}

/// What a read gives a callee's argument: an argument of the formula, or a literal.
enum Given {
    Param(String),
    Literal(String),
}

/// One read of another function in a body: the callee and what is given to its arguments (those that are given an
/// argument of the formula or a literal; an open or computed argument is left free).
struct ReadOf {
    callee: String,
    given: Vec<(String, Given)>,
}

fn reads_of(ast: &datumesh_formula::Ast, params: &BTreeSet<String>) -> Vec<ReadOf> {
    let mut out = Vec::new();
    let mut stack = vec![ast.root()];
    while let Some(id) = stack.pop() {
        let node = ast.node(id);
        if let Node::Read { fn_name, args, .. } = node {
            let mut given = Vec::new();
            for (arg, a) in args {
                let ReadArg::Expr(e) = a else { continue };
                match ast.node(*e) {
                    Node::Var(v) if params.contains(v) => given.push((arg.clone(), Given::Param(v.clone()))),
                    Node::Str(s) => given.push((arg.clone(), Given::Literal(s.clone()))),
                    Node::Date(s) | Node::Instant(s) => given.push((arg.clone(), Given::Literal(s.clone()))),
                    Node::Num { value, unit: None } => given.push((arg.clone(), Given::Literal(value.clone()))),
                    _ => {}
                }
            }
            out.push(ReadOf { callee: fn_name.clone(), given });
        }
        stack.extend(kids(node));
    }
    out
}

fn arg_text(v: &Value) -> Option<&str> {
    v.get("value").and_then(Value::as_str)
}

/// Computes every held output of the formulas of the run under `host`'s key, in the temporary store `store` (which
/// holds the run's lines, published). `members(name)` gives the argument objects of the cells a function already has in
/// the folder or the run (stored ones, and computed ones of an earlier run); `held(cell id)` says that the folder
/// already holds a version of a cell that this run does not change, which is then left as it is.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_outputs(
    store: &Arc<dyn Store + Send + Sync>,
    host: &str,
    key: &MachineKey,
    licence: &str,
    now: &str,
    formulas: &[FormulaLine<'_>],
    members: &dyn Fn(&str) -> Vec<Value>,
    held: &dyn Fn(&str) -> bool,
    err: &mut dyn Write,
) -> Result<Outputs, Error> {
    let se = |e: &dyn std::fmt::Display| Error::Store(e.to_string());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock(now.to_string()));
    let engine = Engine::builder(store.clone(), host.to_string())
        .signing_key(key.signing_key().clone())
        .licence(licence.to_string())
        .clock(clock)
        .runtime(Arc::new(datumesh_formula::runtime::FormulaRuntime::new(store.clone())))
        .build()
        .map_err(|e| Error::Store(format!("the engine of the folder: {e:?}")))?;

    // Each formula, defined again as the publish defined it, for its body.
    struct Defined {
        params: BTreeSet<String>,
        reads: Vec<ReadOf>,
        inputs: Vec<String>,
    }
    let mut defined: BTreeMap<&str, Defined> = BTreeMap::new();
    for f in formulas {
        let def = match define_function(
            f.name,
            f.source,
            f.signature,
            &Default::default(),
            &StoreCallees(store.clone()),
            f.bound,
        ) {
            Ok(d) => d,
            Err(e) if f.in_folder => {
                writeln!(err, "warning: {} in the folder is not computed again: {e}", f.name)
                    .map_err(|e| Error::Request(e.to_string()))?;
                continue;
            }
            Err(e) => return Err(Error::Request(format!("define {}: {e}", f.name))),
        };
        if f.in_folder && store.resolve_name(f.name, now).map_err(|e| se(&e))?.as_deref() != Some(def.fn_hash.as_str())
        {
            continue;
        }
        let params: BTreeSet<String> = match f.signature.get("args") {
            Some(Value::Object(m)) => m.iter().map(|(k, _)| k.clone()).collect(),
            _ => BTreeSet::new(),
        };
        let reads = reads_of(&def.compiled.ast, &params);
        defined.insert(f.name, Defined { params, reads, inputs: def.compiled.inputs.clone() });
    }

    // Formulas in the order of what they read: a formula after the formulas of this run that it reads.
    let mut order: Vec<&str> = Vec::new();
    let mut left: Vec<&str> = formulas.iter().map(|f| f.name).filter(|n| defined.contains_key(n)).collect();
    while !left.is_empty() {
        let before = left.len();
        let mut rest = Vec::new();
        for name in left {
            let ready = defined[name]
                .inputs
                .iter()
                .all(|i| i == name || !defined.contains_key(i.as_str()) || order.contains(&i.as_str()));
            if ready {
                order.push(name);
            } else {
                rest.push(name);
            }
        }
        left = rest;
        if left.len() == before {
            order.append(&mut left);
        }
    }

    let mut produced: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut out = Outputs::default();
    let mut direct: Vec<Vec<u8>> = Vec::new();
    for name in order {
        let d = &defined[name];
        // The argument sets the reads give together: those that give every argument of the formula.
        let mut tuples: BTreeMap<Vec<u8>, Value> = BTreeMap::new();
        if d.params.is_empty() {
            let empty = Value::Object(Vec::new());
            tuples.insert(empty.to_jcs(), empty);
        }
        for read in &d.reads {
            let mut cells: BTreeMap<Vec<u8>, Value> =
                members(&read.callee).into_iter().map(|a| (a.to_jcs(), a)).collect();
            for extra in produced.get(&read.callee).into_iter().flatten() {
                cells.insert(extra.to_jcs(), extra.clone());
            }
            'cell: for args in cells.into_values() {
                let mut set: BTreeMap<String, Value> = BTreeMap::new();
                for (arg, given) in &read.given {
                    let Some(v) = args.get(arg) else { continue 'cell };
                    match given {
                        Given::Literal(text) => {
                            if arg_text(v) != Some(text.as_str()) {
                                continue 'cell;
                            }
                        }
                        Given::Param(p) => match set.get(p) {
                            Some(prev) if prev != v => continue 'cell,
                            _ => {
                                set.insert(p.clone(), v.clone());
                            }
                        },
                    }
                }
                if set.len() == d.params.len() && !d.params.is_empty() {
                    let obj = Value::Object(set.into_iter().collect());
                    tuples.insert(obj.to_jcs(), obj);
                }
            }
        }
        let fn_hash = store
            .resolve_name(name, now)
            .map_err(|e| se(&e))?
            .ok_or_else(|| Error::Request(format!("{name}: not bound after publishing it")))?;
        let (ns, f) = name.rsplit_once('/').unwrap_or(("", name));
        for (_, args) in tuples {
            let cell = Cell::from_value(&Value::Object(vec![
                ("args".into(), args.clone()),
                ("fn".into(), Value::String(f.into())),
                ("fn_hash".into(), Value::String(fn_hash.clone())),
                ("ns".into(), Value::String(ns.into())),
            ]))
            .map_err(|e| Error::Request(format!("{name}: {e}")))?;
            if held(&cell.id()) {
                continue;
            }
            match engine.get_cell(&cell, None) {
                Ok(Answer::Receipt(bytes)) => {
                    direct.push(bytes);
                    produced.entry(name.to_string()).or_default().push(args);
                }
                Ok(Answer::NotCovered { fault }) => {
                    let why = fault.map(|f| format!(" ({f:?})")).unwrap_or_default();
                    writeln!(
                        err,
                        "warning: {name}({}) has no value as of {now}{why}: not published",
                        String::from_utf8_lossy(&args.to_jcs())
                    )
                    .map_err(|e| Error::Request(e.to_string()))?;
                }
                Ok(_) => {}
                Err(e) => {
                    return Err(Error::Request(format!("{name}({}): {e}", String::from_utf8_lossy(&args.to_jcs()))))
                }
            }
        }
    }

    // The lineage of the outputs: every input receipt, and the manifest of every slice, recursively.
    let mut todo: Vec<(String, String)> = Vec::new();
    for bytes in &direct {
        let r = Receipt::from_json(bytes).map_err(|e| se(&e))?;
        todo.push((r.hash().to_string(), r.asof().to_string()));
    }
    while let Some((h, asof)) = todo.pop() {
        if let Some(rest) = h.strip_prefix("slice:") {
            let Some((slice_id, members_hash)) = rest.split_once(':') else {
                return Err(Error::Request(format!("{h}: not a slice entry")));
            };
            let path = format!("manifest/{slice_id}/{members_hash}");
            if out.manifests.contains_key(&path) {
                continue;
            }
            let bytes = match store.manifest(&h) {
                Some(b) => b.into_owned(),
                None => engine
                    .manifest_asof(&h, &asof)
                    .map_err(|e| Error::Request(format!("the manifest of {h}: {e}")))?
                    .ok_or_else(|| Error::Request(format!("the manifest of {h} cannot be built")))?,
            };
            let m = Manifest::from_json(&bytes).map_err(|e| se(&e))?;
            todo.extend(m.members().iter().map(|x| (x.clone(), asof.clone())));
            out.manifests.insert(path, bytes);
        } else if out.receipts.insert(h.clone()) {
            let bytes =
                store.receipt(&h).ok_or_else(|| Error::Request(format!("the input receipt {h} is not held")))?;
            let r = Receipt::from_json(&bytes).map_err(|e| se(&e))?;
            for i in r.inputs() {
                todo.push((i.clone(), r.asof().to_string()));
            }
        }
    }
    Ok(out)
}
