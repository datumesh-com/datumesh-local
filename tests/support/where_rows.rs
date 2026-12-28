//! Shared by `where_rows.rs` and `where_walk.rs` (included with `#[path]`): a home whose rows have a date and an amount, the figures by
//! day over them, and the command in process. Provisional: the rows by value (SPEC 15.13; BRIEF-where.md).
//!
//! Recorded: `local/date(id)` and `local/amount(id)`. By the day `d` (four days, its `extent`): `n(d)` how many rows have the date
//! and `total(d)` the sum of their amounts, by `where`; `n_all(d)` and `total_all(d)` the same by `filter` over every row;
//! `above(d)` = `total(d) + 1`.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use datumesh_core::json::{self, Value};
use datumesh_local::{Config, Resolver};

use crate::common::{envelope, jsonl, s, TempDir};
use crate::files_host::{dm, publisher_home};

pub const DAYS: [&str; 4] = ["2026-03-01", "2026-03-02", "2026-03-03", "2026-03-04"];

pub const SIG_DATE: &str =
    r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": "date"}"#;
pub const SIG_AMOUNT: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;

pub fn day_sig(unit: &str) -> String {
    format!(
        r#"{{"args": {{"d": {{"extent": {{"hi": "{}", "lo": "{}"}}, "type": "date", "valid": false}}}}, "order": ["d"], "returns": {{"type": "number", "unit": "{unit}"}}}}"#,
        DAYS[3], DAYS[0]
    )
}

pub fn parse(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap_or_else(|e| panic!("{e:?}: {t}"))
}

/// The figures over the rows of the namespace `ns` (`local.invalid`): the name, the body and the unit.
pub fn figures(ns: &str) -> Vec<(&'static str, String, &'static str)> {
    let by_value = format!("where({ns}/date(id: *), d)");
    let every = format!("filter({ns}/date(id: *), x -> x = d)");
    vec![
        ("n", format!("count({by_value})"), "count"),
        ("n_all", format!("count({every})"), "count"),
        ("total", format!("sum(for_each({ns}/amount(id: *), {by_value}))"), "1"),
        ("total_all", format!("sum(for_each({ns}/amount(id: *), {every}))"), "1"),
        ("above", format!("{ns}/total(d: d) + 1"), "1"),
    ]
}

pub fn define(r: &Resolver) {
    r.define_stored("local/date", &parse(SIG_DATE)).unwrap();
    r.define_stored("local/amount", &parse(SIG_AMOUNT)).unwrap();
    for (f, body, unit) in figures("local.invalid") {
        r.define_formula(&format!("local/{f}"), &body, &parse(&day_sig(unit))).unwrap_or_else(|e| panic!("{f}: {e:?}"));
    }
}

/// A home, offline, on the system's clock.
pub fn open(home: &Path) -> Resolver {
    let mut c = Config::in_dir(home).unwrap();
    c.offline = true;
    Resolver::open(c).unwrap()
}

pub struct Home {
    pub dir: TempDir,
    pub path: PathBuf,
    runs: std::cell::Cell<usize>,
}

fn line(f: &str, id: &str, outcome: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "local/{f}", "args": {{"id": {{"type": "string", "value": "{id}"}}}}}}, {outcome}, "licence": "CC0-1.0", "summary": "Synthetic test data."}}"#
    )
}

pub fn date(id: &str, day: &str) -> String {
    line("date", id, &format!(r#""value": {{"type": "date", "value": "{day}"}}"#))
}

pub fn amount(id: &str, v: i64) -> String {
    line("amount", id, &format!(r#""value": {{"type": "number", "value": "{v}"}}"#))
}

pub fn withdrawn(f: &str, id: &str) -> String {
    line(f, id, r#""withdrawn": "Recorded in error.""#)
}

impl Home {
    /// A home with the functions and no row.
    pub fn new(label: &str) -> Home {
        let dir = TempDir::new(label);
        let path = publisher_home(dir.path());
        define(&open(&path));
        Home { dir, path, runs: std::cell::Cell::new(0) }
    }

    /// The rows a (day 1, 10), b (day 1, 5) and c (day 2, 7).
    pub fn three_rows(label: &str) -> Home {
        let h = Home::new(label);
        let (one, two) = (DAYS[0], DAYS[1]);
        h.publish(&[date("a", one), date("b", one), date("c", two), amount("a", 10), amount("b", 5), amount("c", 7)]);
        h
    }

    /// `datumesh --offline <args>`.
    pub fn run(&self, args: &[&str]) -> (i32, String, String) {
        let mut all = vec!["--offline"];
        all.extend_from_slice(args);
        dm(&self.path, &all)
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let (code, out, err) = self.run(args);
        assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
        out
    }

    /// `datumesh publish <file>`, at the time it is.
    pub fn publish(&self, lines: &[String]) {
        self.runs.set(self.runs.get() + 1);
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let file = jsonl(&self.dir, &format!("rows-{}.jsonl", self.runs.get()), &refs);
        self.ok(&["publish", &file.to_string_lossy()]);
    }

    /// `datumesh get` of figure `f` of `day`: the value, or none where it is absent.
    pub fn get(&self, f: &str, day: &str) -> Option<String> {
        self.get_asof(f, day, None)
    }

    pub fn get_asof(&self, f: &str, day: &str, asof: Option<&str>) -> Option<String> {
        let (_, out, err) = self.run(&["get", &call(f, day, asof)]);
        said(out.lines().next().unwrap_or_else(|| panic!("no answer: {err}")).as_bytes())
    }
}

pub fn call(f: &str, day: &str, asof: Option<&str>) -> String {
    match asof {
        None => format!("local.invalid/{f}(d: {day})"),
        Some(t) => format!("local.invalid/{f}(d: {day})?asof={t}"),
    }
}

/// The value of an `ok` envelope, or none for a listed row without an amount; anything else fails the test.
pub fn said(body: &[u8]) -> Option<String> {
    let v = envelope(body);
    match v.get("outcome").and_then(Value::as_str) {
        Some("ok") => Some(s(v.get("receipt").unwrap(), "value")),
        Some("not_covered") if s(&v, "fault") == "E_FORMULA_ABSENT" => None,
        _ => panic!("neither a value nor absent: {}", String::from_utf8_lossy(body)),
    }
}

/// The same by a resolver that lives on.
pub fn held(r: &Resolver, f: &str, day: &str) -> Option<String> {
    said(&r.get(&call(f, day, None)).unwrap().body)
}
