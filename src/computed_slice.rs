//! A slice of a computed method as a list: the ids its definition lists (`extent`, SPEC 15.13), each answered as its own
//! question, as `get` of that one cell answers it (its own receipt, fuel, fetches and licence gate), or, under `whatif`,
//! as the scenario of that one cell. The list claims nothing about a total (5.6).
//!
//! An id with no value does not appear, and the answer says so: `omitted` is `{"count", "reasons"}` (provisional), how many
//! ids gave no member and how many for each fault, code or outcome. Here it counts **the whole list on every page**, as
//! `summary.count` does, since the list is evaluated before it is cut. (A mesh's `/slice`, `serve`'s included, evaluates a
//! page at a time, and its `omitted` counts the page.) It is absent when no id was left out.

use std::collections::BTreeMap;

use datumesh_core::json::{self, Value};
use datumesh_core::{Arg, Cell, Receipt};
use datumesh_formula::eval::{extent_cells, PatternArg, SliceKey};
use datumesh_formula::{Code, Function};

use crate::calc::{js, number_of, obj, Held};
use crate::{Error, Resolver, Source};

/// The ids that gave no member, and why.
#[derive(Debug, Default)]
pub(crate) struct Omitted {
    count: usize,
    reasons: BTreeMap<String, usize>,
}

impl Omitted {
    pub(crate) fn add(&mut self, reason: String) {
        self.count += 1;
        *self.reasons.entry(reason).or_default() += 1;
    }

    /// The answer's `omitted` member; `None` when nothing was left out.
    pub(crate) fn value(&self) -> Option<Value> {
        (self.count > 0).then(|| {
            let reasons = self.reasons.iter().map(|(k, n)| (k.clone(), number_of(&n.to_string()))).collect();
            obj(vec![("count", number_of(&self.count.to_string())), ("reasons", Value::Object(reasons))])
        })
    }
}

/// What an answer's `omitted` says, in words; `None` when it has none.
pub(crate) fn omitted_text(answer: &Value) -> Option<String> {
    let o = answer.get("omitted")?;
    let count = o.get("count").and_then(Value::as_number_text)?;
    let reasons: Vec<String> = match o.get("reasons") {
        Some(Value::Object(m)) => {
            m.iter().map(|(k, n)| format!("{k}: {}", n.as_number_text().unwrap_or_default())).collect()
        }
        _ => Vec::new(),
    };
    let ids = if count == "1" { "id" } else { "ids" };
    Some(format!("{count} {ids} left out of the whole list for having no value ({})", reasons.join(", ")))
}

impl Resolver {
    /// The cells of a computed method's slice, in key order; `None` for a stored function's slice. An open argument
    /// with no ids is refused with what to do.
    pub(crate) fn computed_cells(&self, slice: &Cell) -> Result<Option<Vec<Cell>>, Error> {
        let Some(bytes) = self.shared.store.descriptor(&slice.fn_hash) else { return Ok(None) };
        let bad = |e: String| Error::Store(format!("descriptor {}: {e}", slice.fn_hash));
        let f = json::parse(&bytes).map_err(|e| bad(e.to_string()))?;
        let f = Function::from_value(&f).map_err(|e| bad(e.to_string()))?;
        if f.lang == "stored" {
            return Ok(None);
        }
        let name = format!("{}/{}", slice.ns, slice.fn_name);
        let unbounded = |detail: String| Error::Client { code: Code::Unbounded.as_str().to_string(), detail };
        let mut args = BTreeMap::new();
        for (k, a) in &slice.args {
            let p = match a {
                Arg::Value(v) => PatternArg::Value(v.clone()),
                Arg::Slice if f.signature.args.get(k).is_some_and(|d| d.extent.is_some()) => PatternArg::Open,
                Arg::Slice => {
                    return Err(unbounded(format!(
                        "{name} is computed, and its definition lists no ids for the argument {k}: give the argument a \
                         value, or define {name} again with an extent on {k} (\"extent\": [\"...\"], or {{\"hi\": ..., \
                         \"lo\": ...}})"
                    )))
                }
            };
            args.insert(k.clone(), p);
        }
        let cells = extent_cells(&f, &SliceKey { name: name.clone(), args }).map_err(|c| match c {
            Code::Unbounded => unbounded(format!(
                "the slice of {name} lists more than 1,048,576 cells by its extent: give one of its open arguments a value"
            )),
            c => Error::Client { code: c.as_str().to_string(), detail: format!("the extent of {name}") },
        })?;
        let cell = |args: datumesh_formula::eval::Args| Cell {
            ns: slice.ns.clone(),
            fn_name: slice.fn_name.clone(),
            fn_hash: slice.fn_hash.clone(),
            args: args.into_iter().map(|(k, v)| (k, Arg::Value(v))).collect(),
        };
        Ok(Some(cells.into_iter().map(cell).collect()))
    }

    /// Each of `cells` answered as `get` answers it: the members, what was left out, and where the first one not held
    /// here came from. `t` is the slice as asked (its pin and asof are each cell's), `now` the answer's instant when it
    /// names none.
    pub(crate) fn computed_members(
        &self,
        t: &datumesh_http::call::Target,
        cells: Vec<Cell>,
        now: &str,
    ) -> Result<(Vec<Held>, Omitted, Source), Error> {
        let (mut members, mut omitted, mut source) = (Vec::new(), Omitted::default(), Source::Local);
        for cell in cells {
            let mut reference = t.pinned_reference();
            reference.args = cell.args.clone();
            let ask = |r: &datumesh_core::Reference| {
                self.answer(&datumesh_core::format_reference(r), &std::cell::Cell::new(false), 1)
            };
            let mut reply = ask(&reference)?;
            // The list is of one instant: a member over a version another process wrote since is asked as of it.
            if reference.asof.is_none() && reply.receipt().is_some_and(|r| r.tx() > now) {
                reference.asof = Some(now.to_string());
                reply = ask(&reference)?;
            }
            if source == Source::Local && reply.source != Source::Unavailable {
                source = reply.source.clone();
            }
            let envelope = reply.envelope().unwrap_or(Value::Null);
            match envelope.get("receipt").and_then(|r| Receipt::from_value(r).ok()) {
                Some(receipt) if matches!(reply.outcome().as_deref(), Some("ok" | "stale")) => {
                    members.push(Held { cell, receipt })
                }
                _ => {
                    let why =
                        ["fault", "error", "outcome"].iter().find_map(|k| envelope.get(k).and_then(Value::as_str));
                    omitted.add(why.map_or_else(|| format!("status {}", reply.status), str::to_string));
                }
            }
        }
        Ok((members, omitted, source))
    }
}

/// The `next` of a computed slice's page: the slice's call, with the instant the request named and the page.
pub(crate) fn next_page(call: &str, asof: Option<&str>, page: usize, per_page: usize, count: usize) -> Option<Value> {
    (page.saturating_mul(per_page) < count).then(|| {
        let at = asof.map(|a| format!("asof={a}&")).unwrap_or_default();
        obj(vec![
            ("request", js(format!("{call}?{at}page={}", page + 1))),
            ("page", number_of(&(page + 1).to_string())),
            ("of", number_of(&count.div_ceil(per_page).to_string())),
        ])
    })
}
