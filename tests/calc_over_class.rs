//! `calc` over a class's open key (the coordinator's request of 25 Dec; written before the source was compiled, tests
//! unreleased). `calc 'sum(local.invalid/acct/balance(account: *, day: 2026-01-05))'` was E_FORMULA_UNBOUNDED although the class
//! has `extent.objects_from`; calc now fills the lists as a definition does.
//! Class `acct` (key `account`; `opened`, `moves` stored; `balance` reads itself the day before; `extent.objects_from: ["opened"]`);
//! accounts `a` (moves 100, 50, -20, 30, 40 on 1 to 5 January 2026) and `b` = 2a; balance on 5 January: a 200, b 400.
//! Cases: sum 600, count 2, a filter (sum of balances over 300: 400), a subclass `s1` (`super.balance(day) + 10`: a 250, b 450,
//! sum 700), another host's class fetched, an asof before `b` was recorded (the list as of then), a class without `from` stays
//! E_FORMULA_UNBOUNDED, a string and a boolean result; the answer's `formula` stays as written (no `for_each(`).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::sync::Arc;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use files_host::publisher_home;
use tools::{everything, is_error, jcs, q, structured, tool};

const T_A: &str = "2026-12-01T10:00:00.000000Z";
const T_B: &str = "2026-12-03T10:00:00.000000Z";
const BETWEEN: &str = "2026-12-02T10:00:00.000000Z";
const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;
const ACCT_SIG: &str = r#"{"args": {"account": {"type": "string", "valid": false}}, "order": ["account"], "returns": {"type": "number", "unit": "1"}}"#;
const DAY_SIG: &str = r#"{"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false}}, "order": ["account", "day"], "returns": {"type": "number", "unit": "1"}}"#;
const BALANCE: &str = "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)";

fn class_text(with_from: bool, parent: Option<&str>, balance: &str) -> String {
    let ext = if with_from { r#""extent": {"objects_from": ["opened"]}, "# } else { "" };
    let ms = format!(
        r#""opened": {{"stored": {ACCT_SIG}}}, "moves": {{"stored": {DAY_SIG}}}, "balance": {{"formula": {}, "signature": {DAY_SIG}}}"#,
        q(balance)
    );
    match parent {
        None => format!(
            r#"{{"keys": {{"account": {{"key_normalisation": "none", "type": "string"}}}}, {ext}"methods": {{{ms}}}, "order": ["account"], "steward": {STEWARD}}}"#
        ),
        Some(p) => format!(
            r#"{{"keys": {{}}, {ext}"methods": {{"balance": {{"formula": {}, "signature": {DAY_SIG}}}}}, "order": [], "parent": "{p}", "steward": {STEWARD}}}"#,
            q(balance)
        ),
    }
}

fn cell(function: &str, args: &[(&str, &str, &str)], value: &str, tx: &str) -> String {
    let a: Vec<String> = args.iter().map(|(k, t, v)| format!(r#""{k}": {{"type": "{t}", "value": "{v}"}}"#)).collect();
    format!(
        r#"{{"cell": {{"fn": "{function}", "args": {{{}}}}}, "value": {{"type": "number", "value": "{value}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A figure."}}"#,
        a.join(", ")
    )
}

struct Home {
    _dir: TempDir,
    tmp: TempDir,
    r: Arc<Resolver>,
    clock: Arc<ManualClock>,
}

fn home(label: &str, with_from: bool, class: &str) -> Home {
    let dir = TempDir::new(label);
    let path = publisher_home(dir.path());
    let mut c = Config::in_dir(&path).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Arc::new(Resolver::open_with_clock(c, clock.clone()).unwrap());
    r.define_class(class, class_text(with_from, None, BALANCE).as_bytes()).unwrap_or_else(|e| panic!("{e:?}"));
    let h = Home { _dir: dir, tmp: TempDir::new(&format!("{label}-rows")), r, clock };
    let f = format!("local/{}", class.rsplit('/').next().unwrap());
    let mut lines = Vec::new();
    for (acct, k, at) in [("a", 1, T_A), ("b", 2, T_B)] {
        lines.push(cell(&format!("{f}/opened"), &[("account", "string", acct)], "1", at));
        for (d, v) in
            ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"].iter().zip([100, 50, -20, 30, 40])
        {
            lines.push(cell(
                &format!("{f}/moves"),
                &[("account", "string", acct), ("day", "date", d)],
                &(k * v).to_string(),
                T_A,
            ));
        }
    }
    h.publish("rows.jsonl", T_B, &lines);
    h
}

impl Home {
    fn publish(&self, label: &str, at: &str, lines: &[String]) {
        self.clock.set(at);
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        self.r.publish(&jsonl(&self.tmp, label, &refs)).unwrap_or_else(|e| panic!("{label}: {e:?}"));
    }
    fn calc(&self, formula: &str, asof: Option<&str>) -> Value {
        let srv = McpServer::new(self.r.clone());
        let a = asof.map(|a| format!(r#", "asof": "{a}""#)).unwrap_or_default();
        tool(&srv, "calc", &format!(r#"{{"formula": {}{a}}}"#, q(formula)))
    }
}

fn value_of(v: &Value) -> String {
    assert!(!is_error(v), "{}", everything(v));
    let s = structured(v);
    let x = s.get("value").unwrap_or_else(|| panic!("{}", jcs(s)));
    x.as_str().map(str::to_string).or_else(|| x.as_number_text().map(str::to_string)).unwrap_or_else(|| jcs(x))
}

const SUM: &str = "sum(local.invalid/acct/balance(account: *, day: 2026-01-05))";

#[test]
fn sum_count_filter_and_the_answer_stays_as_written() {
    let h = home("calc-over", true, "local/acct");
    let v = h.calc(SUM, None);
    assert_eq!(value_of(&v), "600", "{}", everything(&v));
    let s = structured(&v);
    assert_eq!(s.get("formula").and_then(Value::as_str), Some(SUM), "the formula stays as written: {}", jcs(s));
    assert!(!jcs(s).contains("for_each("), "no for_each() in the answer: {}", jcs(s));
    assert_eq!(value_of(&h.calc("count(local.invalid/acct/balance(account: *, day: 2026-01-05))", None)), "2");
    let f = "sum(filter(local.invalid/acct/balance(account: *, day: 2026-01-05), v -> v > 300))";
    assert_eq!(value_of(&h.calc(f, None)), "400");
}

#[test]
fn a_string_and_a_boolean_result_over_the_list_too() {
    let h = home("calc-over-types", true, "local/acct");
    assert_eq!(value_of(&h.calc(&format!("text({SUM})"), None)), "600");
    let b = value_of(&h.calc(&format!("{SUM} > 500"), None));
    assert!(b == "true" || b == "TRUE", "{b}");
}

/// A subclass with `super.balance(day) + 10`: a 250 and b 450 on 5 January: 700.
#[test]
fn a_subclass_over_the_same_methods() {
    let h = home("calc-over-sub", true, "local/acct");
    let parent = {
        let d = h.r.describe("local/acct").unwrap();
        json::parse(&d.body).unwrap().get("class_hash").and_then(Value::as_str).unwrap().to_string()
    };
    h.r.define_class("local/s1", class_text(true, Some(&parent), "super.balance(day) + 10").as_bytes())
        .unwrap_or_else(|e| panic!("{e:?}"));
    let v = h.calc("sum(local.invalid/s1/balance(account: *, day: 2026-01-05))", None);
    assert_eq!(value_of(&v), "700", "{}", everything(&v));
}

/// As of before `b` was recorded the list is `a` alone: 200.
#[test]
fn the_list_as_of_an_earlier_time() {
    let h = home("calc-over-asof", true, "local/acct");
    assert_eq!(value_of(&h.calc(SUM, Some(BETWEEN))), "200");
}

/// A class WITHOUT `extent.objects_from` stays E_FORMULA_UNBOUNDED.
#[test]
fn a_class_without_a_list_stays_unbounded() {
    let h = home("calc-over-nolist", false, "local/acct");
    let v = h.calc(SUM, None);
    assert!(is_error(&v) && jcs(&v).contains("E_FORMULA_UNBOUNDED"), "{}", everything(&v));
}

/// Another host's class, fetched: `fc/total` = net * 2 over R1 and R2 (1 and 2): sum 6, count 2.
#[test]
fn another_hosts_class_is_fetched() {
    let up = common::upstream();
    let hh = common::HOST;
    let fc = format!("{hh}/shop/fc");
    let sig = r#"{"args": {"row": {"type": "string", "valid": false}}, "order": ["row"], "returns": {"type": "number", "unit": "1"}}"#;
    let line = format!(
        r#"{{"bound": "{}", "class": "{fc}", "descriptor": {{"keys": {{"row": {{"key_normalisation": "none", "type": "string"}}}}, "extent": {{"objects_from": ["net"]}}, "methods": {{"net": {{"stored": {sig}}}, "total": {{"formula": {}, "signature": {sig}}}}}, "order": ["row"], "steward": {{"namespace": "{hh}", "process": "https://{hh}/classes/change"}}}}}}"#,
        common::CLASSES_AT,
        q("this.net() * 2")
    );
    let cells: Vec<String> = [("R1", "1"), ("R2", "2")]
        .iter()
        .map(|(r, v)| {
            format!(
                r#"{{"cell": {{"fn": "{fc}/net", "args": {{"row": {{"type": "string", "value": "{r}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{}", "asof": "{}", "licence": "CC0-1.0", "summary": "A figure."}}"#,
                common::CLASSES_AT,
                common::CLASSES_AT
            )
        })
        .collect();
    let mut lines = vec![json::parse(line.as_bytes()).unwrap()];
    lines.extend(cells.iter().map(|c| json::parse(c.as_bytes()).unwrap()));
    up.publish_lines(&lines);
    let dir = TempDir::new("calc-over-foreign");
    let clock = ManualClock::new("2026-12-01T00:00:00.000000Z");
    let r = Arc::new(common::resolver_at(&dir, &up, &clock));
    let srv = McpServer::new(r.clone());
    let ask = |f: &str| tool(&srv, "calc", &format!(r#"{{"formula": {}, "asof": "{}"}}"#, q(f), common::ASOF));
    assert_eq!(value_of(&ask(&format!("sum({fc}/total(row: *))"))), "6");
    assert_eq!(value_of(&ask(&format!("count({fc}/total(row: *))"))), "2");
    // `define` of a formula over that class (its class and list are fetched too), then a get of its cell: 6
    let sig = json::parse(br#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#).unwrap();
    r.define_formula("local/ftot", &format!("sum({fc}/total(row: *))"), &sig).unwrap_or_else(|e| panic!("{e:?}"));
    // no asof: the home's own definition is bound from its clock (2026-12-01), later than `common::ASOF`
    let got = r.get("local/ftot()").unwrap();
    assert_eq!(got.status, 200, "{}", String::from_utf8_lossy(&got.body));
    let v = json::parse(&got.body).unwrap();
    assert_eq!(v.get("receipt").and_then(|x| x.get("value")).and_then(Value::as_str), Some("6"));
}
