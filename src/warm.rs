//! `warm` (provisional, the warm-up of regular figures): the pack names its regular figures in one file (`warm-up/1`), and
//! this asks them, so that a later question finds them already worked out and kept. See the brief of stage 1
//! (BRIEF-warm-up-stage1.md). A figure is an ordinary read: nothing is signed or stored in any other way than a `get` does
//! it, so no receipt rule is touched.
//!
//! The file is expanded once ([`Resolver::warm_plan`]): day and period rules become lists of days, the objects of an entry
//! are found among the recorded cells, entries are ordered by what their formulas read and by `after`. The plan prints
//! as the export's `figures` form with everything written out (`warm --dry-run`); [`Resolver::warm_run`] asks it.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use datumesh_core::json::{self, Value};
use datumesh_core::{ClassDescriptor, Fault, FunctionDescriptor, Type};

use crate::fetch::{host_of, END};
use crate::gate::is_unrooted;
use crate::resolver::{date_of_day, day_number, Callees, Resolver};
use crate::Error;

/// One entry of the file, expanded.
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) method: String,
    /// The key names the entry's objects give (the class keys the file does not fix), in class order.
    pub(crate) key_names: Vec<String>,
    /// The key values of each object, one list per object, in `key_names` order.
    pub(crate) objects: Vec<Vec<String>>,
    /// The key values the file fixes for every object (`keys`), by key name.
    pub(crate) keys: Vec<(String, String)>,
    /// Date arguments (by name) and their days, ascending; the first is the primary one.
    pub(crate) dates: Vec<(String, Vec<String>)>,
    /// Further arguments with their values (typed literals as written in a call), by name, in file order.
    pub(crate) args: Vec<(String, Vec<String>)>,
    /// Arguments filled by pairs (periods): their names and the pairs of values.
    pub(crate) pairs: Option<(Vec<String>, Vec<Vec<String>>)>,
    /// A view argument fixed once for every entry (`fixed`): name and literal.
    pub(crate) fixed: Vec<(String, String)>,
    pub(crate) ask_last: bool,
    pub(crate) after: Vec<String>,
    /// The type of each class key, for writing its value in a call.
    pub(crate) key_ty: BTreeMap<String, Type>,
    /// Why the method or its class could not be read here (a foreign host that is not allowed, offline or down): the entry is
    /// one failure in the report, and the rest goes on.
    pub(crate) unavailable: Option<String>,
}

/// The expanded file.
pub(crate) struct Plan {
    pub(crate) entries: Vec<Entry>,
    /// What the expansion did that the file did not say: a list taken by guess, an entry with nothing to ask, a cut.
    pub(crate) notes: Vec<String>,
}

/// What a run did, by entry and in all.
#[derive(Default)]
pub(crate) struct Report {
    pub(crate) entries: Vec<EntryReport>,
    pub(crate) failures: Vec<(String, String, String)>,
    pub(crate) hit_step_limit: Vec<String>,
    /// What the expansion did that the file did not say (see [`Plan::notes`]).
    pub(crate) notes: Vec<String>,
    /// The questions asked, a halved one counted again.
    pub(crate) parts: usize,
    pub(crate) seconds: f64,
    pub(crate) peak_memory_mb: Option<u64>,
}

pub(crate) struct EntryReport {
    pub(crate) name: String,
    pub(crate) asked: usize,
    pub(crate) made: usize,
    pub(crate) found: usize,
    pub(crate) failed: usize,
    pub(crate) seconds: f64,
}

fn s(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

fn num(n: usize) -> Value {
    json::parse(n.to_string().as_bytes()).unwrap_or(Value::Null)
}

fn strings(v: &[String]) -> Value {
    Value::Array(v.iter().map(|x| s(x.clone())).collect())
}

fn obj(m: Vec<(&str, Value)>) -> Value {
    Value::Object(m.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// Each member of `v` (an object) must be one of `allowed`.
fn only_members(v: &Value, allowed: &[&str], what: &str) -> Result<(), String> {
    let Some(m) = v.as_object() else { return Err(format!("{what}: not an object")) };
    for (k, _) in m {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("{what}: unknown member {k}"));
        }
    }
    Ok(())
}

/// The same value, a number by its canonical text (1, 1.0 and 1.00 are one value).
fn same_value(a: &str, b: &str) -> bool {
    let canon = |t: &str| -> String {
        let numeric = !t.is_empty()
            && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-')
            && t.matches('.').count() <= 1;
        if numeric && t.contains('.') {
            t.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            t.to_string()
        }
    };
    a == b || canon(a) == canon(b)
}

/// A list of strings, each one told if it is not a string.
fn string_list(v: &[Value], what: &str) -> Result<Vec<String>, String> {
    v.iter()
        .enumerate()
        .map(|(i, x)| x.as_str().map(str::to_string).ok_or_else(|| format!("{what}[{i}]: not a string")))
        .collect()
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn month_len(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(y) => 29,
        _ => 28,
    }
}

fn ymd(d: &str) -> Option<(i64, i64, i64)> {
    day_number(d)?;
    Some((d.get(0..4)?.parse().ok()?, d.get(5..7)?.parse().ok()?, d.get(8..10)?.parse().ok()?))
}

fn day_of(y: i64, m: i64, d: i64) -> Option<i64> {
    day_number(&format!("{y:04}-{m:02}-{d:02}"))
}

/// The day a range going `back` ("2 years", "18 months", "400 days") from `day` starts after, as a day number: the range
/// is (that day, `day`], so 2 years back from 2024-12-31 holds 731 days.
fn back_start(day: &str, back: &str) -> Result<i64, String> {
    let bad = || format!("back: {back:?} is not a count and a unit (day, month or year)");
    let (n, unit) = back.trim().split_once(' ').ok_or_else(bad)?;
    let n: i64 = n.trim().parse().map_err(|_| bad())?;
    let (y, m, d) = ymd(day).ok_or_else(|| format!("{day}: not a date"))?;
    match unit.trim().trim_end_matches('s') {
        "day" => Ok(day_number(day).unwrap_or(0) - n),
        "month" | "year" => {
            let months = if unit.trim().starts_with("year") { n * 12 } else { n };
            let total = y * 12 + (m - 1) - months;
            let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
            day_of(ny, nm, d.min(month_len(ny, nm))).ok_or_else(bad)
        }
        _ => Err(bad()),
    }
}

/// The text of a value as a call writes it, by the argument's type: a string is quoted (a quote inside written twice, which
/// is also the canonical form of an object key held in a string), any other type is written as it is.
fn lit_text(ty: Type, raw: &str) -> String {
    match ty {
        Type::String => format!("\"{}\"", raw.replace('"', "\"\"")),
        _ => raw.to_string(),
    }
}

/// A literal as a call writes it, by the argument's type.
fn literal(ty: Type, v: &Value) -> Result<String, String> {
    let text = match v {
        Value::String(t) => t.clone(),
        Value::Bool(b) => b.to_string(),
        other => other.as_number_text().ok_or("a value is a string, a number or a boolean")?.to_string(),
    };
    Ok(lit_text(ty, &text))
}

impl Resolver {
    /// The descriptor of the function `name` is bound to now, in the store.
    fn warm_function_held(&self, name: &str) -> Result<FunctionDescriptor, String> {
        let store = &self.shared.store;
        let b = store
            .resolve_binding(name, END)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{name} is not a bound function"))?;
        let bytes = store.descriptor(&b.fn_hash).ok_or_else(|| format!("descriptor of {name} is not stored"))?;
        FunctionDescriptor::from_json(&bytes).map_err(|e| format!("{name}: {e}"))
    }

    /// As [`Resolver::warm_function_held`], and a foreign name not held is fetched when its host is allowed, as a read would
    /// do it. An error that begins "unavailable: " is the network's or the allowlist's, not the file's.
    fn warm_function(&self, name: &str) -> Result<FunctionDescriptor, String> {
        if self.shared.store.resolve_binding(name, END).map_err(|e| e.to_string())?.is_none() {
            let host = host_of(name);
            if !is_unrooted(host) {
                self.shared.may_fetch(host).map_err(|why| format!("unavailable: {name}: {why}"))?;
                self.shared.import_name(name).map_err(|e| format!("unavailable: {name}: {e}"))?;
            }
        }
        self.warm_function_held(name)
    }

    /// The class `name`, in the store, else (a foreign class of an allowed host) fetched as a list of its objects is.
    fn warm_class(&self, name: &str) -> Result<ClassDescriptor, String> {
        let store = &self.shared.store;
        if store.resolve_class(name, END).map_err(|e| e.to_string())?.is_none() {
            let host = host_of(name);
            if !is_unrooted(host) {
                self.shared.may_fetch(host).map_err(|why| format!("unavailable: {name}: {why}"))?;
                if let Some(d) = self.shared.hold_class(host, name).map_err(|e| format!("unavailable: {name}: {e}"))? {
                    return Ok(d);
                }
            }
        }
        let h = store
            .resolve_class(name, END)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{name} is not a bound class"))?;
        let bytes = store.class(&h).map_err(|e| e.to_string())?.ok_or_else(|| format!("class {name} is not stored"))?;
        ClassDescriptor::from_json(&bytes).map_err(|e| format!("{name}: {e}"))
    }

    /// The members of a slice read of `method` with the key values `fixed` (and every other argument open), pages
    /// followed: for each, its call's arguments and its value (the lexical text).
    fn warm_members(&self, method: &str, fixed: &[(String, String)]) -> Result<Vec<Member>, String> {
        let d = self.warm_function_held(method)?;
        let mut parts = Vec::new();
        for (k, ad) in &d.signature.args {
            match fixed.iter().find(|(n, _)| n == k) {
                Some((_, v)) => parts.push(format!("{k}: {}", lit_text(ad.ty, v))),
                None => parts.push(format!("{k}: *")),
            }
        }
        let mut request = format!("{method}({})", parts.join(", "));
        let mut out = Vec::new();
        loop {
            let reply = self.get(&request).map_err(|e| e.to_string())?;
            let v = reply.envelope().ok_or("the answer is not JSON")?;
            let Some(Value::Array(members)) = v.get("members") else {
                return Err(format!("{request}: {}", String::from_utf8_lossy(&reply.body)));
            };
            for m in members {
                let call = m.get("call").and_then(Value::as_str).unwrap_or("");
                // The value as text: a string as it is, a boolean as true or false, a number as written.
                let value = match m.get("value").and_then(|x| x.get("value")) {
                    Some(Value::String(t)) => t.clone(),
                    Some(Value::Bool(b)) => b.to_string(),
                    Some(other) => other.as_number_text().unwrap_or("").to_string(),
                    None => String::new(),
                };
                // The arguments as the resolver's own parse of the call gives them.
                let parsed = self.call_of(call, None).map_err(|e| format!("{call}: {e}"))?;
                let args = parsed
                    .cell
                    .args
                    .iter()
                    .filter_map(|(k, a)| a.scalar().map(|v| (k.clone(), v.lexical().to_string())))
                    .collect();
                out.push(Member { args, value });
            }
            match v.get("next").and_then(|n| n.get("request")).and_then(Value::as_str) {
                Some(next) => request = next.to_string(),
                None => break,
            }
        }
        Ok(out)
    }

    /// Expands `text` (the file) for the caller's `day`: the plan, entries in the order they are asked. With `only`, that
    /// entry and what it needs.
    pub(crate) fn warm_plan(&self, text: &str, day: &str, only: Option<&str>) -> Result<Plan, String> {
        let aliases = self.aliases_at(None);
        let file = json::parse(text.as_bytes()).map_err(|e| format!("the file: {e}"))?;
        only_members(
            &file,
            &["form", "keys", "fixed", "not_before", "view", "days", "periods", "figures"],
            "the file",
        )?;
        if file.get("form").and_then(Value::as_str) != Some("warm-up/1") {
            return Err("form: must be \"warm-up/1\"".into());
        }
        let today = day_number(day).ok_or_else(|| format!("--day {day}: not a date"))?;
        let object_of = |v: Option<&Value>, what: &str| -> Result<Vec<(String, Value)>, String> {
            match v {
                None => Ok(Vec::new()),
                Some(Value::Object(m)) => Ok(m.clone()),
                Some(_) => Err(format!("{what}: not an object")),
            }
        };
        let keys = object_of(file.get("keys"), "keys")?;
        let fixed = object_of(file.get("fixed"), "fixed")?;
        let view: Vec<String> = match file.get("view") {
            None => Vec::new(),
            Some(Value::Array(a)) => string_list(a, "view")?,
            Some(_) => return Err("view: not a list of argument names".into()),
        };
        let key_text = |v: &Value| -> Result<String, String> {
            match v {
                Value::String(t) => Ok(t.clone()),
                Value::Bool(b) => Ok(b.to_string()),
                other => other
                    .as_number_text()
                    .map(str::to_string)
                    .ok_or_else(|| "a value is a string, a number or a boolean".to_string()),
            }
        };
        let keys: Vec<(String, String)> =
            keys.iter().map(|(k, v)| key_text(v).map(|t| (k.clone(), t))).collect::<Result<_, _>>()?;
        // The first day of the books: no day before it is asked.
        let floor = match file.get("not_before") {
            None => None,
            Some(Value::String(m)) => {
                let m = aliases.expand(m);
                let d = self.warm_function(&m)?;
                let mut parts = Vec::new();
                for (k, ad) in &d.signature.args {
                    let v = keys
                        .iter()
                        .find(|(n, _)| n == k)
                        .map(|(_, v)| v.clone())
                        .ok_or_else(|| format!("not_before: {m} needs the key {k} in keys"))?;
                    parts.push(format!("{k}: {}", lit_text(ad.ty, &v)));
                }
                let reply = self.get(&format!("{m}({})", parts.join(", "))).map_err(|e| e.to_string())?;
                let r = reply.receipt().ok_or_else(|| format!("not_before: {m} has no value"))?;
                Some(day_number(r.value().lexical()).ok_or_else(|| format!("not_before: {m} does not give a date"))?)
            }
            Some(_) => return Err("not_before: a method name".into()),
        };
        // Day rules.
        let mut days: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, rule) in object_of(file.get("days"), "days")? {
            only_members(
                &rule,
                &["every", "day_of_month", "month_of_year", "given_by", "back"],
                &format!("days.{name}"),
            )?;
            let back =
                rule.get("back").and_then(Value::as_str).ok_or_else(|| format!("days.{name}: back is needed"))?;
            let start = back_start(day, back)? + 1;
            let start = floor.map_or(start, |f| start.max(f));
            let mut list: BTreeSet<i64> = BTreeSet::new();
            if let Some(e) = rule.get("every") {
                if e.as_str() != Some("day") {
                    return Err(format!("days.{name}: every is \"day\""));
                }
                list.extend(start..=today);
            } else if let Some(dm) = rule.get("day_of_month") {
                let months: Vec<i64> = match rule.get("month_of_year") {
                    None => (1..=12).collect(),
                    Some(Value::Array(a)) => a
                        .iter()
                        .map(|x| {
                            x.as_number_text()
                                .and_then(|t| t.parse::<i64>().ok())
                                .filter(|m| (1..=12).contains(m))
                                .ok_or_else(|| {
                                    format!(
                                        "days.{name}: month_of_year holds {:?}, not a month 1 to 12",
                                        String::from_utf8_lossy(&x.to_jcs())
                                    )
                                })
                        })
                        .collect::<Result<_, _>>()?,
                    Some(_) => return Err(format!("days.{name}: month_of_year is a list of 1 to 12")),
                };
                let (sy, ey) = (
                    date_of_day(start)[0..4].parse::<i64>().unwrap_or(1),
                    date_of_day(today)[0..4].parse::<i64>().unwrap_or(1),
                );
                for y in sy..=ey {
                    for &m in &months {
                        let n = match dm.as_str() {
                            Some("last") => month_len(y, m),
                            _ => dm
                                .as_number_text()
                                .and_then(|t| t.parse::<i64>().ok())
                                .filter(|n| (1..=31).contains(n))
                                .ok_or_else(|| format!("days.{name}: day_of_month is 1 to 31 or \"last\""))?
                                .min(month_len(y, m)),
                        };
                        if let Some(z) = day_of(y, m, n).filter(|z| (start..=today).contains(z)) {
                            list.insert(z);
                        }
                    }
                }
            } else if let Some(Value::String(m)) = rule.get("given_by") {
                let m = aliases.expand(m);
                for member in self.warm_members(&m, &keys)? {
                    let value = member.value;
                    if let Some(z) = day_number(&value).filter(|z| (start..=today).contains(z)) {
                        list.insert(z);
                    }
                }
            } else {
                return Err(format!("days.{name}: every, day_of_month or given_by"));
            }
            days.insert(name, list.into_iter().map(date_of_day).collect());
        }
        // Period rules: pairs of the first and the last day, the periods that ended in the range.
        let mut periods: BTreeMap<String, (Vec<String>, Vec<Vec<String>>)> = BTreeMap::new();
        for (name, rule) in object_of(file.get("periods"), "periods")? {
            only_members(&rule, &["every_months", "from_month", "back", "args"], &format!("periods.{name}"))?;
            let n = rule
                .get("every_months")
                .and_then(|x| x.as_number_text())
                .and_then(|t| t.parse::<i64>().ok())
                .filter(|n| *n >= 1)
                .ok_or_else(|| format!("periods.{name}: every_months is a whole number"))?;
            let m0 = rule
                .get("from_month")
                .and_then(|x| x.as_number_text())
                .and_then(|t| t.parse::<i64>().ok())
                .filter(|m| (1..=12).contains(m))
                .ok_or_else(|| format!("periods.{name}: from_month is 1 to 12"))?;
            let back =
                rule.get("back").and_then(Value::as_str).ok_or_else(|| format!("periods.{name}: back is needed"))?;
            let start = back_start(day, back)? + 1;
            let start = floor.map_or(start, |f| start.max(f));
            let names: Vec<String> = match rule.get("args") {
                None => vec!["from".into(), "to".into()],
                Some(Value::Array(a)) if a.len() == 2 => string_list(a, &format!("periods.{name}.args"))?,
                Some(_) => return Err(format!("periods.{name}: args are the two argument names")),
            };
            let (sy, ey) = (
                date_of_day(start)[0..4].parse::<i64>().unwrap_or(1) - 1,
                date_of_day(today)[0..4].parse::<i64>().unwrap_or(1),
            );
            let mut pairs = Vec::new();
            for y in sy..=ey {
                for m in 1..=12 {
                    if (m - m0).rem_euclid(n) != 0 {
                        continue;
                    }
                    let last_total = y * 12 + (m - 1) + (n - 1);
                    let (ly, lm) = (last_total.div_euclid(12), last_total.rem_euclid(12) + 1);
                    let (Some(from), Some(to)) = (day_of(y, m, 1), day_of(ly, lm, month_len(ly, lm))) else { continue };
                    if to >= start && to <= today {
                        pairs.push(vec![date_of_day(from), date_of_day(to)]);
                    }
                }
            }
            periods.insert(name, (names, pairs));
        }
        // Entries.
        let Some(Value::Array(list)) = file.get("figures") else { return Err("figures: a list of entries".into()) };
        let mut entries: Vec<Entry> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        for (i, e) in list.iter().enumerate() {
            only_members(e, &["name", "method", "objects", "dates", "args", "after", "ask"], &format!("figures[{i}]"))?;
            let method = aliases.expand(
                e.get("method").and_then(Value::as_str).ok_or_else(|| format!("figures[{i}]: method is needed"))?,
            );
            let name = e.get("name").and_then(Value::as_str).map_or_else(|| method.clone(), str::to_string);
            if entries.iter().any(|x| x.name == name) {
                return Err(format!("figures[{i}]: the name {name} is used twice"));
            }
            let (class_name, _) = method.rsplit_once('/').ok_or_else(|| format!("{name}: {method} is not a method"))?;
            let read = self.warm_function(&method).and_then(|fd| self.warm_class(class_name).map(|c| (fd, c)));
            let (fd, class) = match read {
                Ok(both) => both,
                // The network's or the allowlist's: one failure in the report, and the rest goes on.
                Err(why) if why.starts_with("unavailable: ") => {
                    notes.push(format!("entry {name}: {why}"));
                    entries.push(Entry {
                        name,
                        method,
                        key_names: Vec::new(),
                        objects: Vec::new(),
                        keys: Vec::new(),
                        dates: Vec::new(),
                        args: Vec::new(),
                        pairs: None,
                        fixed: Vec::new(),
                        ask_last: false,
                        after: Vec::new(),
                        key_ty: BTreeMap::new(),
                        unavailable: Some(why),
                    });
                    continue;
                }
                Err(why) => return Err(format!("{name}: {why}")),
            };
            let fixed_keys: Vec<(String, String)> =
                keys.iter().filter(|(k, _)| class.order.contains(k)).cloned().collect();
            let key_names: Vec<String> =
                class.order.iter().filter(|k| !fixed_keys.iter().any(|(n, _)| n == *k)).cloned().collect();
            // The objects.
            let key_ty = |k: &str| fd.signature.args.get(k).map_or(Type::String, |d| d.ty);
            let last_keys = |call: &[(String, String)]| -> Option<Vec<String>> {
                key_names.iter().map(|k| call.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())).collect()
            };
            let mut objects: Vec<Vec<String>> = Vec::new();
            let spec = e.get("objects");
            match spec {
                None => {
                    self.warm_all_objects(&name, class_name, &class, &fixed_keys, &last_keys, &mut objects, &mut notes)?
                }
                Some(Value::String(t)) if t == "all" => {
                    self.warm_all_objects(&name, class_name, &class, &fixed_keys, &last_keys, &mut objects, &mut notes)?
                }
                Some(Value::String(t)) => return Err(format!("{name}: objects {t:?} is not \"all\"")),
                Some(o @ Value::Object(_)) => {
                    only_members(o, &["has_value", "is", "where"], &format!("{name}: objects"))?;
                    if let Some(Value::String(h)) = o.get("has_value") {
                        for member in self.warm_members(&aliases.expand(h), &fixed_keys)? {
                            objects.extend(last_keys(&member.args));
                        }
                    } else if let (Some(Value::String(w)), Some(is)) = (o.get("where"), o.get("is")) {
                        let want = key_text(is)?;
                        for member in self.warm_members(&aliases.expand(w), &fixed_keys)? {
                            if same_value(&member.value, &want) {
                                objects.extend(last_keys(&member.args));
                            }
                        }
                    } else {
                        return Err(format!("{name}: objects is \"all\", has_value, where with is, or a list"));
                    }
                }
                Some(Value::Array(items)) => {
                    for it in items {
                        let vals: Vec<String> = match it {
                            Value::Array(a) => a.iter().map(key_text).collect::<Result<_, _>>()?,
                            one => vec![key_text(one)?],
                        };
                        if vals.len() != key_names.len() {
                            return Err(format!(
                                "{name}: an object needs {} key value(s): {}",
                                key_names.len(),
                                key_names.join(", ")
                            ));
                        }
                        objects.push(vals);
                    }
                }
                Some(_) => return Err(format!("{name}: objects is \"all\", has_value, where with is, or a list")),
            }
            objects.sort();
            objects.dedup();
            // Fixed view arguments, dates and arguments.
            let mut fixed_args = Vec::new();
            for (k, v) in &fixed {
                if let Some(ad) = fd.signature.args.get(k) {
                    fixed_args.push((k.clone(), literal(ad.ty, v)?));
                }
            }
            let mut dates: Vec<(String, Vec<String>)> = Vec::new();
            let date_arg = |label: &str, rule: &str| -> Result<Vec<String>, String> {
                let _ = label;
                days.get(rule).cloned().ok_or_else(|| format!("{name}: the day rule {rule} is not in days"))
            };
            match e.get("dates") {
                None => {}
                Some(Value::String(rule)) => {
                    let arg = view
                        .first()
                        .cloned()
                        .or_else(|| {
                            let c: Vec<&String> = fd
                                .signature
                                .args
                                .iter()
                                .filter(|(k, d)| {
                                    // An argument with a declared default need not be given: it is not the one the rule is for.
                                    let defaulted = fd.arg_extras.get(*k).is_some_and(|x| x.default_literal.is_some() || x.default_asof);
                                    d.ty == Type::Date
                                        && !class.order.contains(k)
                                        && !defaulted
                                        && !fixed_args.iter().any(|(f, _)| f == *k)
                                })
                                .map(|(k, _)| k)
                                .collect();
                            (c.len() == 1).then(|| c[0].clone())
                        })
                        .ok_or_else(|| format!("{name}: dates names a rule, but the file has no view and the method has not one date argument"))?;
                    dates.push((arg, date_arg("", rule)?));
                }
                Some(Value::Object(m)) => {
                    for (arg, rule) in m {
                        let rule = rule.as_str().ok_or_else(|| format!("{name}: dates.{arg} is a day rule name"))?;
                        dates.push((arg.clone(), date_arg(arg, rule)?));
                    }
                }
                Some(_) => return Err(format!("{name}: dates is a day rule name or an object")),
            }
            let mut args: Vec<(String, Vec<String>)> = Vec::new();
            let mut pairs = None;
            if let Some(a) = e.get("args") {
                for (k, v) in a.as_object().ok_or_else(|| format!("{name}: args is an object"))? {
                    match v {
                        Value::Array(items) => {
                            let ty = fd
                                .signature
                                .args
                                .get(k)
                                .map(|d| d.ty)
                                .ok_or_else(|| format!("{name}: {method} has no argument {k}"))?;
                            args.push((k.clone(), items.iter().map(|x| literal(ty, x)).collect::<Result<_, _>>()?));
                        }
                        Value::Object(_) => {
                            let p = v.get("periods").and_then(Value::as_str).ok_or_else(|| {
                                format!("{name}: args.{k}: a list, or periods with a period rule name")
                            })?;
                            let (names, ps) = periods
                                .get(p)
                                .ok_or_else(|| format!("{name}: the period rule {p} is not in periods"))?;
                            let types: Vec<Type> = names.iter().map(|n| key_ty(n)).collect();
                            let ps: Vec<Vec<String>> = ps
                                .iter()
                                .map(|pair| {
                                    pair.iter()
                                        .zip(&types)
                                        .map(|(x, t)| if *t == Type::String { format!("\"{x}\"") } else { x.clone() })
                                        .collect()
                                })
                                .collect();
                            pairs = Some((names.clone(), ps));
                        }
                        _ => return Err(format!("{name}: args.{k}: a list, or periods with a period rule name")),
                    }
                }
            }
            // Every argument of the method is given once.
            for k in fd.signature.args.keys() {
                let n = fixed_keys.iter().filter(|(x, _)| x == k).count()
                    + key_names.iter().filter(|x| *x == k).count()
                    + dates.iter().filter(|(x, _)| x == k).count()
                    + args.iter().filter(|(x, _)| x == k).count()
                    + pairs.as_ref().map_or(0, |(ns, _)| ns.iter().filter(|x| *x == k).count())
                    + fixed_args.iter().filter(|(x, _)| x == k).count();
                if n == 0 {
                    // Left out, an argument takes its declared default: a literal one is one fixed value (one name for the
                    // figure); a default of the asof is a new name every day, which a warm-up would lose each night.
                    let extras = fd.arg_extras.get(k);
                    if extras.is_some_and(|x| x.default_literal.is_some()) {
                        continue;
                    }
                    if extras.is_some_and(|x| x.default_asof) {
                        return Err(format!(
                            "{name}: the argument {k} of {method} defaults to the asof, so the figure would have a new name every day; give it a day in fixed, dates or args"
                        ));
                    }
                    return Err(format!(
                        "{name}: the argument {k} of {method} is not given (keys, fixed, dates or args)"
                    ));
                }
                if n > 1 {
                    return Err(format!("{name}: the argument {k} is given more than once (it is fixed in the file)"));
                }
            }
            let after = match e.get("after") {
                None => Vec::new(),
                Some(Value::Array(a)) => string_list(a, &format!("{name}: after"))?,
                Some(_) => return Err(format!("{name}: after is a list of entry names")),
            };
            let ask_last = match e.get("ask").and_then(Value::as_str) {
                None | Some("all") => false,
                Some("last") => true,
                Some(other) => return Err(format!("{name}: ask is \"all\" or \"last\", not {other:?}")),
            };
            if objects.is_empty() {
                notes.push(format!("entry {name}: nothing to ask: {class_name} has no object to ask for"));
            } else if pairs.as_ref().is_some_and(|(_, v)| v.is_empty()) {
                notes.push(format!("entry {name}: nothing to ask: no period of its rule ends in the range"));
            } else if dates.iter().any(|(_, d)| d.is_empty()) || (dates.is_empty() && e.get("dates").is_some()) {
                notes.push(format!("entry {name}: nothing to ask: no day of its rule is in the range"));
            }
            let key_ty: BTreeMap<String, Type> = class
                .order
                .iter()
                .map(|k| (k.clone(), fd.signature.args.get(k).map_or(Type::String, |d| d.ty)))
                .collect();
            args.sort_by(|a, b| a.0.cmp(&b.0));
            entries.push(Entry {
                key_ty,
                unavailable: None,
                name,
                method,
                key_names,
                objects,
                keys: fixed_keys,
                dates,
                args,
                pairs,
                fixed: fixed_args,
                ask_last,
                after,
            });
        }
        // An entry whose class could not be read says nothing about the keys.
        let unread = entries.iter().any(|e| e.unavailable.is_some());
        for (k, _) in keys.iter().filter(|_| !unread) {
            if !entries.iter().any(|e| e.key_ty.contains_key(k)) {
                notes.push(format!("keys: {k} is a key of no entry's class"));
            }
        }
        let entries = self.warm_order(entries, only, &mut notes)?;
        Ok(Plan { entries, notes })
    }

    /// The objects of a class by its recorded cells: the stored function its extent names, else the first stored method that
    /// has exactly the class's keys.
    #[allow(clippy::too_many_arguments)]
    fn warm_all_objects(
        &self,
        name: &str,
        class_name: &str,
        class: &ClassDescriptor,
        fixed_keys: &[(String, String)],
        last_keys: LastKeys<'_>,
        objects: &mut Vec<Vec<String>>,
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        // The class's own list (16.1, `extent.objects_from`), as the slice of a computed method takes it.
        let now = self.shared.now();
        let list = datumesh_formula::definition::object_list(class_name, &Callees::new(&self.shared), &now)?;
        let from: Vec<String> = match list {
            Some(l) => l.functions().map(|(n, _)| n.to_string()).collect(),
            None => {
                // Without a list: the function its extent names (`extent.keys`), else the first stored method that has exactly
                // the class's keys, said in the report.
                let named = class.extent.as_ref().and_then(|x| x.keys.clone()).and_then(|h| {
                    class.methods.iter().find(|(_, mh)| **mh == h).map(|(m, _)| format!("{class_name}/{m}"))
                });
                let taken = match named {
                    Some(f) => f,
                    None => {
                        let f = class
                            .methods
                            .keys()
                            .map(|m| format!("{class_name}/{m}"))
                            .find(|f| {
                                self.warm_function_held(f).is_ok_and(|d| {
                                    d.lang == "stored"
                                        && d.signature.args.len() == class.order.len()
                                        && class.order.iter().all(|k| d.signature.args.contains_key(k))
                                })
                            })
                            .ok_or_else(|| {
                                format!(
                                    "{name}: objects \"all\": {class_name} names no list of its objects (extent.objects_from) and has no stored method with exactly its keys"
                                )
                            })?;
                        notes.push(format!(
                            "entry {name}: {class_name} names no list of its objects (extent.objects_from); took the objects of its stored method {f}"
                        ));
                        f
                    }
                };
                vec![taken]
            }
        };
        for f in from {
            for member in self.warm_members(&f, fixed_keys)? {
                objects.extend(last_keys(&member.args));
            }
        }
        Ok(())
    }

    /// The names a method reads, directly and through the functions it reads, bounded.
    fn warm_reads(&self, method: &str) -> (BTreeSet<String>, bool) {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut todo = vec![method.to_string()];
        while let Some(m) = todo.pop() {
            if seen.len() > 500 {
                return (seen, true);
            }
            if let Ok(d) = self.warm_function_held(&m) {
                for i in d.inputs {
                    if seen.insert(i.clone()) {
                        todo.push(i);
                    }
                }
            }
        }
        (seen, false)
    }

    /// Entries by what their formulas read, then by `after`, then by file order; with `only`, that entry and what it needs.
    fn warm_order(
        &self,
        entries: Vec<Entry>,
        only: Option<&str>,
        notes: &mut Vec<String>,
    ) -> Result<Vec<Entry>, String> {
        let n = entries.len();
        let index = |name: &str| entries.iter().position(|e| e.name == name);
        let mut before: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for (i, e) in entries.iter().enumerate() {
            for a in &e.after {
                let j = index(a).ok_or_else(|| format!("{}: after names {a}, which is not an entry", e.name))?;
                before[i].insert(j);
            }
            let (reads, cut) = self.warm_reads(&e.method);
            if cut {
                notes.push(format!(
                    "entry {}: its formulas read more than 500 names; the order by what they read may be incomplete",
                    e.name
                ));
            }
            for (j, o) in entries.iter().enumerate() {
                if j != i && o.method != e.method && reads.contains(&o.method) {
                    before[i].insert(j);
                }
            }
        }
        let wanted: Option<BTreeSet<usize>> = match only {
            None => None,
            Some(name) => {
                let root = index(name).ok_or_else(|| format!("--only {name}: not an entry"))?;
                let (mut set, mut todo) = (BTreeSet::new(), vec![root]);
                while let Some(i) = todo.pop() {
                    if set.insert(i) {
                        todo.extend(before[i].iter().copied());
                    }
                }
                Some(set)
            }
        };
        let (mut done, mut order): (BTreeSet<usize>, Vec<usize>) = (BTreeSet::new(), Vec::new());
        while order.len() < n {
            let next = (0..n).find(|i| !done.contains(i) && before[*i].iter().all(|j| done.contains(j)));
            match next {
                Some(i) => {
                    done.insert(i);
                    order.push(i);
                }
                None => {
                    let left: Vec<&str> =
                        (0..n).filter(|i| !done.contains(i)).map(|i| entries[i].name.as_str()).collect();
                    return Err(format!(
                        "the entries read each other in a cycle (by after or by their formulas): {}",
                        left.join(", ")
                    ));
                }
            }
        }
        let mut slots: Vec<Option<Entry>> = entries.into_iter().map(Some).collect();
        Ok(order
            .into_iter()
            .filter(|i| wanted.as_ref().is_none_or(|w| w.contains(i)))
            .filter_map(|i| slots[i].take())
            .collect())
    }
}

/// A literal as a call writes it, as the plain value: a quoted string without its quotes.
fn plain(lit: &str) -> String {
    match lit.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        Some(inner) => inner.replace("\"\"", "\""),
        None => lit.to_string(),
    }
}

impl Plan {
    /// The plan as the export's `figures` form, every day and object written out: `{"figures": [{name, method, objects,
    /// dates, args}]}`. An entry that asks only the last day (`ask: "last"`) lists that day alone. Period arguments are two
    /// lists paired by position; a view argument fixed once is a list of one.
    pub(crate) fn to_json(&self) -> Value {
        let entries = self
            .entries
            .iter()
            .filter(|e| e.unavailable.is_none())
            .map(|e| {
                let objects = if e.key_names.len() == 1 {
                    strings(&e.objects.iter().filter_map(|o| o.first().cloned()).collect::<Vec<_>>())
                } else {
                    Value::Array(e.objects.iter().map(|o| strings(o)).collect())
                };
                let day_lists: Vec<(String, Vec<String>)> = e
                    .dates
                    .iter()
                    .enumerate()
                    .map(|(i, (k, d))| {
                        let d = if e.ask_last && i == 0 { d.last().cloned().into_iter().collect() } else { d.clone() };
                        (k.clone(), d)
                    })
                    .collect();
                let dates = match day_lists.as_slice() {
                    [] => Value::Array(Vec::new()),
                    [(_, d)] => strings(d),
                    many => Value::Object(many.iter().map(|(k, v)| (k.clone(), strings(v))).collect()),
                };
                // The export's own form: an argument is a list, and the lists are every combination; a view argument fixed
                // once is a list of one. The period pairs are not lists: each period is an entry of its own.
                let mut args: Vec<(String, Value)> = Vec::new();
                for (k, lit) in &e.fixed {
                    args.push((k.clone(), strings(&[plain(lit)])));
                }
                for (k, v) in &e.args {
                    args.push((k.clone(), strings(&v.iter().map(|x| plain(x)).collect::<Vec<_>>())));
                }
                let one = |name: String, extra: Vec<(String, Value)>| -> Value {
                    let mut a = args.clone();
                    a.extend(extra);
                    obj(vec![
                        ("name", s(name)),
                        ("method", s(e.method.clone())),
                        ("objects", objects.clone()),
                        ("dates", dates.clone()),
                        ("args", Value::Object(a)),
                    ])
                };
                match &e.pairs {
                    None => vec![one(e.name.clone(), Vec::new())],
                    Some((names, values)) => values
                        .iter()
                        .map(|p| {
                            let plain_p: Vec<String> = p.iter().map(|x| plain(x)).collect();
                            let extra = names
                                .iter()
                                .zip(&plain_p)
                                .map(|(n, v)| (n.clone(), strings(std::slice::from_ref(v))))
                                .collect();
                            one(
                                format!(
                                    "{}, {} to {}",
                                    e.name,
                                    plain_p.first().cloned().unwrap_or_default(),
                                    plain_p.get(1).cloned().unwrap_or_default()
                                ),
                                extra,
                            )
                        })
                        .collect(),
                }
            })
            .collect::<Vec<Vec<Value>>>()
            .concat();
        let mut out = vec![("figures", Value::Array(entries))];
        if !self.notes.is_empty() {
            out.push(("notes", strings(&self.notes)));
        }
        obj(out)
    }
}

/// The product of lists, in order (the first list varies slowest).
fn product(lists: &[Vec<String>]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = vec![Vec::new()];
    for l in lists {
        out = out
            .into_iter()
            .flat_map(|p| l.iter().map(move |x| p.iter().cloned().chain(std::iter::once(x.clone())).collect()))
            .collect();
    }
    out
}

/// A member of a slice read: the arguments of its call (names and lexical values) and its value (lexical text).
struct Member {
    args: Vec<(String, String)>,
    value: String,
}

/// The key values an object has from the arguments of a cell's call, in class order; `None` when one is missing.
type LastKeys<'a> = &'a dyn Fn(&[(String, String)]) -> Option<Vec<String>>;

/// How often one question is asked again at the most: each ask goes on from the one before, so this ends only one that others
/// keep changing.
const MOST_ASKS: usize = 1000;

/// The outcome of one question.
enum Asked {
    Made,
    Found,
    Limit(String),
    Failed(String),
}

impl Resolver {
    /// Asks the question `call` once: whether it was made now, found kept, or failed (and why).
    fn warm_ask(&self, call: &str) -> Asked {
        let store = &self.shared.store;
        let id = self.call_of(call, None).ok().and_then(|c| {
            let name = format!("{}/{}", c.cell.ns, c.cell.fn_name);
            let h = match c.fn_hash.clone() {
                Some(h) => Some(h),
                None => store.resolve_binding(&name, END).ok().flatten().map(|b| b.fn_hash),
            }?;
            c.cell.resolve(&h).ok().map(|cell| cell.id())
        });
        let held = |id: &Option<String>| -> Option<String> {
            let id = id.as_ref()?;
            store.held_check(id, END).ok().flatten().map(|(v, _)| v.receipt_hash)
        };
        let before = held(&id);
        let limit = |t: &str| t.contains("E_FORMULA_BUDGET");
        // A stop with its text, whatever words its author used.
        let stopped = |said| Asked::Failed(format!("{}: {}", Fault::Stop.as_str(), Error::Stopped(said)));
        match self.get(call) {
            Err(Error::Stopped(said)) => stopped(said),
            Err(e) => {
                let t = e.to_string();
                if limit(&t) {
                    Asked::Limit(t)
                } else {
                    Asked::Failed(t)
                }
            }
            Ok(reply) => {
                let text = reply.detail.clone().unwrap_or_default();
                if reply.outcome().as_deref() == Some("ok") {
                    let after = held(&id).or_else(|| reply.receipt().map(|r| r.hash().to_string()));
                    return if before.is_some() && before == after { Asked::Found } else { Asked::Made };
                }
                if let Some(said) = reply.stopped() {
                    return stopped(said);
                }
                let body = String::from_utf8_lossy(&reply.body).into_owned();
                let why = if text.is_empty() { body } else { format!("{text} {body}") };
                if limit(&why) {
                    Asked::Limit(why)
                } else {
                    Asked::Failed(why)
                }
            }
        }
    }

    /// Asks `call` until it is answered, as long as each stop at the limit kept figures the next ask goes on from: a figure
    /// that was built in parts and has to be worked out again over changed lists gets through so. Each ask is a question
    /// of its own, under the limit; `parts` counts those after the first.
    fn warm_ask_on(&self, call: &str, parts: &mut usize) -> Asked {
        let mut asked = self.warm_ask(call);
        for _ in 0..MOST_ASKS {
            match &asked {
                Asked::Limit(why) if why.contains(crate::fetch::GOES_ON) => {}
                _ => break,
            }
            *parts += 1;
            asked = self.warm_ask(call);
        }
        asked
    }

    /// Asks the plan, entry by entry, saying at the end what was made, found and failed.
    pub(crate) fn warm_run(&self, plan: &Plan, first_part: usize, progress: &mut dyn FnMut(&str)) -> Report {
        let began = Instant::now();
        let mut report = Report::default();
        for n in &plan.notes {
            progress(n);
        }
        report.notes = plan.notes.clone();
        for e in &plan.entries {
            if let Some(why) = &e.unavailable {
                report.failures.push((e.name.clone(), e.method.clone(), why.clone()));
                progress(&format!("entry {}: asked 1, made 0, found 0, failed 1 (unavailable)", e.name));
                report.entries.push(EntryReport {
                    name: e.name.clone(),
                    asked: 1,
                    made: 0,
                    found: 0,
                    failed: 1,
                    seconds: 0.0,
                });
                continue;
            }
            let t0 = Instant::now();
            let mut er = EntryReport { name: e.name.clone(), asked: 0, made: 0, found: 0, failed: 0, seconds: 0.0 };
            let mut limit_hit = false;
            let other: Vec<Vec<String>> = e.args.iter().map(|(_, v)| v.clone()).collect();
            let pair_rows: Vec<Vec<String>> = match &e.pairs {
                Some((_, v)) => v.clone(),
                None => vec![Vec::new()],
            };
            let pair_names: Vec<String> = e.pairs.as_ref().map(|(n, _)| n.clone()).unwrap_or_default();
            // The call of one figure: every argument labelled; key values are strings, a view argument fixed once is a literal.
            let call_of = |obj: &[String], rest: &[String], pair: &[String], dates: &[String]| -> String {
                let by_type = |k: &str, v: &str| lit_text(e.key_ty.get(k).copied().unwrap_or(Type::String), v);
                let mut parts: Vec<String> = Vec::new();
                for (k, v) in &e.keys {
                    parts.push(format!("{k}: {}", by_type(k, v)));
                }
                for (k, lit) in &e.fixed {
                    parts.push(format!("{k}: {lit}"));
                }
                for (i, k) in e.key_names.iter().enumerate() {
                    parts.push(format!("{k}: {}", by_type(k, &obj[i])));
                }
                for ((k, _), v) in e.args.iter().zip(rest) {
                    parts.push(format!("{k}: {v}"));
                }
                for (k, v) in pair_names.iter().zip(pair) {
                    parts.push(format!("{k}: {v}"));
                }
                for ((k, _), v) in e.dates.iter().zip(dates) {
                    parts.push(format!("{k}: {v}"));
                }
                format!("{}({})", e.method, parts.join(", "))
            };
            let date_lists: Vec<Vec<String>> = e.dates.iter().map(|(_, d)| d.clone()).collect();
            let record = |er: &mut EntryReport, report: &mut Report, call: &str, a: Asked| -> bool {
                er.asked += 1;
                report.parts += 1;
                match a {
                    Asked::Made => er.made += 1,
                    Asked::Found => er.found += 1,
                    Asked::Failed(why) => {
                        er.failed += 1;
                        report.failures.push((e.name.clone(), call.to_string(), why));
                    }
                    Asked::Limit(why) => {
                        er.failed += 1;
                        report.failures.push((e.name.clone(), call.to_string(), why));
                        return true;
                    }
                }
                false
            };
            for obj in &e.objects {
                for rest in product(&other) {
                    for pair in &pair_rows {
                        if e.ask_last && !date_lists.is_empty() {
                            // A chain by day: the last day makes the days before it; cut into ascending pieces when it
                            // reaches the limit.
                            let primary = &date_lists[0];
                            let others = product(&date_lists[1..]);
                            for tail in &others {
                                let dates_of = |day: &str| -> Vec<String> {
                                    std::iter::once(day.to_string()).chain(tail.iter().cloned()).collect()
                                };
                                let mut pieces: Vec<&[String]> = vec![primary.as_slice()];
                                if first_part > 0 && primary.len() > first_part {
                                    pieces = primary.chunks(first_part).collect();
                                }
                                let mut work: Vec<&[String]> = pieces.into_iter().rev().collect();
                                while let Some(piece) = work.pop() {
                                    let Some(last) = piece.last() else { continue };
                                    let call = call_of(obj, &rest, pair, &dates_of(last));
                                    let asked = if piece.len() > 1 {
                                        self.warm_ask(&call)
                                    } else {
                                        self.warm_ask_on(&call, &mut report.parts)
                                    };
                                    match asked {
                                        Asked::Limit(why) if piece.len() > 1 => {
                                            let _ = why;
                                            report.parts += 1;
                                            let (a, b) = piece.split_at(piece.len() / 2);
                                            work.push(b);
                                            work.push(a);
                                        }
                                        other => {
                                            if record(&mut er, &mut report, &call, other) {
                                                limit_hit = true;
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            for dates in product(&date_lists) {
                                let call = call_of(obj, &rest, pair, &dates);
                                let a = self.warm_ask_on(&call, &mut report.parts);
                                if record(&mut er, &mut report, &call, a) {
                                    limit_hit = true;
                                }
                            }
                        }
                    }
                }
            }
            if limit_hit {
                report.hit_step_limit.push(e.name.clone());
            }
            er.seconds = t0.elapsed().as_secs_f64();
            progress(&format!(
                "entry {}: asked {}, made {}, found {}, failed {} in {:.1} s",
                er.name, er.asked, er.made, er.found, er.failed, er.seconds
            ));
            report.entries.push(er);
        }
        report.seconds = began.elapsed().as_secs_f64();
        report.peak_memory_mb = std::fs::read_to_string("/proc/self/status").ok().and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("VmHWM:"))
                .and_then(|r| r.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
                .map(|kb| kb / 1024)
        });
        report
    }
}

impl Report {
    /// The end line: the counts, and each failure with its reason.
    pub(crate) fn to_json(&self) -> Value {
        let sum = |f: fn(&EntryReport) -> usize| self.entries.iter().map(f).sum::<usize>();
        let failures = self
            .failures
            .iter()
            .map(|(e, c, r)| obj(vec![("entry", s(e.clone())), ("cell", s(c.clone())), ("reason", s(r.clone()))]))
            .collect();
        let warm = obj(vec![
            ("entries", num(self.entries.len())),
            ("asked", num(sum(|e| e.asked))),
            ("made", num(sum(|e| e.made))),
            ("found", num(sum(|e| e.found))),
            ("failed", num(sum(|e| e.failed))),
            ("hit_step_limit", strings(&self.hit_step_limit)),
            ("parts", num(self.parts)),
            ("seconds", json::parse(format!("{:.1}", self.seconds).as_bytes()).unwrap_or(Value::Null)),
            (
                "peak_memory_mb",
                self.peak_memory_mb
                    .map_or(Value::Null, |m| json::parse(m.to_string().as_bytes()).unwrap_or(Value::Null)),
            ),
        ]);
        let mut end = vec![("warm", warm), ("failures", Value::Array(failures))];
        if !self.notes.is_empty() {
            end.push(("notes", strings(&self.notes)));
        }
        obj(end)
    }
}
