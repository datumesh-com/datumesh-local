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
//! members and the `calc` call that aggregates the slice (`mean(...)` for numbers, else `count(...)`). A computed
//! method's slice is answered the same way over the ids its definition lists, with `left_out` for the ids that have no value
//! (`computed_slice`); then there is no `calc` call, which would fail on them.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use datumesh_core::json::{self, Value};
use datumesh_core::{lexical, Answer, AnswerOutcome, Arg, Cell, CellRef, ErrorCode, Manifest, Receipt, Slice, Type};
use datumesh_formula::definition::{add_object_lists, define_function, Callees as FormulaCallees, Definition};
use datumesh_formula::{Ast, Code, DefineError, Env, Node, ReadArg, Signature};

use crate::checks::{Answered, Ask, Said};
use crate::computed_slice::{left_out_text, next_page};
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

pub(crate) fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// A string value.
pub(crate) fn js(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

/// A number from its text (a JSON number when the text is one, else the text).
pub(crate) fn number_of(text: &str) -> Value {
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
/// `fault`, else its outcome) and its detail; or what it said when it stopped. `name` is the function the calculation runs as:
/// a stop of its own names no cell, for the formula asked is none (5.5).
fn answer_failure(reply: &Reply, name: &str) -> Error {
    if let Some(mut said) = reply.stopped() {
        said.cell = said.cell.filter(|c| c.split(['(', '@']).next() != Some(name));
        return Error::Stopped(said);
    }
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
            detail:
                "a cell the formula reads has no value as of the instant (otherwise does not catch a read of one cell \
                     with no value; read it as a lookup, otherwise(at(f(k: *), key), fallback))"
                    .into(),
        };
    }
    let detail = reply.detail.clone().unwrap_or_else(|| code.clone());
    Error::Client { code, detail }
}

/// The functions a formula reads a slice of (an open or a range argument).
fn slice_read_names(ast: &Ast) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut stack = vec![ast.root()];
    while let Some(id) = stack.pop() {
        if let Node::Read { fn_name, args, .. } = ast.node(id) {
            if args.iter().any(|(_, a)| !matches!(a, ReadArg::Expr(_))) {
                names.insert(fn_name.clone());
            }
        }
        stack.extend(ast.children(id));
    }
    names
}

/// The names a formula reads (its cells and slices), by a walk of the canonical AST from its root. A
/// class's dispatch is not a calculation here (its class is not in the environment this compiles
/// in), and is refused.
fn read_names(ast: &Ast) -> Result<BTreeSet<String>, Error> {
    let mut names = BTreeSet::new();
    let mut stack = vec![ast.root()];
    while let Some(id) = stack.pop() {
        match ast.node(id) {
            Node::Read { fn_name, .. } => {
                names.insert(fn_name.clone());
            }
            Node::Dispatch { .. } => {
                return Err(Error::Client {
                    code: "E_CALC_CLASS".into(),
                    detail:
                        "a calc over a class's methods is not supported here: define the function, then calc its cell"
                            .into(),
                })
            }
            _ => {}
        }
        stack.extend(ast.children(id));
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
    callees: &Callees<'_>,
    now: &str,
) -> Result<(String, Option<String>), Error> {
    let mut held: Option<Env> = None;
    for ty in RETURNS {
        let sig = obj(vec![
            ("args", Value::Object(Vec::new())),
            ("order", Value::Array(Vec::new())),
            ("returns", obj(vec![("type", js(ty))])),
        ]);
        let signature = Signature::from_value(&sig).map_err(|e| Error::Define(e.0))?;
        let env = match &mut held {
            Some(env) => {
                env.signature = signature;
                env
            }
            None => {
                let mut env = Env::new(name, signature);
                for (fn_name, descriptor) in functions {
                    env.add_function(fn_name, descriptor).map_err(|e| Error::Define(e.0))?;
                }
                // How the objects of the classes read are listed, as a definition has it (15.13, 16.1).
                add_object_lists(&mut env, callees, now).map_err(|e| match callees.untrusted.take() {
                    Some(input) => Error::UntrustedInput { function: name.to_string(), input },
                    None => define_error(e),
                })?;
                held.insert(env)
            }
        };
        match datumesh_formula::define(canonical, env) {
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
    pub(crate) cell: Cell,
    pub(crate) receipt: Receipt,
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

/// A list in a calculation's lineage: its entry, its slice, its member count and its members hash. One of the rows of a value
/// (`where`, SPEC 15.13) says so in words too, as `rows`.
fn list_entry(entry: &str, slice: Value, members: &str, members_hash: &str) -> Value {
    let rows = datumesh_http::slice::rows_text(&slice);
    let mut out = vec![
        ("entry", js(entry)),
        ("slice", slice),
        ("members", number_of(members)),
        ("members_hash", js(members_hash)),
    ];
    out.extend(rows.map(|text| ("rows", js(text))));
    obj(out)
}

impl Resolver {
    /// The answer to `calc` (C1 to C3): here, or through the forward mesh's `x_calc` when `remote`.
    /// With `checks`, what the checks on the way of what it reads say is beside it (16.10); a forward mesh of an earlier
    /// revision does not say.
    pub(crate) fn calc(
        &self,
        formula: &str,
        asof: Option<&str>,
        remote: bool,
        checks: bool,
    ) -> Result<Answered, Error> {
        if let Some(a) = asof {
            lexical::check_instant(a, "$.asof").map_err(|e| Error::Request(e.to_string()))?;
        }
        if remote {
            return self.calc_remote(formula, asof, checks);
        }
        self.calc_here(formula, asof, checks)
    }

    /// The local calculation (C2, D28, D30).
    fn calc_here(&self, formula: &str, asof: Option<&str>, checks: bool) -> Result<Answered, Error> {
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
        // A read as of a past instant stores nothing: the receipts and manifests it made are kept here, in memory,
        // for its lineage (engine 0.8.1 `keep_unstored`; the evaluation runs on this thread).
        let (reply, unstored) = match asof {
            Some(_) => {
                let (reply, kept) = datumesh_engine::keep_unstored(|| self.get(&request));
                (reply?, kept)
            }
            None => (self.get(&request)?, datumesh_engine::Unstored::default()),
        };
        let receipt = match reply.receipt() {
            Some(r) if reply.status == 200 => r,
            _ => return Err(answer_failure(&reply, &name)),
        };
        if !constant {
            self.bind_new(&name, &def.bytes, &def.fn_hash, &now)?;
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
        let lineage = self.calc_lineage(&receipt, &unstored)?;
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
        let said = checks.then(|| Said::One(self.checks_at(std::iter::once(receipt.cell().clone()), asof)));
        Ok((obj(members), said))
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

    /// The definition of `name` (see [`Resolver::calc_defined`]); a read over the objects of another host's class is tried
    /// again with the class held.
    fn calc_definition(&self, name: &str, canonical: &str, now: &str) -> Result<Definition, Error> {
        match self.calc_defined(name, canonical, now) {
            Err(Error::Client { code, detail }) if code == Code::Unbounded.as_str() => {
                let read = datumesh_formula::read_names(canonical).unwrap_or_default();
                if Callees::new(&self.shared).hold_lists(read.iter().map(String::as_str))? {
                    self.calc_defined(name, canonical, now)
                } else {
                    Err(Error::Client { code, detail })
                }
            }
            other => other,
        }
    }

    /// The definition of `name` (a formula with no arguments), its return type and unit inferred:
    /// the body is compiled against its callees as they are bound now (nothing is bound), and the
    /// result is declared as the function's returns, which the definition then checks (15.2 to 15.10).
    fn calc_defined(&self, name: &str, canonical: &str, now: &str) -> Result<Definition, Error> {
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
        let (ty, unit) = inferred_returns(name, canonical, &functions, &callees, now)?;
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
    /// An answer as of a past instant is not stored, nor are the receipts of the formulas it read and the manifests of
    /// the slices it read fresh (the mesh does not keep a past read): those are the ones the evaluation made, from
    /// `unstored` (engine 0.8.1 `keep_unstored`), when the store does not hold them.
    fn calc_lineage(&self, receipt: &Receipt, unstored: &datumesh_engine::Unstored) -> Result<Vec<Value>, Error> {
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
                    out.push(list_entry(input, slice.to_value(), &set.members.to_string(), &set.members_hash));
                    continue;
                }
                let bytes = match (store.manifest(input), unstored.manifests.get(input)) {
                    (Some(b), _) => b.into_owned(),
                    (None, Some(b)) => b.clone(),
                    (None, None) => return Err(Error::Store(format!("the slice {input} is not held"))),
                };
                let m = Manifest::from_json(&bytes).map_err(|e| Error::Store(e.to_string()))?;
                out.push(list_entry(input, m.slice().to_value(), &m.members().len().to_string(), m.members_hash()));
                continue;
            }
            let bytes = match (store.receipt(input), unstored.receipts.get(input)) {
                (Some(b), _) => b.into_owned(),
                (None, Some(b)) => b.clone(),
                (None, None) => return Err(Error::Store(format!("the input receipt {input} is not held"))),
            };
            let r = Receipt::from_json(&bytes).map_err(|e| Error::Store(e.to_string()))?;
            out.push(obj(vec![
                ("call", js(call_form(r.cell()))),
                ("receipt", js(input)),
                ("publisher", js(host_of(&r.cell().ns))),
                ("trust", js(trust_of(&r))),
            ]));
        }
        Ok(out)
    }

    /// The forward mesh's `x_calc` (C3, D27): the answer as the mesh gives it, memoised nowhere.
    fn calc_remote(&self, formula: &str, asof: Option<&str>, checks: bool) -> Result<Answered, Error> {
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
        let (url, plain) = (self.peer_url(&url, &mesh), Value::Object(body.clone()).to_jcs());
        let send = |body: &[u8]| crate::net::post(&url, body, s.config.timeout).map_err(Error::ForeignUnavailable);
        let (status, bytes) = if checks {
            body.push(("checks".to_string(), Value::Bool(true)));
            match send(&Value::Object(body).to_jcs())? {
                (status, bytes) if crate::checks::not_known(status, &bytes) => send(&plain)?,
                answered => answered,
            }
        } else {
            send(&plain)?
        };
        let v = json::parse(&bytes).map_err(|e| Error::Client { code: "E_ENVELOPE".into(), detail: e.to_string() })?;
        if status == 200 && v.get("kind").and_then(Value::as_str) == Some("calculation") {
            return Ok(if checks { crate::checks::taken_out(v) } else { (v, None) });
        }
        if let Some(said) = crate::resolver::stop_of(&v) {
            return Err(Error::Stopped(said));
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

    /// The answer to a slice request (C4, D29): its members (up to 100 as they are, else a summary, the
    /// first 100 and the `calc` call), with the members of a foreign stored slice fetched first, and those of a
    /// computed method each evaluated. `None` when the request does not resolve to a slice (the caller gives the
    /// mesh's own answer then).
    ///
    /// With its checks (16.10): those of the whole list together, each check once, since its summary counts all the members.
    pub(crate) fn slice_answer(&self, rest: &str, ask: Ask) -> Result<Option<Reply>, Error> {
        let s = &self.shared;
        let per_page = ask.members;
        let mesh = self.mesh();
        // A page past the first (`?page=<n>`, datumesh-local 0.5.3) is the same slice's, cut here.
        let (base, page) = split_page(rest)?;
        let Ok(t) = mesh.resolve(&base, true) else { return Ok(None) };
        let cell: &Cell = &t.cell;
        let host = host_of(&cell.ns).to_string();
        // The clock is read after what the list needs is fetched: the answer is of an instant that has it.
        if let Some(cells) = self.computed_cells(cell, t.asof(), None)? {
            let now = s.now();
            let (members, ids_left_out, source) = self.computed_members(&t, cells, &now)?;
            let asof = t.asof().unwrap_or(&now);
            let left_out = ids_left_out.value();
            let hint = left_out.is_none() && self.calc_reads(&t, asof)?;
            let said = ask.checks.then(|| Said::One(self.checks_at(members.iter().map(|m| m.cell.clone()), t.asof())));
            let mut out = slice_body(&t, members, asof, page, per_page, hint);
            out.extend(left_out.map(|o| ("left_out", o)));
            let body = obj(out);
            let mut reply = Reply::new(200, body.to_jcs(), source);
            reply.detail = left_out_text(&body);
            reply.said = said;
            return Ok(Some(reply));
        }
        let (values, asof, fetched) = self.stored_members(cell, t.rest(), t.asof())?;
        // A value recorded before the rule of 8.1, of another type than its function's, is not served.
        let ty = t.bound.descriptor.signature.returns.ty;
        if let Some(bad) = values.iter().find(|m| m.receipt.value().ty() != ty) {
            return Err(Error::Client {
                code: ErrorCode::ReturnType.as_str().into(),
                detail: format!(
                    "{}: the function returns {}, and the value held is of type {}",
                    call_form(&bad.cell),
                    ty.as_str(),
                    bad.receipt.value().ty().as_str()
                ),
            });
        }
        let said = ask.checks.then(|| Said::One(self.checks_at(values.iter().map(|m| m.cell.clone()), t.asof())));
        let out = slice_body(&t, values, &asof, page, per_page, self.calc_reads(&t, &asof)?);
        let source = match s.files_host(&host).ok().flatten() {
            Some(files) => Source::Files { origin: files.origin() },
            None if fetched => Source::Fetched,
            None => Source::Local,
        };
        let mut reply = Reply::new(200, obj(out).to_jcs(), source);
        reply.said = said;
        Ok(Some(reply))
    }

    /// The members of a stored function's slice `cell`, whose URI is `rest`, as of `asked` or now, those of another host
    /// fetched first: with the instant they are of, and whether they were fetched.
    pub(crate) fn stored_members(
        &self,
        cell: &Cell,
        rest: &str,
        asked: Option<&str>,
    ) -> Result<(Vec<Held>, String, bool), Error> {
        let s = &self.shared;
        let host = host_of(&cell.ns).to_string();
        let mut fetched = false;
        if !is_unrooted(&host) && !s.index.slice_held(rest)? {
            s.may_fetch(&host).map_err(Error::ForeignUnavailable)?;
            if let Some(at) = asked {
                if let Some(why) = s.files_rebound_refusal(&format!("{}/{}", cell.ns, cell.fn_name), at) {
                    return Err(Error::Request(why));
                }
            }
            // Bound by slice_fetch_max as calc's fetch is (datumesh-local 0.5.3): a slice over it is refused.
            s.fetch_slice_read(&format!("{}/{}", cell.ns, cell.fn_name), &cell.args, rest)
                .map_err(|e| e.into_error())?;
            fetched = true;
        }
        let now = s.now();
        let asof = asked.unwrap_or(&now).to_string();
        let slice_json = crate::calculus::slice_value(
            &CellRef { ns: cell.ns.clone(), fn_name: cell.fn_name.clone(), args: cell.args.clone(), asof: None },
            &cell.fn_hash,
        );
        let slice = Slice::from_value(&slice_json).map_err(|e| Error::Request(format!("slice: {e}")))?;
        // The store keeps the versions it can (a later version held refuses an older one, datumesh-store NotLater), so
        // an as-of answer the store cannot place for every member is built from the receipts as of the instant: each
        // member's version as of `asof`, fetched and verified as a cell read is (the mesh's answer for it).
        // A list of an unrooted host has no mesh to ask: the store holds its versions and answers it as of the instant (a
        // cell with no version by then is not a member).
        let values = if asked.is_some() && !is_unrooted(&host) && self.slice_needs_fetch(&slice, &asof)? {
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
        Ok((values, asof, fetched))
    }

    /// Whether a calc as of `asof` reads the slice `t` is of: a formula names a function without a pin, so a slice pinned
    /// to another function than the name is bound to then has no `calc` call that answers it.
    fn calc_reads(&self, t: &datumesh_http::call::Target, asof: &str) -> Result<bool, Error> {
        let Some(pin) = &t.pin else { return Ok(true) };
        let bound = self.shared.store.resolve_binding(&t.fn_name(), asof).map_err(|e| Error::Store(e.to_string()))?;
        Ok(bound.is_some_and(|b| b.fn_hash == *pin))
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
    /// version fetched as a cell read as of the instant. One the host says has no value then is not a member; any other
    /// answer without a receipt fails the read, naming the cell.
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
                    let f = s.fetch_cell(&host, &reference).map_err(|e| match client_error(&e) {
                        Error::Client { code, detail } => {
                            Error::Client { code, detail: format!("{}: {detail}", call_form(&cell)) }
                        }
                        e => e,
                    })?;
                    match &f.answer.receipt {
                        Some(r) if r.cell().id() == id => r.clone(),
                        Some(_) => {
                            return Err(Error::Client {
                                code: ErrorCode::FnHashMismatch.as_str().into(),
                                detail: format!("{}: {host} answers for another function's cell", call_form(&cell)),
                            })
                        }
                        None if no_value(&f.answer) => continue,
                        // Not known to have no value: a list without the cell would be silently short.
                        None => return Err(no_answer(&cell, &host, &f.answer)),
                    }
                }
            };
            out.push(Held { cell, receipt });
        }
        Ok(out)
    }
}

/// Whether a host's answer says that the cell has no value as of the instant: `not_covered`, plain, with a withdrawal, or
/// with its name not bound by then. The codes that say who may answer instead (a listed name, a suspended namespace) do
/// not say that; nor does a stop, which nothing passes over (15.12).
fn no_value(a: &Answer) -> bool {
    a.outcome == AnswerOutcome::NotCovered && a.stop.is_none() && matches!(a.error, None | Some(ErrorCode::NameUnbound))
}

/// The error of a list one of whose cells its host did not answer: the answer's code (else its outcome) and the cell.
fn no_answer(cell: &Cell, host: &str, a: &Answer) -> Error {
    if let Some(said) = &a.stop {
        return Error::Stopped(said.clone());
    }
    let outcome = a.outcome.as_str();
    let code = match (a.error, a.outcome) {
        (Some(c), _) => c.as_str(),
        (None, AnswerOutcome::RateLimited) => "E_RATE_LIMITED",
        (None, _) => outcome,
    };
    Error::Client {
        code: code.to_string(),
        detail: format!("{}: {host} answers {outcome}, so the list cannot be given whole", call_form(cell)),
    }
}

/// The members of a slice's answer (D29): `outcome`, `slice`, `asof`, and the members of `page`, with a `summary`, the
/// `calc` call and `next` when there are more than a page's. `values` in any order: sorted here by key. `next` asks for
/// the same slice as `t` does: the pin and the instant the request named are in it. The `calc` call has the instant the
/// request named (`asof`, as the calc tool takes it), and is left out when `hint` is false.
fn slice_body(
    t: &datumesh_http::call::Target,
    mut values: Vec<Held>,
    asof: &str,
    page: usize,
    per_page: usize,
    hint: bool,
) -> Vec<(&'static str, Value)> {
    let cell = &t.cell;
    let open: Vec<String> = cell.args.iter().filter(|(_, a)| matches!(a, Arg::Slice)).map(|(k, _)| k.clone()).collect();
    values.sort_by(|a, b| key_cmp(&key_of(a, &open), &key_of(b, &open)));
    let call = call_form_of(&cell.ns, &cell.fn_name, &cell.args, None, None);
    let count = values.len();
    let numbers: Option<Vec<f64>> = (count > 0 && values.iter().all(|m| m.receipt.value().ty() == Type::Number))
        .then(|| values.iter().map(|m| m.receipt.value().lexical().parse::<f64>().ok()).collect::<Option<Vec<f64>>>())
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
    let mut out = vec![("outcome", js(SLICE)), ("slice", js(&call)), ("asof", js(asof))];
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
        if hint {
            let mut calc = vec![("formula", js(format!("{aggregate}({call})")))];
            calc.extend(t.asof().map(|a| ("asof", js(a))));
            out.push(("calc", obj(calc)));
        }
        let pinned = call_form_of(&cell.ns, &cell.fn_name, &cell.args, t.pin.as_deref(), None);
        out.extend(next_page(&pinned, t.asof(), page, per_page, count).map(|n| ("next", n)));
    } else {
        out.push(("members", Value::Array(members)));
    }
    out
}

/// A slice request's page: its `?page=<n>` (from 1) taken out of the query, which is otherwise kept. The
/// `page` is the query's after the call's closing parenthesis, so an argument's own `?` is not one.
pub(crate) fn split_page(rest: &str) -> Result<(String, usize), Error> {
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
