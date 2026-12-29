//! The MCP verb `whatif` (CONTRACT-build2-part3-calculus E6): the spreadsheet what-if, a scenario
//! and never a fact. A cell of a local namespace is evaluated here, by the shared engine
//! (`Engine::whatif`, E1 and E2). Any other cell is asked of its mesh's `whatif` endpoint (spec-0.6.0
//! 5.9), and the answer is checked against the request with core's `check_answer`. Nothing is
//! stored, signed or memoised in either case, and the answer carries no receipt.
//!
//! A scenario is the answer the books would give if the change were recorded. The cells given a value that are not recorded
//! are named in the answer (`not_recorded`, provisional). A mesh whose document does not say that its what-ifs follow this
//! rule is told of once.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::Arc;

use datumesh_core::json::{self, Value};
use datumesh_core::{
    check_answer, lexical, Answer, Arg, Args, Cell, CellRef, Checks, Keys, Request, Scalar, Scenario, Slice, Type,
};
use datumesh_engine::{EngineError, Figure, Overrides, ScenarioAnswer, Solve};

use crate::calc::{js, number_of, obj, split_page, PAGE};
use crate::checks::{Answered, Ask, Said};
use crate::computed_slice::{next_page, LeftOut};
use crate::fetch::{host_of, with_changed, END};
use crate::gate::is_unrooted;
use crate::resolver::{call_form, call_form_of, client_error, is_slice_page, stop_of, stopped_error};
use crate::{Error, Resolver};

/// An override of a `whatif` request as the tool is given it: a cell with a plain literal, or a
/// stored slice with members added (cell and literal) and removed (cells).
#[derive(Clone, Debug)]
pub(crate) enum OverrideArg {
    /// `cell` answers `value`.
    Value {
        /// The cell (a call, or a cell URI).
        cell: String,
        /// The plain literal, typed by the cell's return type.
        value: Value,
    },
    /// The slice `slice` changes: `add` (cell and literal) and `remove` (cells).
    Slice {
        /// The slice (a call whose open arguments are left open).
        slice: String,
        /// The added members.
        add: Vec<(String, Value)>,
        /// The removed members.
        remove: Vec<String>,
    },
}

/// The solve of a `whatif` request: find `vary` (a number cell) in `[lo, hi]` at which `target`
/// (a number cell) equals `equals`.
#[derive(Clone, Debug)]
pub(crate) struct SolveArg {
    /// The cell to vary.
    pub(crate) vary: String,
    /// The cell whose value must equal `equals`.
    pub(crate) target: String,
    /// The value the target must have.
    pub(crate) equals: Value,
    /// The interval's lower end.
    pub(crate) lo: Value,
    /// The interval's upper end.
    pub(crate) hi: Value,
}

/// A `whatif` request as the tool reads it.
#[derive(Clone, Debug)]
pub(crate) struct WhatifArgs {
    /// The cell asked for: a call (or a cell URI).
    pub(crate) request: String,
    /// The overrides, in the order given.
    pub(crate) overrides: Vec<OverrideArg>,
    /// The instant, when given.
    pub(crate) asof: Option<String>,
    /// The solve, when given.
    pub(crate) solve: Option<SolveArg>,
    /// Whether what the checks on the figure's way say is asked too (16.10).
    pub(crate) checks: bool,
}

/// The most requests one `whatif` may ask under one set of overrides (provisional).
const MAX_REQUESTS: usize = 64;

/// Several requests under one set of overrides (provisional).
#[derive(Clone, Debug)]
pub(crate) struct WhatifMany {
    /// The cells asked for, each a call (or a cell URI).
    pub(crate) requests: Vec<String>,
    /// The overrides, in the order given.
    pub(crate) overrides: Vec<OverrideArg>,
    /// The instant, when given: one for all.
    pub(crate) asof: Option<String>,
    /// Whether what the checks on each figure's way say is asked too (16.10).
    pub(crate) checks: bool,
}

/// A cell with its reference, its cell and its function's return type.
#[derive(Clone, Debug)]
struct Resolved {
    reference: CellRef,
    cell: Cell,
    ty: Type,
}

/// A slice with its reference and its function's hash (a slice is not a cell).
#[derive(Clone, Debug)]
struct SliceRef {
    reference: CellRef,
    fn_hash: String,
}

/// A resolved override, with its typed values.
#[derive(Clone, Debug)]
enum Ov {
    Value { cell: Resolved, value: Scalar },
    Slice { slice: SliceRef, id: String, add: Vec<(Resolved, Scalar)>, remove: Vec<Resolved> },
}

impl Ov {
    /// The id the canonical order sorts by (5.9): the cell's, or the slice's.
    fn id(&self) -> String {
        match self {
            Ov::Value { cell, .. } => cell.cell.id(),
            Ov::Slice { id, .. } => id.clone(),
        }
    }
}

/// The most cells `not_recorded` names.
const MOST_NAMED: usize = 10;

/// The change a `whatif` asks for: its overrides, resolved.
pub(crate) struct Change {
    /// As they were written.
    ovs: Vec<Ov>,
    /// In the canonical order (5.9): as the answer lists them.
    canonical: Vec<Ov>,
    /// Whether the request named no instant: every one it is then asked as of is its arrival, pinned here.
    current: bool,
    /// The calls of the cells given a value that are not recorded, once an answer said which.
    not_recorded: OnceCell<Vec<String>>,
}

impl Change {
    fn new(ovs: Vec<Ov>, current: bool) -> Change {
        let mut canonical = ovs.clone();
        for o in &mut canonical {
            if let Ov::Slice { add, remove, .. } = o {
                add.sort_by_cached_key(|(r, _)| r.cell.id());
                remove.sort_by_cached_key(|r| r.cell.id());
            }
        }
        canonical.sort_by_cached_key(Ov::id);
        Change { ovs, canonical, current, not_recorded: OnceCell::new() }
    }

    /// The cells it gives a value, as they were written.
    fn given(&self) -> impl Iterator<Item = &Resolved> {
        self.ovs.iter().flat_map(|o| {
            let (one, many) = match o {
                Ov::Value { cell, .. } => (Some(cell), None),
                Ov::Slice { add, .. } => (None, Some(add.iter().map(|(c, _)| c))),
            };
            one.into_iter().chain(many.into_iter().flatten())
        })
    }

    /// The cells it removes.
    fn removed(&self) -> impl Iterator<Item = &Resolved> {
        self.ovs.iter().flat_map(|o| match o {
            Ov::Value { .. } => &[][..],
            Ov::Slice { remove, .. } => &remove[..],
        })
    }

    /// The ids of the cells it changes, and of the one a solve varies: what is recorded for them is not read.
    fn changed(&self, vary: Option<&Resolved>) -> Arc<HashSet<String>> {
        Arc::new(self.given().chain(self.removed()).chain(vary).map(|c| c.cell.id()).collect())
    }
}

/// The solve of a resolved request.
struct SolveReq {
    vary: Resolved,
    target: Resolved,
    equals: Scalar,
    lo: Scalar,
    hi: Scalar,
}

/// The literal of a plain JSON value (a string, a number or a boolean), as its text.
pub(crate) fn literal_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        other => other.as_number_text().map(str::to_string),
    }
}

/// A plain literal typed by `ty` (E_CANON_TYPE when it does not fit).
fn typed_literal(ty: Type, v: &Value) -> Result<Scalar, Error> {
    let text = literal_text(v).ok_or_else(|| Error::Client {
        code: "E_CANON_TYPE".into(),
        detail: "a value is a plain literal: a string, a number or a boolean".into(),
    })?;
    Scalar::from_lexical(ty, &text)
        .map_err(|e| Error::Client { code: "E_CANON_TYPE".into(), detail: format!("{text}: {e}") })
}

/// The lexical form of a scalar, as the tool's values are written.
fn lexical_value(s: &Scalar) -> Value {
    match s {
        Scalar::Boolean(b) => Value::Bool(*b),
        other => Value::String(other.lexical().to_string()),
    }
}

/// A slice's JSON form (5.6, 5.9): its open arguments are `"*"`. Its id is the slice's.
pub(crate) fn slice_value(c: &CellRef, fn_hash: &str) -> Value {
    let args = c
        .args
        .iter()
        .map(|(k, a)| {
            let v = match a {
                Arg::Value(s) => s.to_value(),
                Arg::Slice => Value::String("*".into()),
            };
            (k.clone(), v)
        })
        .collect();
    Value::Object(vec![
        ("args".into(), Value::Object(args)),
        ("fn".into(), Value::String(c.fn_name.clone())),
        ("fn_hash".into(), Value::String(fn_hash.to_string())),
        ("ns".into(), Value::String(c.ns.clone())),
    ])
}

/// A slice's id, from its JSON form.
fn slice_id(c: &CellRef, fn_hash: &str) -> Result<String, Error> {
    Slice::from_value(&slice_value(c, fn_hash))
        .map(|s| s.id().to_string())
        .map_err(|e| Error::Request(format!("slice: {e}")))
}

/// The overrides in the envelope's form (5.9), in the canonical order given.
fn core_overrides(ovs: &[Ov]) -> Result<Value, Error> {
    let mut items = Vec::new();
    for o in ovs {
        items.push(match o {
            Ov::Value { cell, value } => {
                Value::Object(vec![("cell".into(), cell.cell.to_value()), ("value".into(), value.to_value())])
            }
            Ov::Slice { slice, add, remove, .. } => {
                let slice_json = Slice::from_value(&slice_value(&slice.reference, &slice.fn_hash))
                    .map_err(|e| Error::Request(format!("slice: {e}")))?;
                Value::Object(vec![
                    (
                        "add".into(),
                        Value::Array(
                            add.iter()
                                .map(|(c, v)| {
                                    Value::Object(vec![
                                        ("cell".into(), c.cell.to_value()),
                                        ("value".into(), v.to_value()),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    ("remove".into(), Value::Array(remove.iter().map(|c| c.cell.to_value()).collect())),
                    ("slice".into(), slice_json.to_value()),
                ])
            }
        });
    }
    Ok(Value::Array(items))
}

/// The error of an engine refusal, as the tool reports it: `not_covered` with its fault, what a cell
/// that stopped said, or the override's code.
fn engine_error(e: EngineError) -> Error {
    match e {
        EngineError::Override(code) => Error::Client { code: code.clone(), detail: code },
        EngineError::NotCovered { fault } => {
            Error::Client { code: "not_covered".into(), detail: fault.map(|f| f.to_string()).unwrap_or_default() }
        }
        EngineError::Stopped(s) => stopped_error(&s),
        EngineError::WhatifNoSolution => {
            Error::Client { code: "not_covered".into(), detail: "E_WHATIF_NO_SOLUTION".into() }
        }
        EngineError::BudgetExceeded { fuel } => {
            Error::Client { code: "E_EVAL_UNAVAILABLE".into(), detail: crate::fetch::scenario_over_the_limit(fuel) }
        }
        other => Error::Client { code: "E_EVAL_UNAVAILABLE".into(), detail: other.to_string() },
    }
}

/// The overrides as the engine takes them.
fn engine_overrides(ovs: &[Ov]) -> Overrides {
    let mut overrides = Overrides::new();
    for o in ovs {
        overrides = match o {
            Ov::Value { cell, value } => overrides.value(cell.reference.clone(), value.clone()),
            Ov::Slice { slice, add, remove, .. } => overrides.slice(
                slice.reference.clone(),
                add.iter().map(|(c, v)| (c.reference.clone(), v.clone())).collect(),
                remove.iter().map(|c| c.reference.clone()).collect(),
            ),
        };
    }
    overrides
}

/// The solve as the engine takes it.
fn engine_solve(s: &SolveReq) -> Solve {
    Solve::new(s.vary.reference.clone(), s.target.reference.clone(), s.equals.clone(), s.lo.clone(), s.hi.clone())
}

/// The members that name the cells given a value and not recorded: at most ten, and how many there are when more.
fn not_recorded_members(calls: &[String]) -> Vec<(&'static str, Value)> {
    if calls.is_empty() {
        return Vec::new();
    }
    let mut m = vec![("not_recorded", Value::Array(calls.iter().take(MOST_NAMED).map(js).collect()))];
    if calls.len() > MOST_NAMED {
        m.push(("not_recorded_total", number_of(&calls.len().to_string())));
    }
    m
}

/// `result`, a scenario as [`scenario_result`] gives it, with the cells of `calls` named.
fn with_not_recorded(mut result: Value, calls: &[String]) -> Value {
    if let Value::Object(m) = &mut result {
        // Kept in the order of the names, as every member.
        let at = m.iter().position(|(k, _)| k.as_str() > "not_recorded").unwrap_or(m.len());
        for (i, (k, v)) in not_recorded_members(calls).into_iter().enumerate() {
            m.insert(at + i, (k.to_string(), v));
        }
    }
    result
}

/// The engine's scenario answer, as [`scenario_result`] gives it, with its checks when they were asked.
fn scenario_of(
    answer: &ScenarioAnswer,
    change: &Change,
    not_recorded: &[String],
    checks: Option<Checks>,
) -> Result<Answered, Error> {
    let shape = |e: datumesh_core::Error| Error::Client { code: "E_ENVELOPE".into(), detail: e.to_string() };
    let overrides = core_overrides(&change.canonical)?;
    let mut sc = Scenario::new(answer.cell.clone(), answer.value.clone(), &answer.asof, &overrides).map_err(shape)?;
    if let Some((vary, value)) = &answer.solved {
        sc = sc.with_solved(vary.clone(), value.clone()).map_err(shape)?;
    }
    let envelope = Answer::scenario(sc).to_value();
    let result = scenario_result(&envelope.get("scenario").cloned().unwrap_or(Value::Null))?;
    Ok((with_not_recorded(result, not_recorded), checks.map(Said::One)))
}

impl Resolver {
    /// The reference of a call, its function's hash as bound at `asof` (or now), and its return type.
    fn resolve_fn(&self, text: &str, asof: Option<&str>) -> Result<(CellRef, String, Type), Error> {
        let call = self.call_of(text, None)?;
        let name = format!("{}/{}", call.cell.ns, call.cell.fn_name);
        let fn_hash = match call.fn_hash.clone() {
            Some(h) => h,
            None => self
                .shared
                .store
                .resolve_binding(&name, asof.unwrap_or(END))
                .map_err(|e| Error::Store(e.to_string()))?
                .map(|b| b.fn_hash)
                .ok_or_else(|| Error::Request(format!("{name} is not bound as of the request")))?,
        };
        let bytes = self
            .shared
            .store
            .descriptor(&fn_hash)
            .ok_or_else(|| Error::Store(format!("descriptor {fn_hash} is not stored")))?;
        let d = crate::fetch::parse_signature_of(&bytes).map_err(|e| Error::Store(e.to_string()))?;
        Ok((call.cell, fn_hash, d.signature.returns.ty))
    }

    /// A cell (every argument a single value) of a call.
    fn resolve_cell(&self, text: &str, asof: Option<&str>) -> Result<Resolved, Error> {
        let (reference, fn_hash, ty) = self.resolve_fn(text, asof)?;
        let cell = reference.resolve(&fn_hash).map_err(|e| Error::Request(e.to_string()))?;
        Ok(Resolved { reference, cell, ty })
    }

    /// The scenario of a `whatif` request (E6), as [`scenario_result`] gives it.
    pub(crate) fn whatif(&self, a: &WhatifArgs) -> Result<Answered, Error> {
        if a.overrides.is_empty() && a.solve.is_none() {
            return Err(Error::Request("whatif: overrides, or solve, or both".into()));
        }
        if let Some(t) = &a.asof {
            lexical::check_instant(t, "$.asof").map_err(|e| Error::Request(e.to_string()))?;
        }
        let asof = a.asof.as_deref();
        // A slice's page past the first (`?page=<n>`), as `get` takes it.
        let (request, page) = if is_slice_page(&a.request) { split_page(&a.request)? } else { (a.request.clone(), 1) };
        let target = self.resolve_cell(&request, asof)?;
        let change = self.change_of(&a.overrides, asof)?;
        let solve = match &a.solve {
            None => None,
            Some(s) => Some(SolveReq {
                vary: self.resolve_cell(&s.vary, asof)?,
                target: self.resolve_cell(&s.target, asof)?,
                equals: typed_literal(Type::Number, &s.equals)?,
                lo: typed_literal(Type::Number, &s.lo)?,
                hi: typed_literal(Type::Number, &s.hi)?,
            }),
        };
        self.refuse_conflict(&change, solve.as_ref(), asof)?;
        self.whatif_of(&target, asof, &change, solve.as_ref(), page, a.checks)
    }

    /// Refuses a change that contradicts itself (5.9), with a sentence that names the cell, before anything is fetched or
    /// asked.
    fn refuse_conflict(&self, change: &Change, solve: Option<&SolveReq>, asof: Option<&str>) -> Result<(), Error> {
        let engine = self.mesh().engine().clone();
        match engine.override_conflict(&engine_overrides(&change.ovs), solve.map(engine_solve).as_ref(), asof) {
            Ok(Some(c)) => Err(Error::Client { code: c.code.to_string(), detail: c.to_string() }),
            // An override that cannot be read is refused where the change is worked out.
            Ok(None) | Err(_) => Ok(()),
        }
    }

    /// Whether the function `fn_hash` is a recorded one, as its definition held here says.
    fn is_recorded(&self, fn_hash: &str) -> bool {
        self.shared.store.descriptor(fn_hash).is_some_and(|d| crate::fetch::is_stored_descriptor(&d))
    }

    /// Before the engine is asked: another mesh's lists from which the change removes a cell that is not held here. The
    /// engine takes a cell out of a list only when it is recorded.
    fn hold_removed(&self, change: &Change, asof: Option<&str>) -> Result<(), Error> {
        let at = asof.unwrap_or(END);
        for o in &change.ovs {
            let Ov::Slice { slice, remove, .. } = o else { continue };
            if is_unrooted(host_of(&slice.reference.ns)) || !self.is_recorded(&slice.fn_hash) {
                continue;
            }
            let held = |c: &Resolved| self.shared.store.stored_asof(&c.cell.id(), at).is_ok_and(|v| v.is_some());
            if !remove.iter().all(held) {
                let name = format!("{}/{}", slice.reference.ns, slice.reference.fn_name);
                let added = self.shared.hold_list(&name, &slice.reference.args).map_err(|stop| stop.into_error())?;
                self.whatif_wrote(&added);
            }
        }
        Ok(())
    }

    /// The calls of the cells the change gives a value that are not recorded, of those the engine does not find here
    /// (`given`): one of another mesh may be recorded there and not held here, so that mesh is asked. The same for every
    /// answer under one change.
    fn not_recorded<'c>(&self, change: &'c Change, given: &[Cell], asof: Option<&str>) -> &'c [String] {
        change.not_recorded.get_or_init(|| {
            let new = |c: &&Cell| is_unrooted(host_of(&c.ns)) || self.not_recorded_there(c, asof);
            given.iter().filter(new).map(call_form).collect()
        })
    }

    /// Whether another mesh says that its cell `c` has no value. One that it does not tell is not said to be new.
    fn not_recorded_there(&self, c: &Cell, asof: Option<&str>) -> bool {
        let mut reference = datumesh_core::Reference::new(c.ns.clone(), c.fn_name.clone(), c.args.clone());
        reference.asof = asof.map(str::to_string);
        let text = datumesh_core::format_reference(&reference);
        let reply = self.answer(&text, &std::cell::Cell::new(false), Ask::plain(1));
        reply.is_ok_and(|r| r.outcome().as_deref() == Some("not_covered"))
    }

    /// The calls of the `count` cells that the mesh which worked a scenario out says are not recorded: it gives their number
    /// alone. All that the change gives a value, when there are no more; else each is asked for.
    fn those_not_recorded(
        &self,
        change: &Change,
        vary: Option<&Resolved>,
        count: usize,
        asof: Option<&str>,
    ) -> Vec<String> {
        if count == 0 {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let mut given: Vec<&Cell> = change
            .given()
            .chain(vary)
            .map(|c| &c.cell)
            .filter(|c| seen.insert(c.id()) && self.is_recorded(&c.fn_hash))
            .collect();
        if given.len() != count {
            given.retain(|c| self.not_recorded_there(c, asof));
        }
        given.into_iter().map(call_form).collect()
    }

    /// The cells of the slice of cells `slice` of a recorded function as the change leaves it, of its `recorded` ones.
    pub(crate) fn whatif_list(
        &self,
        change: &Change,
        slice: &Slice,
        recorded: Vec<Cell>,
        asof: Option<&str>,
    ) -> Result<Vec<Cell>, Error> {
        let engine = self.mesh().engine().clone();
        engine.whatif_list(slice, recorded, asof, &engine_overrides(&change.ovs)).map_err(engine_error)
    }

    /// The scenario of `target` (of page `page` of it, when it is a slice of a computed method).
    fn whatif_of(
        &self,
        target: &Resolved,
        asof: Option<&str>,
        change: &Change,
        solve: Option<&SolveReq>,
        page: usize,
        checks: bool,
    ) -> Result<Answered, Error> {
        let here = is_unrooted(host_of(&target.cell.ns));
        if here {
            self.hold_removed(change, asof)?;
        }
        if target.cell.is_slice() {
            if let Some(cells) = self.computed_cells(&target.cell, asof, here.then_some(change))? {
                if solve.is_some() || !here {
                    let why = if solve.is_some() { "with solve" } else { "of another mesh's method" };
                    return Err(Error::Request(format!("whatif {why} takes one cell, not a slice: name one member")));
                }
                return self.whatif_slice(target, cells, asof, change, page, checks);
            }
        }
        if here {
            self.whatif_here(target, asof, change, solve, checks)
        } else {
            self.whatif_remote(target, asof, change, solve, checks)
        }
    }

    /// The scenario of a local computed method's slice: that of each of its `cells`, as its own question, all as of one
    /// instant, with no receipt; `left_out` counts the ids with no value over the whole list. A page of members, `summary`
    /// (the count) and `next` when there are more than a page's. With `checks`, those of every member are added up: a
    /// check that two members share counts for each.
    fn whatif_slice(
        &self,
        target: &Resolved,
        cells: Vec<Cell>,
        asof: Option<&str>,
        change: &Change,
        page: usize,
        checks: bool,
    ) -> Result<Answered, Error> {
        let at = asof.map_or_else(|| self.shared.now(), str::to_string);
        let (mut members, mut left_out) = (Vec::new(), LeftOut::default());
        let one = |cell: Cell| {
            let reference = CellRef { args: cell.args.clone(), ..target.reference.clone() };
            Resolved { reference, cell, ty: target.ty }
        };
        let each: Vec<Resolved> = cells.into_iter().map(one).collect();
        let mut said = checks.then(Checks::default);
        for answer in self.whatif_here_each(&each, &at, change, checks)? {
            match answer {
                Ok((sc, of)) => {
                    if let (Some(all), Some(Said::One(c))) = (&mut said, of) {
                        all.add(c);
                    }
                    members.push(obj(vec![
                        ("call", sc.get("call").cloned().unwrap_or(Value::Null)),
                        ("value", sc.get("value").cloned().unwrap_or(Value::Null)),
                    ]))
                }
                Err(Error::Client { code, detail }) if code == "not_covered" => {
                    left_out.add(if detail.is_empty() { code } else { detail })
                }
                Err(Error::Stopped(said)) => left_out.add_stopped(&said.text),
                Err(Error::Client { code, .. }) if code == "E_EVAL_UNAVAILABLE" => left_out.add(code),
                Err(e) => return Err(e),
            }
        }
        let (call, count) = (slice_call(&target.reference), members.len());
        let shown = members.into_iter().skip((page - 1).saturating_mul(PAGE)).take(PAGE).collect();
        let overrides = overrides_result(&core_overrides(&change.canonical)?);
        let mut m = vec![("asof", js(&at)), ("members", Value::Array(shown))];
        // None when no member has a value: nothing was answered.
        m.extend(not_recorded_members(change.not_recorded.get().map_or(&[][..], Vec::as_slice)));
        m.push(("outcome", js("scenario")));
        m.push(("overrides", Value::Array(overrides)));
        m.push(("slice", js(&call)));
        if count > PAGE {
            m.push(("summary", obj(vec![("count", number_of(&count.to_string()))])));
        }
        m.extend(next_page(&call, None, page, PAGE, count).map(|n| ("next", n)));
        m.extend(left_out.value().map(|o| ("left_out", o)));
        Ok((obj(m), said.map(Said::One)))
    }

    /// The overrides of a request, resolved; `asof` is the instant the request itself named.
    fn change_of(&self, given: &[OverrideArg], asof: Option<&str>) -> Result<Change, Error> {
        let mut ovs = Vec::new();
        for o in given {
            ovs.push(match o {
                OverrideArg::Value { cell, value } => {
                    let c = self.resolve_cell(cell, asof)?;
                    let v = typed_literal(c.ty, value)?;
                    Ov::Value { cell: c, value: v }
                }
                OverrideArg::Slice { slice, add, remove } => {
                    let (reference, fn_hash, _) = self.resolve_fn(slice, asof)?;
                    let id = slice_id(&reference, &fn_hash)?;
                    let mut members = Vec::new();
                    for (c, v) in add {
                        let r = self.resolve_cell(c, asof)?;
                        let value = typed_literal(r.ty, v)?;
                        members.push((r, value));
                    }
                    let mut gone = Vec::new();
                    for c in remove {
                        gone.push(self.resolve_cell(c, asof)?);
                    }
                    Ov::Slice { slice: SliceRef { reference, fn_hash }, id, add: members, remove: gone }
                }
            });
        }
        Ok(Change::new(ovs, asof.is_none()))
    }

    /// The scenarios of several requests under one set of overrides and as of one instant (provisional): one answer for
    /// each, in the order asked, with its own error. Local cells are evaluated together, so what they share is evaluated
    /// once; a slice and a cell of another mesh are asked on their own. An override that cannot be read refuses them all.
    pub(crate) fn whatif_many(&self, a: &WhatifMany) -> Result<Vec<Result<Answered, Error>>, Error> {
        if a.overrides.is_empty() {
            return Err(Error::Request("whatif: several requests need overrides".into()));
        }
        if a.requests.len() > MAX_REQUESTS {
            let detail = format!("{} requests in one whatif; at most {MAX_REQUESTS}", a.requests.len());
            return Err(Error::Client { code: "E_CANON_LIMIT".into(), detail });
        }
        if let Some(t) = &a.asof {
            lexical::check_instant(t, "$.asof").map_err(|e| Error::Request(e.to_string()))?;
        }
        let change = self.change_of(&a.overrides, a.asof.as_deref())?;
        self.refuse_conflict(&change, None, a.asof.as_deref())?;
        let at = a.asof.clone().unwrap_or_else(|| self.shared.now());
        let mut answers: Vec<Option<Result<Answered, Error>>> = Vec::new();
        let (mut here, mut places) = (Vec::new(), Vec::new());
        for (i, request) in a.requests.iter().enumerate() {
            let read = || -> Result<(Resolved, usize), Error> {
                let (request, page) = if is_slice_page(request) { split_page(request)? } else { (request.clone(), 1) };
                Ok((self.resolve_cell(&request, a.asof.as_deref())?, page))
            };
            answers.push(match read() {
                Err(e) => Some(Err(e)),
                Ok((target, _)) if !target.cell.is_slice() && is_unrooted(host_of(&target.cell.ns)) => {
                    here.push(target);
                    places.push(i);
                    None
                }
                Ok((target, page)) => Some(self.whatif_of(&target, Some(&at), &change, None, page, a.checks)),
            });
        }
        if !here.is_empty() {
            self.hold_removed(&change, a.asof.as_deref())?;
        }
        for (i, answer) in places.into_iter().zip(self.whatif_here_each(&here, &at, &change, a.checks)?) {
            answers[i] = Some(answer);
        }
        Ok(answers.into_iter().flatten().collect())
    }

    /// The scenario of each of `targets`, local cells, as of `at`: evaluated in one request of the engine. When a foreign
    /// input could not be had for one of them, each is asked on its own instead, so that the failure is that one's.
    fn whatif_here_each(
        &self,
        targets: &[Resolved],
        at: &str,
        change: &Change,
        checks: bool,
    ) -> Result<Vec<Result<Answered, Error>>, Error> {
        if targets.len() > 1 {
            let refs: Vec<CellRef> = targets.iter().map(|t| t.reference.clone()).collect();
            let (overrides, changed) = (engine_overrides(&change.ovs), change.changed(None));
            let engine = self.mesh().engine().clone();
            // A pinned now is given as one: the engine keeps nothing of a scenario whose instant was named.
            let ask = || match change.current {
                true => engine.whatif_many_current(&refs, at, &overrides),
                false => engine.whatif_many(&refs, Some(at), &overrides),
            };
            let asked = self.shared.evaluating(|| with_changed(changed.clone(), ask));
            if let Ok((answers, ctx)) = asked {
                if ctx.unavailable.is_none() {
                    self.whatif_wrote(&ctx.added);
                    let answers = answers.map_err(engine_error)?;
                    let one = |a: Result<ScenarioAnswer, EngineError>| {
                        let a = a.map_err(engine_error)?;
                        let new = self.not_recorded(change, &a.not_recorded, Some(at));
                        scenario_of(&a, change, new, checks.then(|| self.scenario_checks(&a)))
                    };
                    return Ok(answers.into_iter().map(one).collect());
                }
                self.whatif_wrote(&ctx.added);
            }
        }
        Ok(targets.iter().map(|t| self.whatif_here(t, Some(at), change, None, checks)).collect())
    }

    /// The versions a scenario's fetches kept, this process's own writes: told, then accounted for (not caught up, which
    /// would clear the memo).
    fn whatif_wrote(&self, added: &[String]) {
        let mesh = self.mesh_now();
        for c in added {
            mesh.stored_version_added(c);
        }
        self.own_writes_told(&mesh, added);
    }

    /// What the checks on the way of a scenario's figure say, with its overrides in place (16.10).
    fn scenario_checks(&self, answer: &ScenarioAnswer) -> Checks {
        self.checks_of(Figure::Scenario(answer), &answer.asof, false)
    }

    /// A scenario of a local cell, evaluated by the shared engine: nothing is written.
    fn whatif_here(
        &self,
        target: &Resolved,
        asof: Option<&str>,
        change: &Change,
        solve: Option<&SolveReq>,
        checks: bool,
    ) -> Result<Answered, Error> {
        let (overrides, changed) = (engine_overrides(&change.ovs), change.changed(solve.map(|s| &s.vary)));
        let solve = solve.map(engine_solve);
        let engine = self.mesh().engine().clone();
        // The slices a read needs are fetched and kept first (item 12), as an evaluation does.
        let pinned = asof.filter(|_| change.current && target.reference.asof.is_none());
        let ask = || match pinned {
            Some(at) => engine.whatif_current(&target.reference, at, &overrides, solve.as_ref()),
            None => engine.whatif(&target.reference, asof, &overrides, solve.as_ref()),
        };
        let asked = self.shared.evaluating(|| with_changed(changed.clone(), ask));
        let (answer, ctx) = match asked {
            Ok(answered) => answered,
            Err(stop) => return Err(stop.into_error()),
        };
        if let Some(why) = ctx.unavailable {
            return Err(Error::ForeignUnavailable(why));
        }
        let answer = answer.map_err(|e| match (e, ctx.limit) {
            // The engine's answer is the same for a search that found nothing and one the limit ended (5.9).
            (EngineError::WhatifNoSolution, Some(fuel)) => {
                Error::Client { code: "not_covered".into(), detail: crate::fetch::search_over_the_limit(fuel) }
            }
            (e, _) => engine_error(e),
        })?;
        self.whatif_wrote(&ctx.added);
        let checks = checks.then(|| self.scenario_checks(&answer));
        scenario_of(&answer, change, self.not_recorded(change, &answer.not_recorded, asof), checks)
    }

    /// A scenario of a foreign cell: the answering mesh's `whatif` endpoint is asked (its URL from
    /// its mesh document), and the answer is checked against the request.
    fn whatif_remote(
        &self,
        target: &Resolved,
        asof: Option<&str>,
        change: &Change,
        solve: Option<&SolveReq>,
        checks: bool,
    ) -> Result<Answered, Error> {
        let s = &self.shared;
        let host = host_of(&target.cell.ns).to_string();
        s.may_fetch(&host).map_err(Error::ForeignUnavailable)?;
        let doc = s.client.resolve(&host).map_err(|e| client_error(&e))?;
        let url = doc.url("whatif", &[]).ok_or_else(|| Error::Client {
            code: "E_MESH_DOC".into(),
            detail: format!("{host} has no whatif endpoint in its mesh document"),
        })?;
        let url = self.peer_url(&url, &host);
        let send = |checks: bool| {
            let body = request_body(target, asof, &change.canonical, solve, checks);
            crate::net::post_for(&url, &body.to_jcs(), s.config.timeout, "datumesh-not-recorded")
                .map_err(Error::ForeignUnavailable)
        };
        let (mut status, mut bytes, mut not_recorded) = send(checks)?;
        // A mesh of an earlier revision does not know the word (16.10): asked again without it, and the checks are not known.
        let asked = checks && !crate::checks::not_known(status, &bytes);
        if checks && !asked {
            (status, bytes, not_recorded) = send(false)?;
        }
        // Every answer, errors included, is checked against the request (spec-0.6.0 5.9, as core
        // checks it): a solver code is valid only for a request with solve.
        let vary_id = solve.map(|s| s.vary.cell.id());
        let request = Request::new(&target.cell.id(), asof)
            .map_err(|e| Error::Request(e.to_string()))?
            .with_whatif(&core_overrides(&change.canonical)?, vary_id.as_deref())
            .map_err(|e| Error::Request(e.to_string()))?;
        let request = if asked { request.with_checks() } else { request };
        check_answer(status, &bytes, &Keys::new(), &request).map_err(|e| Error::Client {
            code: "E_ENVELOPE".into(),
            detail: format!("the mesh's answer is not the answer asked for: {e}"),
        })?;
        if !doc.whatif_as_if_recorded {
            s.tell_older_rule(&host);
        }
        let envelope =
            json::parse(&bytes).map_err(|e| Error::Client { code: "E_ENVELOPE".into(), detail: e.to_string() })?;
        let outcome = envelope.get("outcome").and_then(Value::as_str).unwrap_or("").to_string();
        if outcome == "scenario" {
            let result = scenario_result(envelope.get("scenario").unwrap_or(&Value::Null))?;
            let count = not_recorded.and_then(|n| n.trim().parse().ok()).unwrap_or(0);
            let result =
                with_not_recorded(result, &self.those_not_recorded(change, solve.map(|s| &s.vary), count, asof));
            return Ok((result, if checks { crate::checks::taken_out(envelope).1 } else { None }));
        }
        if let Some(said) = stop_of(&envelope) {
            return Err(Error::Stopped(said));
        }
        // A checked error answer is reported with its code. It carries no value to present as a fact.
        let code = envelope.get("error").and_then(Value::as_str).unwrap_or(&outcome).to_string();
        let detail = match outcome.as_str() {
            "not_covered" => envelope.get("fault").and_then(Value::as_str).unwrap_or_default().to_string(),
            _ => envelope.get("detail").and_then(literal_text).unwrap_or_default(),
        };
        Err(Error::Client { code, detail })
    }

    /// The URL of a mesh endpoint as this resolver reaches it: a configured peer's origin for the
    /// host, as the http client makes of `https://<host>/...`.
    pub(crate) fn peer_url(&self, url: &str, host: &str) -> String {
        match (url.strip_prefix(&format!("https://{host}")), self.shared.config.peers.get(host)) {
            (Some(rest), Some(origin)) => format!("{origin}{rest}"),
            _ => url.to_string(),
        }
    }
}

/// The request body of 5.9 for a foreign cell: calls in full, values typed, the solve's numbers
/// as lexical forms.
fn request_body(target: &Resolved, asof: Option<&str>, ovs: &[Ov], solve: Option<&SolveReq>, checks: bool) -> Value {
    let mut m = vec![("cell".to_string(), Value::String(call_form(&target.cell)))];
    if checks {
        m.push(("checks".into(), Value::Bool(true)));
    }
    if let Some(a) = asof {
        m.push(("asof".into(), Value::String(a.to_string())));
    }
    let overrides = ovs
        .iter()
        .map(|o| match o {
            Ov::Value { cell, value } => Value::Object(vec![
                ("cell".into(), Value::String(call_form(&cell.cell))),
                ("value".into(), value.to_value()),
            ]),
            Ov::Slice { slice, add, remove, .. } => Value::Object(vec![
                (
                    "add".into(),
                    Value::Array(
                        add.iter()
                            .map(|(c, v)| {
                                Value::Object(vec![
                                    ("cell".into(), Value::String(call_form(&c.cell))),
                                    ("value".into(), v.to_value()),
                                ])
                            })
                            .collect(),
                    ),
                ),
                ("remove".into(), Value::Array(remove.iter().map(|c| Value::String(call_form(&c.cell))).collect())),
                ("slice".into(), Value::String(slice_call(&slice.reference))),
            ]),
        })
        .collect();
    m.push(("overrides".into(), Value::Array(overrides)));
    if let Some(s) = solve {
        m.push((
            "solve".into(),
            Value::Object(vec![
                ("equals".into(), lexical_value(&s.equals)),
                ("hi".into(), lexical_value(&s.hi)),
                ("lo".into(), lexical_value(&s.lo)),
                ("target".into(), Value::String(call_form(&s.target.cell))),
                ("vary".into(), Value::String(call_form(&s.vary.cell))),
            ]),
        ));
    }
    Value::Object(m)
}

/// A slice's call form: its open arguments as `*`, no pin.
fn slice_call(reference: &CellRef) -> String {
    let args: Args = reference.args.clone();
    call_form_of(&reference.ns, &reference.fn_name, &args, None, None)
}

/// The scenario member of an answer, as the tool reports it (E6): the call, its type and value,
/// the asof, the overrides and, when solved, the solved cell and value. Values are lexical.
pub(crate) fn scenario_result(sc: &Value) -> Result<Value, Error> {
    let envelope_err = |e: datumesh_core::Error| Error::Client { code: "E_ENVELOPE".into(), detail: e.to_string() };
    let cell = Cell::from_value(sc.get("cell").unwrap_or(&Value::Null)).map_err(envelope_err)?;
    let overrides = sc.get("overrides").map(overrides_result).unwrap_or_default();
    let mut m = vec![
        ("asof".to_string(), sc.get("asof").cloned().unwrap_or(Value::Null)),
        ("call".to_string(), Value::String(call_form(&cell))),
        ("outcome".to_string(), Value::String("scenario".into())),
        ("overrides".to_string(), Value::Array(overrides)),
        ("type".to_string(), sc.get("type").cloned().unwrap_or(Value::Null)),
        ("value".to_string(), lexical_of(sc.get("value"))),
    ];
    if let Some(s) = sc.get("solved") {
        let vary = Cell::from_value(s.get("vary").unwrap_or(&Value::Null)).map_err(envelope_err)?;
        m.push((
            "solved".into(),
            Value::Object(vec![
                ("value".into(), lexical_of(s.get("value"))),
                ("vary".into(), Value::String(call_form(&vary))),
            ]),
        ));
    }
    Ok(Value::Object(m))
}

/// An envelope's `overrides`, as the tool reports them: calls and lexical values.
fn overrides_result(items: &Value) -> Vec<Value> {
    let mut overrides = Vec::new();
    if let Value::Array(items) = items {
        for o in items {
            overrides.push(match o.get("slice") {
                Some(slice) => {
                    let add: Vec<Value> = match o.get("add") {
                        Some(Value::Array(a)) => a.iter().map(|m| member(m.get("cell"), m.get("value"))).collect(),
                        _ => Vec::new(),
                    };
                    let remove: Vec<Value> = match o.get("remove") {
                        Some(Value::Array(a)) => a.iter().map(|c| Value::String(cell_call(Some(c)))).collect(),
                        _ => Vec::new(),
                    };
                    Value::Object(vec![
                        ("add".into(), Value::Array(add)),
                        ("remove".into(), Value::Array(remove)),
                        ("slice".into(), Value::String(slice_form(slice))),
                    ])
                }
                None => member(o.get("cell"), o.get("value")),
            });
        }
    }
    overrides
}

/// A `{cell, value}` member of an envelope's overrides, as the tool reports it.
fn member(cell: Option<&Value>, value: Option<&Value>) -> Value {
    Value::Object(vec![("cell".into(), Value::String(cell_call(cell))), ("value".into(), lexical_of(value))])
}

/// The lexical value of an envelope's value: a typed object's `value`, or the raw value.
fn lexical_of(v: Option<&Value>) -> Value {
    match v {
        Some(Value::Object(_)) => v.and_then(|x| x.get("value")).cloned().unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    }
}

/// The call form of a cell object of an envelope (empty when it is not one).
fn cell_call(v: Option<&Value>) -> String {
    v.and_then(|c| Cell::from_value(c).ok()).map(|c| call_form(&c)).unwrap_or_default()
}

/// The call form of a slice object of an envelope: `ns/fn(arg: literal, ..., arg: *, arg: [lo..hi])`, sorted.
fn slice_form(slice: &Value) -> String {
    let ns = slice.get("ns").and_then(Value::as_str).unwrap_or_default();
    let fname = slice.get("fn").and_then(Value::as_str).unwrap_or_default();
    let mut parts: Vec<String> = match slice.get("args") {
        Some(Value::Object(args)) => args
            .iter()
            .map(|(k, a)| {
                let lit = match a {
                    Value::String(s) if s == "*" => "*".to_string(),
                    Value::Object(_) => {
                        let ty = a.get("type").and_then(Value::as_str).unwrap_or_default();
                        let literal = |k: &str| {
                            let v = a.get(k).and_then(literal_text).unwrap_or_default();
                            if ty == "string" {
                                format!("\"{}\"", v.replace('"', "\"\""))
                            } else {
                                v
                            }
                        };
                        if a.get("lo").is_some() {
                            format!("[{}..{}]", literal("lo"), literal("hi"))
                        } else {
                            literal("value")
                        }
                    }
                    _ => "*".to_string(),
                };
                format!("{k}: {lit}")
            })
            .collect(),
        _ => Vec::new(),
    };
    parts.sort();
    format!("{ns}/{fname}({})", parts.join(", "))
}
