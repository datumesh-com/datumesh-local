//! `calc` (Build 2 Part 3 addition; CONTRACT-build2-part3-calc C1 to C4; D27 to D30): a formula over
//! cells, answered in one call with its lineage.
//!
//! On this machine (`calc`) the formula is canonicalised (15.6, its printed AST without a final
//! LF), defined as the local function `local.invalid/calc_<h>` with no arguments, where `<h>` is
//! the first 16 hex digits of the SHA-256 of the canonical formula (D28), and its cell is evaluated
//! and kept by the engine like any computed cell. The function is bound and catalogued only when
//! the evaluation answers, so a refused formula binds nothing. The evaluation names the function by
//! its hash (`name@<hash>(...)`), so an `asof` before the binding works too. A formula with no
//! inputs is answered, but neither bound nor catalogued (`name` null, D30).
//!
//! With `remote`, the forward mesh's `x_calc` is asked (D27): its answer is shown as it is, and
//! nothing is memoised here.
//!
//! A slice answered by `get` (C4, D29) lists its members here: up to 100 as they are, and above
//! 100 a summary (count, first and last key, and for numbers min, max and mean), the first 100
//! members and the `calc` call that aggregates the slice (`mean(...)` for numbers, else `count(...)`).

use std::cmp::Ordering;
use std::collections::BTreeSet;

use datumesh_core::json::{self, Value};
use datumesh_core::{lexical, Arg, Cell, CellRef, Manifest, Receipt, Slice, Type};
use datumesh_formula::definition::{define_function, Callees as FormulaCallees, Definition};
use datumesh_formula::{Ast, Code, DefineError, Env, Node, ReadArg, Signature};

use crate::fetch::{self, host_of};
use crate::gate::is_unrooted;
use crate::resolver::{call_form, call_form_of, client_error, Callees};
use crate::{Error, Reply, Resolver, Source};

/// The most members a slice answer gives as they are, and the page of a large slice (D29).
pub(crate) const PAGE: usize = 100;

/// The return types a calculation is tried at, in order: a body compiled against a type other than its
/// own is refused with `E_FORMULA_RETURN_TYPE`, and the next type is tried.
const RETURNS: [&str; 6] = ["number", "string", "boolean", "date", "instant", "blob"];

/// The label of a calculation's catalogue entry (D28).
const LABEL: &str = "calc";

/// The `outcome` of a slice answer.
pub(crate) const SLICE: &str = "slice";

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// A string value.
fn js(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

/// A number from its text (a JSON number when the text is one, else the text).
fn number_of(text: &str) -> Value {
    json::parse(text.as_bytes()).unwrap_or_else(|_| Value::String(text.to_string()))
}

/// The formula error as a tool error: its code (`E_FORMULA_*`) and detail.
fn formula_error(e: datumesh_formula::Error) -> Error {
    Error::Client { code: e.code.as_str().to_string(), detail: local_hint(&e.to_string()) }
}

/// A definition error as a tool error: its code (the core's or the formula's).
fn define_error(e: DefineError) -> Error {
    Error::Client { code: e.code().to_string(), detail: local_hint(&e.to_string()) }
}

/// The local spelling of a formula (D30, part D item 24): `local/<name>(` reads `local.invalid/<name>(`, as a define's
/// body does, so that a function of this machine is written the same way everywhere (`@local/<name>` is the alias
/// form, expanded with the other prefix aliases). A name is only rewritten where it starts, not inside another name or a
/// string, and only where it is called: an argument named `local` keeps its division.
pub(crate) fn expand_local(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut last, mut i, mut in_string) = (0, 0, false);
    while i < b.len() {
        let c = b[i];
        if in_string {
            if c == b'\\' {
                i += 1;
            } else if c == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if text[i..].starts_with("local/")
            && text[..i]
                .chars()
                .next_back()
                .is_none_or(|p| !(p.is_ascii_alphanumeric() || matches!(p, '.' | '-' | '_' | '/' | '@')))
        {
            let name_end = i
                + 6
                + text[i + 6..]
                    .find(|d: char| !(d.is_ascii_alphanumeric() || matches!(d, '_' | '/')))
                    .unwrap_or(text.len() - i - 6);
            let called = text[name_end..].trim_start().starts_with(['(', '@']);
            if called && name_end > i + 6 {
                out.push_str(&text[last..i]);
                out.push_str("local.invalid/");
                last = i + 6;
            }
            i += 6;
            continue;
        }
        i += 1;
    }
    out.push_str(&text[last..]);
    out
}

/// The way to write a function of this machine, said where the formula crate's text names `@alias/` and `<owner>/`.
pub(crate) fn local_hint(text: &str) -> String {
    let Some((head, _)) =
        text.split_once(" is not a built-in; user functions are written qualified or as @alias; write @alias/")
    else {
        return text.to_string();
    };
    let (prefix, name) = head.rsplit_once(' ').map_or(("", head), |(p, n)| (p, n));
    let sp = if prefix.is_empty() { "" } else { " " };
    format!(
        "{prefix}{sp}{name} is not a built-in; a function of this machine is written local.invalid/{name}, \
         a function of another host by its full name"
    )
}

/// The error of an evaluation that did not answer a value: its code (the envelope's `error` or
/// `fault`, else its outcome) and its detail.
fn answer_failure(reply: &Reply) -> Error {
    // A read the mesh refused for its rate limit is never an absent cell (datumesh-local 0.5.7).
    if let Some(detail) = reply.detail.as_deref().filter(|d| fetch::refused_detail(d)) {
        return Error::Client { code: fetch::RATE_LIMITED.into(), detail: detail.to_string() };
    }
    let envelope = reply.envelope().unwrap_or(Value::Null);
    let code = ["error", "fault"]
        .iter()
        .find_map(|k| envelope.get(k).and_then(Value::as_str))
        .map(str::to_string)
        .or_else(|| reply.outcome())
        .unwrap_or_else(|| format!("status {}", reply.status));
    if code == "not_covered" {
        // The engine names no fault for a read of an absent cell: the formula's own code for it.
        return Error::Client {
            code: "E_FORMULA_ABSENT".into(),
            detail: "a cell the formula reads has no value as of the instant".into(),
        };
    }
    let detail = reply.detail.clone().unwrap_or_else(|| code.clone());
    Error::Client { code, detail }
}

/// The names a formula reads (its cells and slices), by a walk of the canonical AST from its root. A
/// class's dispatch is not a calculation here (its class is not in the environment this compiles
/// in), and is refused.
/// The functions a formula reads a slice of (an open or a range argument).
fn slice_read_names(ast: &Ast) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut stack = vec![ast.root()];
    while let Some(id) = stack.pop() {
        match ast.node(id) {
            Node::Read { fn_name, args, .. } => {
                for (_, arg) in args {
                    match arg {
                        ReadArg::Expr(n) => stack.push(*n),
                        ReadArg::Range(lo, hi) => {
                            names.insert(fn_name.clone());
                            stack.extend([*lo, *hi]);
                        }
                        ReadArg::Open => {
                            names.insert(fn_name.clone());
                        }
                    }
                }
            }
            Node::Op { args, .. } => stack.extend(args.iter().copied()),
            Node::If { cond, then, els } => stack.extend([*cond, *then, *els]),
            Node::Let { value, body, .. } => stack.extend([*value, *body]),
            Node::Call { args, named, .. } => {
                stack.extend(args.iter().copied());
                stack.extend(named.iter().map(|(_, n)| *n));
            }
            Node::Lambda { body, .. } => stack.push(*body),
            _ => {}
        }
    }
    names
}

fn read_names(ast: &Ast) -> Result<BTreeSet<String>, Error> {
    let mut names = BTreeSet::new();
    let mut stack = vec![ast.root()];
    while let Some(id) = stack.pop() {
        match ast.node(id) {
            Node::Read { fn_name, args, .. } => {
                names.insert(fn_name.clone());
                for (_, arg) in args {
                    match arg {
                        ReadArg::Expr(n) => stack.push(*n),
                        ReadArg::Range(lo, hi) => stack.extend([*lo, *hi]),
                        ReadArg::Open => {}
                    }
                }
            }
            Node::Dispatch { .. } => {
                return Err(Error::Client {
                    code: "E_CALC_CLASS".into(),
                    detail:
                        "a calc over a class's methods is not supported here: define the function, then calc its cell"
                            .into(),
                })
            }
            Node::Op { args, .. } => stack.extend(args.iter().copied()),
            Node::If { cond, then, els } => stack.extend([*cond, *then, *els]),
            Node::Let { value, body, .. } => stack.extend([*value, *body]),
            Node::Call { args, named, .. } => {
                stack.extend(args.iter().copied());
                stack.extend(named.iter().map(|(_, n)| *n));
            }
            Node::Lambda { body, .. } => stack.push(*body),
            Node::Num { .. } | Node::Str(_) | Node::Bool(_) | Node::Date(_) | Node::Instant(_) | Node::Var(_) => {}
            Node::Agg(_) | Node::Key(_) => {}
        }
    }
    Ok(names)
}

/// A body's unit as a declared unit (7.1): a literal, or `{"of": X, "per": Y}` for one atom over
/// one atom. A unit the signature cannot declare is refused with `E_CALC_UNIT`.
fn declared_unit(text: &str) -> Result<Value, Error> {
    if text == "1" || text.starts_with("a bare number") {
        return Ok(js("1"));
    }
    let cannot = || {
        Error::Client {
        code: "E_CALC_UNIT".into(),
        detail: format!(
            "the result's unit {text} cannot be declared as a function's return (a unit of one atom, or one atom per one atom)"
        ),
    }
    };
    let (mut of, mut per) = (Vec::new(), Vec::new());
    for part in text.split(' ') {
        let (atom, exp) = match part.split_once('^') {
            Some((a, e)) => (a, e.parse::<i64>().ok()),
            None => (part, Some(1)),
        };
        match exp {
            Some(1) => of.push(atom),
            Some(-1) => per.push(atom),
            _ => return Err(cannot()),
        }
    }
    match (of.as_slice(), per.as_slice()) {
        ([a], []) => Ok(js(*a)),
        ([], [b]) => Ok(obj(vec![("of", js("1")), ("per", js(*b))])),
        ([a], [b]) => Ok(obj(vec![("of", js(*a)), ("per", js(*b))])),
        _ => Err(cannot()),
    }
}

/// The type and unit a body returns (15.6), compiled against the functions it reads: the first of
/// [`RETURNS`] it is, since the body is checked against the type declared. A number's unit is the
/// body's own (`None` for the other types).
fn inferred_returns(
    name: &str,
    canonical: &str,
    functions: &[(String, Value)],
) -> Result<(String, Option<String>), Error> {
    for ty in RETURNS {
        let sig = obj(vec![
            ("args", Value::Object(Vec::new())),
            ("order", Value::Array(Vec::new())),
            ("returns", obj(vec![("type", js(ty))])),
        ]);
        let signature = Signature::from_value(&sig).map_err(|e| Error::Define(e.0))?;
        let mut env = Env::new(name, signature);
        for (fn_name, descriptor) in functions {
            env.add_function(fn_name, descriptor).map_err(|e| Error::Define(e.0))?;
        }
        match datumesh_formula::define(canonical, &env) {
            Ok(c) => return Ok((c.returns.ty.as_str().to_string(), c.returns.unit.clone())),
            Err(e) if e.code == Code::ReturnType => continue,
            Err(e) => return Err(formula_error(e)),
        }
    }
    Err(Error::Client {
        code: "E_FORMULA_RETURN_TYPE".into(),
        detail: "the body's type is not one a calculation can return".into(),
    })
}

/// The trust label of a receipt, from the receipt alone (5.5, D29): `relayed` when it names a source,
/// `primary` when the namespace's host signed it with no inputs, else `computed`. The mesh's own
/// answer label (which also knows verified and unverified) is not kept with a receipt.
fn trust_of(r: &Receipt) -> &'static str {
    if r.source().is_some() {
        "relayed"
    } else if r.inputs().is_empty() && r.signer_host() == host_of(&r.cell().ns) {
        "primary"
    } else {
        "computed"
    }
}

/// The key of a member: its open arguments' values, in the order of `open`.
fn key_of(m: &Held, open: &[String]) -> Vec<datumesh_core::Scalar> {
    open.iter().filter_map(|k| m.cell.args.get(k).and_then(Arg::scalar).cloned()).collect()
}

/// A member of a slice answer: its cell, and the receipt of its version as of the answer's instant.
pub(crate) struct Held {
    cell: Cell,
    receipt: Receipt,
}

/// The key as an object: each open argument with its lexical value.
fn key_object(m: &Held, open: &[String]) -> Value {
    Value::Object(
        open.iter()
            .filter_map(|k| m.cell.args.get(k).and_then(Arg::scalar).map(|v| (k.clone(), js(v.lexical().to_string()))))
            .collect(),
    )
}

/// The unit a calculation's number has, as its answer states it (none for a bare number).
fn unit_of(unit: Option<&String>) -> Option<String> {
    unit.filter(|u| !u.starts_with("a bare number")).cloned()
}

impl Resolver {
    /// The answer to `calc` (C1 to C3): here, or through the forward mesh's `x_calc` when `remote`.
    pub(crate) fn calc(&self, formula: &str, asof: Option<&str>, remote: bool) -> Result<Value, Error> {
        if let Some(a) = asof {
            lexical::check_instant(a, "$.asof").map_err(|e| Error::Request(e.to_string()))?;
        }
        if remote {
            return self.calc_remote(formula, asof);
        }
        self.calc_here(formula, asof)
    }

    /// The local calculation (C2, D28, D30).
    fn calc_here(&self, formula: &str, asof: Option<&str>) -> Result<Value, Error> {
        let s = &self.shared;
        // The prefix aliases (`@boe/bank_rate`) are expanded first, as a definition's source is (L6).
        let (expanded, notes) = self.aliases_at(None).expand_source_noting(&expand_local(formula));
        let canonical = self.canonical_of(&expanded)?;
        let h = datumesh_core::sha256_hex(canonical.as_bytes())[..16].to_string();
        let name = format!("local.invalid/calc_{h}");
        let now = s.now();
        // A slice read as of before a files host rebound its function cannot be read from the folder (9.10).
        if let Some(a) = asof {
            if let Ok(ast) = datumesh_formula::canonical_ast(&canonical, None) {
                for fn_name in slice_read_names(&ast) {
                    if let Some(why) = s.files_rebound_refusal(&fn_name, a) {
                        return Err(Error::Request(why));
                    }
                }
            }
        }
        let def = self.calc_definition(&name, &canonical, &now).map_err(|e| match e {
            // The same text as a define's for an alias that resolves to nothing (15.7).
            Error::Client { detail, .. }
                if detail.contains("E_FORMULA_UNRESOLVED") || detail.contains("has no binding") =>
            {
                match crate::alias::unresolved_alias(&detail, &notes) {
                    Some(text) => Error::Client { code: "E_FORMULA_ALIAS".into(), detail: text },
                    None => Error::Client { code: "E_FORMULA_UNRESOLVED".into(), detail },
                }
            }
            e => e,
        })?;
        let constant = def.descriptor.inputs.is_empty();
        s.store.put_descriptor(&def.bytes).map_err(|e| Error::Store(e.to_string()))?;
        let pinned = format!("{name}@{}()", def.fn_hash);
        let request = match asof {
            Some(a) => format!("{pinned}?asof={a}"),
            None => pinned,
        };
        let reply = self.get(&request)?;
        let receipt = match reply.receipt() {
            Some(r) if reply.status == 200 => r,
            _ => return Err(answer_failure(&reply)),
        };
        if !constant {
            self.bind(&name, &def.bytes, &def.fn_hash, &now)?;
            s.index.hold_catalogue(&name, LABEL, &canonical, &now)?;
        }
        let mut members = vec![
            ("kind", js("calculation")),
            ("value", js(receipt.value().lexical().to_string())),
            ("type", js(receipt.value().ty().as_str())),
        ];
        if let Some(unit) = unit_of(def.compiled.returns.unit.as_ref()) {
            members.push(("unit", js(unit)));
        }
        members.push(("formula", js(formula)));
        members.push(("canonical", js(&canonical)));
        members.push(("asof", js(asof.unwrap_or(&now))));
        let lineage = self.calc_lineage(&receipt, asof.map(|a| (a, canonical.as_str())))?;
        // An input read from a host of plain files says so (9.10): the answer's source, as the origin of that host.
        let files = lineage.iter().filter_map(|l| l.get("publisher").and_then(Value::as_str)).find_map(|h| {
            let origin = s.files_host(h).ok().flatten().map(|f| f.origin())?;
            // Like get: the origin it read and, for a host a peers entry maps, the entry.
            Some(match s.config.peers.get(h) {
                Some(peer) => {
                    format!(
                        "read from the files at {}/ (peers entry for {h}, as published)",
                        peer.trim_end_matches('/')
                    )
                }
                None => format!("read from the files at {origin}/ (as published)"),
            })
        });
        members.push(("lineage", Value::Array(lineage)));
        if let Some(source) = files {
            members.push(("source", js(source)));
        }
        members.push(("name", if constant { Value::Null } else { js(format!("local.invalid/calc_{h}")) }));
        // The answer's own call and receipt: the short answer names the receipt, and `explain` takes the call (A2, A3).
        members.push(("call", js(call_form(receipt.cell()))));
        members.push(("receipt_hash", js(receipt.hash())));
        Ok(obj(members))
    }

    /// The canonical form of a formula (L6). A positional call takes its function's argument order
    /// from the function's descriptor (its `signature.order`, fetched by hash from its host when it
    /// is not held): the formula is canonicalised with each such function in its environment, found
    /// one at a time from the formula's own `E_FORMULA_POSITIONAL` answer. A formula with labelled
    /// calls only is canonicalised as before.
    fn canonical_of(&self, source: &str) -> Result<String, Error> {
        let first = match datumesh_formula::canonical_ast(source, None) {
            Ok(ast) => return Ok(ast.print()),
            Err(e) => e,
        };
        if first.code != Code::Positional {
            return Err(formula_error(first));
        }
        let s = &self.shared;
        let now = s.now();
        let callees = Callees::new(s);
        let probe = Signature::from_value(
            &json::parse(br#"{"args": {}, "order": [], "returns": "number"}"#).unwrap_or(Value::Null),
        )
        .map_err(|e| Error::Request(e.to_string()))?;
        let mut env = Env::new("local.invalid/calc", probe);
        env.aliases = self.aliases_at(None).bare();
        let mut e = first;
        loop {
            // The detail names the function: "<name> declares no order: ..." (a positional call), or
            // "<name> has no binding" (a function the formula reads, which the environment must hold now).
            // The name is the function's: a slice's detail carries its call text (`bank_rate(*)`), cut here.
            let name = match e.code {
                Code::Positional => e.detail.split(" declares no order").next().unwrap_or("").to_string(),
                Code::Unresolved => e.detail.split(" has no binding").next().unwrap_or("").to_string(),
                _ => return Err(formula_error(e)),
            };
            let name = crate::fetch::name_of(&name).to_string();
            if name.is_empty() || env.functions.contains_key(&name) {
                return Err(formula_error(e));
            }
            let Some(found) = FormulaCallees::callee(&callees, &name, &now).map_err(Error::Store)? else {
                return Err(formula_error(e));
            };
            env.add_function(&name, &found.descriptor).map_err(|x| Error::Request(x.to_string()))?;
            match datumesh_formula::canonical_ast(source, Some(&env)) {
                Ok(ast) => return Ok(ast.print()),
                Err(next) => e = next,
            }
        }
    }

    /// The definition of `name` (a formula with no arguments), its return type and unit inferred:
    /// the body is compiled against its callees as they are bound now (nothing is bound), and the
    /// result is declared as the function's returns, which the definition then checks (15.2 to 15.10).
    fn calc_definition(&self, name: &str, canonical: &str, now: &str) -> Result<Definition, Error> {
        let s = &self.shared;
        let aliases = self.aliases_at(None).bare();
        let ast = datumesh_formula::canonical_ast(canonical, None).map_err(formula_error)?;
        let callees = Callees::new(s);
        let mut functions = Vec::new();
        for fn_name in read_names(&ast)? {
            let found = FormulaCallees::callee(&callees, &fn_name, now).map_err(Error::Store)?;
            if let Some(c) = found {
                functions.push((fn_name, c.descriptor));
            }
        }
        let (ty, unit) = inferred_returns(name, canonical, &functions)?;
        // A number's returns is an object with its unit; any other type is written as its name (SPEC 7.1),
        // as the body's type is found (item 33).
        let returns = if ty == "number" {
            obj(vec![("type", js(ty.as_str())), ("unit", declared_unit(unit.as_deref().unwrap_or("1"))?)])
        } else {
            js(ty.as_str())
        };
        let sig =
            obj(vec![("args", Value::Object(Vec::new())), ("order", Value::Array(Vec::new())), ("returns", returns)]);
        match define_function(name, canonical, &sig, &aliases, &callees, now) {
            Ok(def) => Ok(def),
            Err(e) => {
                if let Some(input) = callees.untrusted.take() {
                    return Err(Error::UntrustedInput { function: name.to_string(), input });
                }
                Err(define_error(e))
            }
        }
    }

    /// The lineage of an answer (C1): the cells its receipt reads, each with its call, receipt
    /// hash, publisher (the namespace's host) and trust, as `explain` gives them.
    ///
    /// For an answer as of a past instant (`past`: the instant and the formula), the receipts of the formulas it read
    /// are not stored (the mesh does not keep a past read), so a missing input receipt is computed again from the
    /// formula's own reads as of that instant; a receipt is deterministic, so the one whose hash the answer cites is
    /// the one found.
    fn calc_lineage(&self, receipt: &Receipt, past: Option<(&str, &str)>) -> Result<Vec<Value>, Error> {
        let store = &self.shared.store;
        let mut out = Vec::new();
        for input in receipt.inputs() {
            // A slice read is one entry (A1, datumesh-local 0.5.3): the slice, its member count and its
            // members hash, as the mesh's receipt cites them. Its members are not listed.
            // The member-set row (datumesh-store 0.6.5) is kept in place of the manifest by default, so it
            // is read first; the held manifest is the fallback. Both give the same entry.
            if input.starts_with("slice:") {
                if let Some(set) = store.member_set(input).map_err(|e| Error::Store(e.to_string()))? {
                    let slice = Slice::from_json(&set.slice).map_err(|e| Error::Store(e.to_string()))?;
                    out.push(obj(vec![
                        ("entry", js(input)),
                        ("slice", slice.to_value()),
                        ("members", number_of(&set.members.to_string())),
                        ("members_hash", js(&set.members_hash)),
                    ]));
                    continue;
                }
                // A read as of a past instant keeps no manifest: the engine rebuilds it as of that instant.
                let bytes = match (store.manifest(input), past) {
                    (Some(b), _) => b.into_owned(),
                    (None, Some((asof, _))) => crate::bundle::rebuild_manifest(&self.shared, &mut None, input, asof)?,
                    (None, None) => return Err(Error::Store(format!("the slice {input} is not held"))),
                };
                let m = Manifest::from_json(&bytes).map_err(|e| Error::Store(e.to_string()))?;
                out.push(obj(vec![
                    ("entry", js(input)),
                    ("slice", m.slice().to_value()),
                    ("members", number_of(&m.members().len().to_string())),
                    ("members_hash", js(m.members_hash())),
                ]));
                continue;
            }
            let r = match store.receipt(input).map(|b| b.into_owned()) {
                Some(bytes) => Receipt::from_json(&bytes).map_err(|e| Error::Store(e.to_string()))?,
                None => past
                    .and_then(|(asof, formula)| self.recompute_input(input, receipt.inputs(), asof, formula))
                    .ok_or_else(|| Error::Store(format!("the input receipt {input} is not held")))?,
            };
            out.push(obj(vec![
                ("call", js(call_form(r.cell()))),
                ("receipt", js(input)),
                ("publisher", js(host_of(&r.cell().ns))),
                ("trust", js(trust_of(&r))),
            ]));
        }
        Ok(out)
    }

    /// The receipt `hash` that a formula read as of `asof`, answered again: each read in the formula whose arguments are
    /// all literals is asked as of `asof`. An answer with the hash is it (a stored cell's receipt is the publisher's).
    /// A computed receipt carries the time it was issued, so asking again gives another hash: then, when exactly one
    /// of the answer's `inputs` is held by no one and exactly one answer matches none, that answer stands for it
    /// (same call and value; the hash is the one the answer cites). Otherwise none: the engine does not give the
    /// receipts of a past read, and the mapping would be a guess.
    fn recompute_input(&self, hash: &str, inputs: &[String], asof: &str, formula: &str) -> Option<Receipt> {
        let ast = datumesh_formula::canonical_ast(formula, None).ok()?;
        let literal = |id| -> Option<String> {
            match ast.node(id) {
                Node::Num { value, unit } => Some(match unit {
                    Some(u) => format!("{value} {u}"),
                    None => value.clone(),
                }),
                Node::Str(t) => Some(format!("\"{}\"", t.replace('"', "\"\""))),
                Node::Bool(b) => Some(b.to_string()),
                Node::Date(d) => Some(d.clone()),
                Node::Instant(i) => Some(i.clone()),
                _ => None,
            }
        };
        let mut requests = BTreeSet::new();
        let mut stack = vec![ast.root()];
        while let Some(id) = stack.pop() {
            match ast.node(id) {
                Node::Read { fn_name, args, .. } => {
                    let parts: Option<Vec<String>> = args
                        .iter()
                        .map(|(name, arg)| match arg {
                            ReadArg::Expr(n) => literal(*n).map(|l| format!("{name}: {l}")),
                            _ => None,
                        })
                        .collect();
                    if let Some(parts) = parts {
                        requests.insert(format!("{fn_name}({})?asof={asof}", parts.join(", ")));
                    }
                }
                Node::Op { args, .. } => stack.extend(args.iter().copied()),
                Node::If { cond, then, els } => stack.extend([*cond, *then, *els]),
                Node::Let { value, body, .. } => stack.extend([*value, *body]),
                Node::Call { args, named, .. } => {
                    stack.extend(args.iter().copied());
                    stack.extend(named.iter().map(|(_, n)| *n));
                }
                Node::Lambda { body, .. } => stack.push(*body),
                _ => {}
            }
        }
        let answers: Vec<Receipt> = requests.iter().filter_map(|req| self.get(req).ok()?.receipt()).collect();
        if let Some(r) = answers.iter().find(|r| r.hash() == hash) {
            return Some(r.clone());
        }
        let store = &self.shared.store;
        let missing = inputs
            .iter()
            .filter(|i| {
                !i.starts_with("slice:") && store.receipt(i).is_none() && !answers.iter().any(|r| r.hash() == *i)
            })
            .count();
        let mut unmatched = answers.iter().filter(|r| !inputs.iter().any(|i| i == r.hash()));
        match (missing, unmatched.next(), unmatched.next()) {
            (1, Some(r), None) => Some(r.clone()),
            _ => None,
        }
    }

    /// The forward mesh's `x_calc` (C3, D27): the answer as the mesh gives it, memoised nowhere.
    fn calc_remote(&self, formula: &str, asof: Option<&str>) -> Result<Value, Error> {
        let s = &self.shared;
        let mesh = s.config.forward_mesh.clone().ok_or_else(|| Error::Client {
            code: "E_NO_FORWARD_MESH".into(),
            detail: "no forward mesh is configured for a remote calc".into(),
        })?;
        s.may_fetch(&mesh).map_err(Error::ForeignUnavailable)?;
        // `x_calc` is an extension member of the mesh document (D27), which the core's document
        // does not keep: it is read from the document as published, as `x_bundles` is.
        s.client.resolve(&mesh).map_err(|e| client_error(&e))?;
        let document = self.peer_url(&format!("https://{mesh}/.well-known/datumesh-mesh.json"), &mesh);
        let (status, bytes) = crate::net::get(&document, s.config.timeout).map_err(Error::ForeignUnavailable)?;
        let url = json::parse(&bytes)
            .ok()
            .filter(|_| status == 200)
            .and_then(|d| d.get("endpoints").and_then(|e| e.get("x_calc")).and_then(Value::as_str).map(str::to_string))
            .ok_or_else(|| Error::Client {
                code: "E_MESH_DOC".into(),
                detail: format!("{mesh} has no x_calc endpoint in its mesh document"),
            })?;
        let mut body = vec![("formula".to_string(), Value::String(formula.to_string()))];
        if let Some(a) = asof {
            body.push(("asof".to_string(), Value::String(a.to_string())));
        }
        let (status, bytes) =
            crate::net::post(&self.peer_url(&url, &mesh), &Value::Object(body).to_jcs(), s.config.timeout)
                .map_err(Error::ForeignUnavailable)?;
        let v = json::parse(&bytes).map_err(|e| Error::Client { code: "E_ENVELOPE".into(), detail: e.to_string() })?;
        if status == 200 && v.get("kind").and_then(Value::as_str) == Some("calculation") {
            return Ok(v);
        }
        let code = ["error", "fault", "outcome"]
            .iter()
            .find_map(|k| v.get(k).and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| format!("status {status}"));
        // A name the forward mesh lists from another mesh (spec-0.7.1 S3): the mesh and the name are kept.
        if code == "E_LISTED_ELSEWHERE" {
            let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            let (mesh, name) = (text("mesh"), text("name"));
            let detail = format!("{name} is listed from {mesh}: that mesh holds its description, not its cells");
            return Err(Error::ListedElsewhere { mesh, name, detail });
        }
        let detail = v.get("detail").and_then(crate::calculus::literal_text).unwrap_or_else(|| code.clone());
        Err(Error::Client { code, detail })
    }

    /// The catalogue label of a name this machine catalogued (`calc`), when it has one.
    pub(crate) fn catalogue_label(&self, name: &str) -> Result<Option<String>, Error> {
        Ok(self.shared.index.catalogue(name)?.map(|(label, _)| label))
    }

    /// The answer to a slice request (C4, D29), when `rest` is a slice of a stored function: its
    /// members (up to 100 as they are, else a summary, the first 100 and the `calc` call), with the
    /// members of a foreign slice fetched first. `None` when the request is not a slice of a stored
    /// function (the caller gives the mesh's own answer then).
    pub(crate) fn slice_answer(&self, rest: &str, per_page: usize) -> Result<Option<Reply>, Error> {
        let s = &self.shared;
        let mesh = self.mesh();
        // A page past the first (`?page=<n>`, datumesh-local 0.5.3) is the same slice's, cut here.
        let (base, page) = split_page(rest)?;
        let Ok(t) = mesh.resolve(&base, true) else { return Ok(None) };
        if t.bound.descriptor.lang != "stored" {
            return Ok(None);
        }
        let cell: &Cell = &t.cell;
        let host = host_of(&cell.ns).to_string();
        let mut fetched = false;
        if !is_unrooted(&host) && !s.index.slice_held(t.rest())? {
            s.may_fetch(&host).map_err(Error::ForeignUnavailable)?;
            if let Some(at) = t.asof() {
                if let Some(why) = s.files_rebound_refusal(&format!("{}/{}", cell.ns, cell.fn_name), at) {
                    return Err(Error::Request(why));
                }
            }
            // Bound by slice_fetch_max as calc's fetch is (datumesh-local 0.5.3): a slice over it is refused.
            s.fetch_slice_read(&format!("{}/{}", cell.ns, cell.fn_name), &cell.args, t.rest())
                .map_err(|e| e.into_error())?;
            fetched = true;
        }
        let now = s.now();
        let asof = t.asof().unwrap_or(&now).to_string();
        let slice_json = crate::calculus::slice_value(
            &CellRef { ns: cell.ns.clone(), fn_name: cell.fn_name.clone(), args: cell.args.clone(), asof: None },
            &cell.fn_hash,
        );
        let slice = Slice::from_value(&slice_json).map_err(|e| Error::Request(format!("slice: {e}")))?;
        // The store keeps the versions it can (a later version held refuses an older one, datumesh-store NotLater), so
        // an as-of answer the store cannot place for every member is built from the receipts as of the instant: each
        // member's version as of `asof`, fetched and verified as a cell read is (the mesh's answer for it).
        let mut values = if t.asof().is_some() && self.slice_needs_fetch(&slice, &asof)? {
            self.slice_as_of(&slice, &asof)?
        } else {
            let mut held = Vec::new();
            for m in s.store.slice_values(&slice, &asof).map_err(|e| Error::Store(e.to_string()))? {
                let bytes = s
                    .store
                    .receipt(&m.version.receipt_hash)
                    .map(|b| b.into_owned())
                    .ok_or_else(|| Error::Store(format!("the receipt {} is not held", m.version.receipt_hash)))?;
                let receipt = Receipt::from_json(&bytes).map_err(|e| Error::Store(e.to_string()))?;
                held.push(Held { cell: m.cell, receipt });
            }
            held
        };
        let open: Vec<String> =
            cell.args.iter().filter(|(_, a)| matches!(a, Arg::Slice)).map(|(k, _)| k.clone()).collect();
        values.sort_by(|a, b| key_cmp(&key_of(a, &open), &key_of(b, &open)));
        let call = call_form_of(&cell.ns, &cell.fn_name, &cell.args, None, None);
        let count = values.len();
        let numbers: Option<Vec<f64>> = (count > 0 && values.iter().all(|m| m.receipt.value().ty() == Type::Number))
            .then(|| {
                values.iter().map(|m| m.receipt.value().lexical().parse::<f64>().ok()).collect::<Option<Vec<f64>>>()
            })
            .flatten();
        // A page of members (up to the page size): each with its call, value and receipt hash, not the whole receipt
        // (datumesh-local 0.5.3, A3). The total is `summary.count`.
        let start = (page - 1).saturating_mul(per_page);
        let mut members = Vec::new();
        for m in values.iter().skip(start).take(per_page) {
            let r = &m.receipt;
            members.push(obj(vec![
                ("call", js(call_form(r.cell()))),
                ("value", r.value().to_value()),
                ("receipt_hash", js(r.hash())),
                ("trust", js(trust_of(r))),
            ]));
        }
        let mut out = vec![("outcome", js(SLICE)), ("slice", js(&call)), ("asof", js(&asof))];
        if count > per_page {
            let mut summary = vec![
                ("count", number_of(&count.to_string())),
                ("first", key_object(&values[0], &open)),
                ("last", key_object(&values[count - 1], &open)),
            ];
            if let Some(nums) = &numbers {
                let sum: f64 = nums.iter().sum();
                let min = nums.iter().copied().fold(f64::INFINITY, f64::min);
                let max = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                summary.push(("min", number_of(&min.to_string())));
                summary.push(("max", number_of(&max.to_string())));
                summary.push(("mean", number_of(&(sum / count as f64).to_string())));
            }
            let aggregate = if numbers.is_some() { "mean" } else { "count" };
            out.push(("summary", obj(summary)));
            out.push(("members", Value::Array(members)));
            out.push(("calc", obj(vec![("formula", js(format!("{aggregate}({call})")))])));
            if page * per_page < count {
                out.push((
                    "next",
                    obj(vec![
                        ("request", js(format!("{call}?page={}", page + 1))),
                        ("page", number_of(&(page + 1).to_string())),
                        ("of", number_of(&count.div_ceil(per_page).to_string())),
                    ]),
                ));
            }
        } else {
            out.push(("members", Value::Array(members)));
        }
        let source = match s.files_host(&host).ok().flatten() {
            Some(files) => Source::Files { origin: files.origin() },
            None if fetched => Source::Fetched,
            None => Source::Local,
        };
        Ok(Some(Reply::new(200, obj(out).to_jcs(), source)))
    }

    /// Whether an as-of slice answer must be built from fetched receipts: a member of the slice has no version the store
    /// holds as of `asof`.
    fn slice_needs_fetch(&self, slice: &Slice, asof: &str) -> Result<bool, Error> {
        let s = &self.shared;
        for m in s.store.slice_values(slice, crate::fetch::END).map_err(|e| Error::Store(e.to_string()))? {
            if s.store.version_asof(&m.cell.id(), asof).map_err(|e| Error::Store(e.to_string()))?.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The slice's members as of `asof`: for each member the store holds, its version as of `asof` (held), else that
    /// version fetched as a cell read as of the instant. A member with no version as of then is not a member.
    fn slice_as_of(&self, slice: &Slice, asof: &str) -> Result<Vec<Held>, Error> {
        let s = &self.shared;
        let mut out = Vec::new();
        for m in s.store.slice_values(slice, crate::fetch::END).map_err(|e| Error::Store(e.to_string()))? {
            let cell = m.cell.clone();
            let id = cell.id();
            let receipt = match s.store.version_asof(&id, asof).map_err(|e| Error::Store(e.to_string()))? {
                Some(v) => {
                    let bytes = s
                        .store
                        .receipt(&v.receipt_hash)
                        .map(|b| b.into_owned())
                        .ok_or_else(|| Error::Store(format!("the receipt {} is not held", v.receipt_hash)))?;
                    Receipt::from_json(&bytes).map_err(|e| Error::Store(e.to_string()))?
                }
                None => {
                    let host = host_of(&cell.ns).to_string();
                    s.may_fetch(&host).map_err(Error::ForeignUnavailable)?;
                    let mut reference =
                        datumesh_core::Reference::new(cell.ns.clone(), cell.fn_name.clone(), cell.args.clone());
                    reference.asof = Some(asof.to_string());
                    let f = s.fetch_cell(&host, &reference).map_err(|e| client_error(&e))?;
                    match f.answer.receipt {
                        Some(r) if r.cell().id() == id => r,
                        _ => continue,
                    }
                }
            };
            out.push(Held { cell, receipt });
        }
        Ok(out)
    }
}

/// A slice request's page: its `?page=<n>` (from 1) taken out of the query, which is otherwise kept. The
/// `page` is the query's after the call's closing parenthesis, so an argument's own `?` is not one.
fn split_page(rest: &str) -> Result<(String, usize), Error> {
    let from = rest.rfind(')').unwrap_or(0);
    let Some(q) = rest[from..].find('?').map(|i| i + from) else { return Ok((rest.to_string(), 1)) };
    let (base, query) = (&rest[..q], &rest[q + 1..]);
    let mut page = 1;
    let mut kept = Vec::new();
    for part in query.split('&') {
        match part.strip_prefix("page=") {
            Some(n) => {
                page = n
                    .parse::<usize>()
                    .ok()
                    .filter(|p| *p >= 1)
                    .ok_or_else(|| Error::Request(format!("page: an integer, at least 1, not {n}")))?;
            }
            None => kept.push(part),
        }
    }
    let base = if kept.is_empty() { base.to_string() } else { format!("{base}?{}", kept.join("&")) };
    Ok((base, page))
}

/// The order of two keys (SPEC 15.13): their scalars in turn, then by length.
fn key_cmp(a: &[datumesh_core::Scalar], b: &[datumesh_core::Scalar]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let o = datumesh_formula::eval::cmp_scalar(x, y);
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}
