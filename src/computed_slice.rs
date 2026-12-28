//! A slice of a computed method as a list: the ids its definition lists (`extent`, SPEC 15.13), or for the keys of a class
//! that lists its objects (`extent.objects_from`, 16.1) the objects as they are recorded at the instant, each answered as its own
//! question, as `get` of that one cell answers it (its own receipt, fuel, fetches and licence gate), or, under `whatif`,
//! as the scenario of that one cell. The list claims nothing about a total (5.6).
//!
//! An id with no value does not appear, and the answer says so: `left_out` is `{"count", "reasons"}` (provisional), how many
//! ids gave no member and how many for each fault, code or outcome. Here it counts **the whole list on every page**, as
//! `summary.count` does, since the list is evaluated before it is cut. (A mesh's `/slice`, `serve`'s included, evaluates a
//! page at a time, and its `left_out` counts the page.) It is absent when no id was left out. With the reason
//! `E_FORMULA_STOP` it has `stops` too: the texts of the ids that stopped, and how many gave each (15.12, provisional).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

use datumesh_core::json::{self, Value};
use datumesh_core::{Arg, Cell, CellRef, Fault, Receipt, Slice};
use datumesh_formula::eval::{cmp_scalar, extent_cells, PatternArg, SliceKey};
use datumesh_formula::{Code, Function};

use crate::calc::{js, number_of, obj, Held};
use crate::calculus::{slice_value, Change};
use crate::checks::Ask;
use crate::fetch::{host_of, END};
use crate::gate::is_unrooted;
use crate::resolver::{client_error, Callees};
use crate::{Error, Resolver, Source};

/// The ids that gave no member, and why.
#[derive(Debug, Default)]
pub(crate) struct LeftOut {
    count: usize,
    reasons: BTreeMap<String, usize>,
    stops: BTreeMap<String, usize>,
}

impl LeftOut {
    pub(crate) fn add(&mut self, reason: String) {
        self.count += 1;
        *self.reasons.entry(reason).or_default() += 1;
    }

    /// An id that stopped, with its text.
    pub(crate) fn add_stopped(&mut self, text: &str) {
        self.add(Fault::Stop.as_str().to_string());
        *self.stops.entry(text.to_string()).or_default() += 1;
    }

    /// The answer's `left_out` member; `None` when nothing was left out.
    pub(crate) fn value(&self) -> Option<Value> {
        (self.count > 0).then(|| {
            let counts = |of: &BTreeMap<String, usize>| {
                Value::Object(of.iter().map(|(k, n)| (k.clone(), number_of(&n.to_string()))).collect())
            };
            let mut m = vec![("count", number_of(&self.count.to_string())), ("reasons", counts(&self.reasons))];
            if !self.stops.is_empty() {
                m.push(("stops", counts(&self.stops)));
            }
            obj(m)
        })
    }
}

/// What an answer's `left_out` says, in words; `None` when it has none.
pub(crate) fn left_out_text(answer: &Value) -> Option<String> {
    let o = answer.get("left_out")?;
    let count = o.get("count").and_then(Value::as_number_text)?;
    let reasons: Vec<String> = match o.get("reasons") {
        Some(Value::Object(m)) => {
            m.iter().map(|(k, n)| format!("{k}: {}", n.as_number_text().unwrap_or_default())).collect()
        }
        _ => Vec::new(),
    };
    let ids = if count == "1" { "id" } else { "ids" };
    let mut text = format!("{count} {ids} left out of the whole list for having no value ({})", reasons.join(", "));
    if let Some(Value::Object(m)) = o.get("stops") {
        let stops: Vec<String> =
            m.iter().map(|(k, n)| format!("\"{k}\" ({})", n.as_number_text().unwrap_or_default())).collect();
        text.push_str(&format!("; stopped: {}", stops.join(", ")));
    }
    Some(text)
}

/// A class's keys, and its objects as its lists give them.
type ObjectsOf = (Vec<String>, Vec<datumesh_core::Args>);

impl Resolver {
    /// The cells of a computed method's slice, in key order; `None` for a stored function's slice. An open argument
    /// with no ids is refused with what to do. `asof` is the instant the request named: a class's objects are those of it,
    /// or of now. Under a scenario's `change` they are the objects of the recorded methods' cells as the change leaves them.
    pub(crate) fn computed_cells(
        &self,
        slice: &Cell,
        asof: Option<&str>,
        change: Option<&Change>,
    ) -> Result<Option<Vec<Cell>>, Error> {
        let Some(bytes) = self.shared.store.descriptor(&slice.fn_hash) else { return Ok(None) };
        let bad = |e: String| Error::Store(format!("descriptor {}: {e}", slice.fn_hash));
        let f = json::parse(&bytes).map_err(|e| bad(e.to_string()))?;
        let f = Function::from_value(&f).map_err(|e| bad(e.to_string()))?;
        if f.lang == "stored" {
            return Ok(None);
        }
        let name = format!("{}/{}", slice.ns, slice.fn_name);
        let unbounded = |detail: String| Error::Client { code: Code::Unbounded.as_str().to_string(), detail };
        let no_ids = |k: &str| {
            unbounded(format!(
                "{name} is computed, and its definition lists no ids for the argument {k}: give the argument a value, or \
                 define {name} again with an extent on {k} (\"extent\": [\"...\"], or {{\"hi\": ..., \"lo\": ...}}), or, where \
                 {k} is a key of its class, name in the class's extent.objects_from the recorded methods that list its objects"
            ))
        };
        let without = |k: &str| f.signature.args.get(k).is_none_or(|d| d.extent.is_none());
        let open = |k: &String| matches!(slice.args.get(k), Some(Arg::Slice));
        // The objects, each its keys; one with no key when every open argument has its ids.
        let objects = match slice.args.keys().find(|k| open(k) && without(k)) {
            None => vec![datumesh_core::Args::new()],
            Some(k) => match self.objects_of(slice, &f, asof, change)? {
                None => return Err(no_ids(k)),
                Some((keys, objects)) => {
                    if let Some(k) = slice.args.keys().find(|k| open(k) && without(k) && !keys.contains(k)) {
                        return Err(no_ids(k));
                    }
                    objects
                }
            },
        };
        let mut cells = Vec::new();
        for object in objects {
            let args = slice.args.iter().map(|(k, a)| {
                let p = match object.get(k).unwrap_or(a) {
                    Arg::Value(v) => PatternArg::Value(v.clone()),
                    Arg::Slice => PatternArg::Open,
                };
                (k.clone(), p)
            });
            let at = SliceKey { name: name.clone(), args: args.collect() };
            let too_many = || {
                unbounded(format!(
                    "the slice of {name} lists more than 1,048,576 cells: give one of its open arguments a value"
                ))
            };
            cells.extend(extent_cells(&f, &at).map_err(|c| match c {
                Code::Unbounded => too_many(),
                c => Error::Client { code: c.as_str().to_string(), detail: format!("the extent of {name}") },
            })?);
            if cells.len() > 1_048_576 {
                return Err(too_many());
            }
        }
        // Key order (15.13): the arguments in ascending name order.
        cells.sort_by(|a, b| {
            a.values().zip(b.values()).map(|(x, y)| cmp_scalar(x, y)).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
        });
        let cell = |args: datumesh_formula::eval::Args| Cell {
            ns: slice.ns.clone(),
            fn_name: slice.fn_name.clone(),
            fn_hash: slice.fn_hash.clone(),
            args: args.into_iter().map(|(k, v)| (k, Arg::Value(v))).collect(),
        };
        Ok(Some(cells.into_iter().map(cell).collect()))
    }

    /// The objects of the class whose method `f` the slice is of, by its keys as the slice gives them, each once, and the
    /// class's keys: the keys of the cells recorded, as of the instant, in the methods the class names in `extent.objects_from`
    /// (16.1). Another host's are fetched as a slice of them is. `None` when the function is no computed method of such
    /// a class that takes all its keys. Under a scenario's `change`, of those cells as the change leaves them.
    fn objects_of(
        &self,
        slice: &Cell,
        f: &Function,
        asof: Option<&str>,
        change: Option<&Change>,
    ) -> Result<Option<ObjectsOf>, Error> {
        let s = &self.shared;
        // A function straight under a host (`local/f`) is no method: its host is not a class name (2.3).
        if !datumesh_formula::names::is_function_name(&slice.ns) {
            return Ok(None);
        }
        let host = host_of(&slice.ns);
        if !is_unrooted(host) && s.held_class(&slice.ns, END).map_err(|e| client_error(&e))?.is_none() {
            s.may_fetch(host).map_err(Error::ForeignUnavailable)?;
            s.hold_class(host, &slice.ns).map_err(|e| client_error(&e))?;
        }
        let now = s.now();
        let list = datumesh_formula::definition::object_list(&slice.ns, &Callees::new(s), asof.unwrap_or(&now))
            .map_err(Error::Store)?;
        let Some(list) = list.filter(|l| {
            f.signature.order.as_ref().is_some_and(|o| o.starts_with(&l.keys))
                && l.methods.get(&slice.fn_name) == Some(&slice.fn_hash)
        }) else {
            return Ok(None);
        };
        let keys: datumesh_core::Args =
            slice.args.iter().filter(|(k, _)| list.keys.contains(k)).map(|(k, a)| (k.clone(), a.clone())).collect();
        let (mut objects, mut seen) = (Vec::new(), HashSet::new());
        for (name, hash) in list.functions() {
            let Some((ns, fn_name)) = name.rsplit_once('/') else { continue };
            let cell = Cell { ns: ns.into(), fn_name: fn_name.into(), fn_hash: hash.into(), args: keys.clone() };
            let mut reference = datumesh_core::Reference::new(cell.ns.clone(), cell.fn_name.clone(), keys.clone());
            reference.asof = asof.map(str::to_string);
            let uri = datumesh_core::format_reference(&reference);
            let rest = uri.strip_prefix("cell://").unwrap_or(&uri);
            let mut cells: Vec<Cell> = self.stored_members(&cell, rest, asof)?.0.into_iter().map(|m| m.cell).collect();
            if let Some(change) = change {
                let list =
                    CellRef { ns: cell.ns.clone(), fn_name: cell.fn_name.clone(), args: keys.clone(), asof: None };
                let list = Slice::from_value(&slice_value(&list, &cell.fn_hash))
                    .map_err(|e| Error::Request(format!("slice: {e}")))?;
                cells = self.whatif_list(change, &list, cells, asof)?;
            }
            for c in cells {
                let key: Vec<String> =
                    c.args.values().filter_map(|a| a.scalar().map(|v| v.lexical().to_string())).collect();
                if seen.insert(key) {
                    objects.push(c.args);
                }
            }
        }
        Ok(Some((list.keys, objects)))
    }

    /// Each of `cells` answered as `get` answers it: the members, what was left out, and where the first one not held
    /// here came from. `t` is the slice as asked (its pin and asof are each cell's), `now` the answer's instant when it
    /// names none.
    pub(crate) fn computed_members(
        &self,
        t: &datumesh_http::call::Target,
        cells: Vec<Cell>,
        now: &str,
    ) -> Result<(Vec<Held>, LeftOut, Source), Error> {
        let (mut members, mut left_out, mut source) = (Vec::new(), LeftOut::default(), Source::Local);
        for cell in cells {
            let mut reference = t.pinned_reference();
            reference.args = cell.args.clone();
            let ask = |r: &datumesh_core::Reference| {
                self.answer(&datumesh_core::format_reference(r), &std::cell::Cell::new(false), Ask::plain(1))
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
                    if let Some(said) = reply.stopped() {
                        left_out.add_stopped(&said.text);
                        continue;
                    }
                    let why =
                        ["fault", "error", "outcome"].iter().find_map(|k| envelope.get(k).and_then(Value::as_str));
                    left_out.add(why.map_or_else(|| format!("status {}", reply.status), str::to_string));
                }
            }
        }
        Ok((members, left_out, source))
    }
}

/// The `next` of a slice's page: the slice's call, with the instant the request named and the page.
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
