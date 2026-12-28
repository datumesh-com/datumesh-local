//! Shared by the tests `checks_*.rs` (included with `#[path]`): the books whose figures have checks, the command in process, and what a
//! person and a tool are told (SPEC 16.10; provisional; BRIEF-checks.md).
//!
//! The class `ledger` (key `account`) over the four days of [`DAYS`]: recorded `row(day, n)`, `bank(day)` and `noted(day)`;
//! `movement(day)` = the sum of the day's rows, `balance()` = the sum of the movements, `turnover()` = the sum of the rows read
//! directly; `bank_agrees(day)`, the check of `movement`: `agreed` when it is the bank's, `explained` when `noted` is exactly the
//! difference, else `not_agreed`, and no value without a statement. The class `vat` (key `company`): recorded `sale(quarter, n)` and
//! `filed(quarter)`, `box(quarter)` = the sales, checked by `as_filed(quarter)`. The class `tax_ledger`, built on `ledger`: the
//! movement and the recorded `correction(day)`. `year(account)` = the balance and the box of the first quarter.
//!
//! | account | movement, by the day | bank | noted | its days say |
//! |---|---|---|---|---|
//! | 1200 | 100, 250, 1200, 7 | 100, 200, 1250, none | 50 on the second | agreed, explained, not agreed, not checked |
//! | 1000 | 10, 20, 0, 0 | the same | | all agreed |
//! | 2000 | 15, 0, 0, 0 | 10, 0, 0, 0 | 5 on the first | explained, and three agreed |
//! | 3000 | 8, 0, 0, 0 | none | | not checked, all four |
//!
//! What a person reads of each is [`Said::exact`], word for word as the last section of the brief has it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use datumesh_core::json::{self, Value};
use datumesh_local::{Config, Resolver};

use crate::common::{jsonl, TempDir};
use crate::files_host::{dm, publisher_home};

pub const DAYS: [&str; 4] = ["2026-03-01", "2026-03-02", "2026-03-03", "2026-03-04"];
pub const NS: &str = "local.invalid";

const STR: &str = r#"{"type": "string", "valid": false}"#;
const NUM: &str = r#"{"type": "number", "unit": "1"}"#;
const N: &str = r#"{"type": "number", "unit": "1", "valid": false}"#;
const AGREES: &str = r#"if this.movement(day) = this.bank(day) then "agreed" else if otherwise(sum(this.noted(day: [day..day])), 0) = this.movement(day) - this.bank(day) then "explained" else "not_agreed""#;

pub fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

pub fn jcs(v: &Value) -> String {
    String::from_utf8(v.to_jcs()).unwrap()
}

pub fn parse(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap_or_else(|e| panic!("{e:?}: {t}"))
}

// ---- the classes ------------------------------------------------------------------------------------------------------------

fn sig(args: &[(&str, &str)], returns: &str) -> String {
    let list: Vec<String> = args.iter().map(|(k, t)| format!("{}: {t}", q(k))).collect();
    let order: Vec<String> = args.iter().map(|(k, _)| q(k)).collect();
    format!(r#"{{"args": {{{}}}, "order": [{}], "returns": {returns}}}"#, list.join(", "), order.join(", "))
}

fn day() -> String {
    format!(r#"{{"extent": {{"hi": "{}", "lo": "{}"}}, "type": "date", "valid": false}}"#, DAYS[3], DAYS[0])
}

pub fn account_sig() -> String {
    sig(&[("account", STR)], NUM)
}

fn day_sig(returns: &str) -> String {
    sig(&[("account", STR), ("day", &day())], returns)
}

fn quarter_sig(returns: &str) -> String {
    sig(&[("company", STR), ("quarter", N)], returns)
}

fn stored(m: &str, sig: String) -> String {
    format!(r#"{}: {{"stored": {sig}}}"#, q(m))
}

fn formula(m: &str, source: &str, sig: String) -> String {
    format!(r#"{}: {{"formula": {}, "signature": {sig}}}"#, q(m), q(source))
}

/// A class as its author writes it. `more`: the members after `methods`, each with a comma before it.
fn class(ns: &str, key: Option<&str>, methods: &[String], more: &str) -> String {
    let host = ns.split('/').next().unwrap();
    let (keys, order) = match key {
        Some(k) => (format!(r#"{}: {{"key_normalisation": "none", "type": "string"}}"#, q(k)), q(k)),
        None => (String::new(), String::new()),
    };
    format!(
        r#"{{"keys": {{{keys}}}, "order": [{order}], "steward": {{"namespace": "{host}", "process": "https://{host}/classes/change"}}, "methods": {{{}}}{more}}}"#,
        methods.join(", ")
    )
}

pub fn ledger(ns: &str, checked: bool) -> String {
    let methods = [
        stored("row", sig(&[("account", STR), ("day", &day()), ("n", N)], NUM)),
        stored("bank", day_sig(NUM)),
        stored("noted", day_sig(NUM)),
        formula("movement", "sum(this.row(day: day, n: *))", day_sig(NUM)),
        formula("balance", "sum(this.movement(day: *))", account_sig()),
        formula("turnover", "sum(this.row(day: *, n: *))", account_sig()),
        formula("bank_agrees", AGREES, day_sig(r#""string""#)),
    ];
    let by = if checked { r#", "checked_by": {"movement": ["bank_agrees"]}"# } else { "" };
    class(ns, Some("account"), &methods, by)
}

pub fn vat(ns: &str, checked: bool) -> String {
    let as_filed = r#"if this.box(quarter) = this.filed(quarter) then "agreed" else "not_agreed""#;
    let methods = [
        stored("sale", sig(&[("company", STR), ("quarter", N), ("n", N)], NUM)),
        stored("filed", quarter_sig(NUM)),
        formula("box", "sum(this.sale(quarter: quarter, n: *))", quarter_sig(NUM)),
        formula("as_filed", as_filed, quarter_sig(r#""string""#)),
    ];
    let by = if checked { r#", "checked_by": {"box": ["as_filed"]}"# } else { "" };
    class(ns, Some("company"), &methods, by)
}

/// `tax_ledger`, over the class with this name or hash.
pub fn tax_ledger(ns: &str, parent: &str) -> String {
    let source = "super.movement(day) + sum(this.correction(day: [day..day]))";
    let methods = [stored("correction", day_sig(NUM)), formula("movement", source, day_sig(NUM))];
    class(ns, None, &methods, &format!(r#", "parent": {}"#, q(parent)))
}

pub fn year(ns: &str) -> String {
    format!("{ns}/ledger/balance(account: account) + {ns}/vat/box(company: account, quarter: 1)")
}

/// `upto(account, day)` = the movements up to the day: the days of its list lie on one another's ways.
pub const UPTO: &str = "sum(local.invalid/ledger/movement(account: account, day: [2026-03-01..day]))";

pub fn upto_sig() -> String {
    day_sig(NUM)
}

/// Lists of the home, and what the checks of all their members say together, each check once.
pub fn lists() -> [(String, Said); 4] {
    let list = |f: &str, account: &str| format!(r#"{NS}/{f}(account: "{account}", day: *)"#);
    [
        (list("ledger/movement", "1200"), of_1200(NS)),
        (list("ledger/movement", "1000"), agreed(4)),
        (list("upto", "1200"), of_1200(NS)),
        (list("ledger/bank", "1200"), none()),
    ]
}

// ---- the cells --------------------------------------------------------------------------------------------------------------------

fn line(f: &str, args: &[(&str, &str, &str)], outcome: &str) -> String {
    let a: Vec<String> =
        args.iter().map(|(k, t, v)| format!(r#""{k}": {{"type": "{t}", "value": {}}}"#, q(v))).collect();
    format!(
        r#"{{"cell": {{"fn": "{f}", "args": {{{}}}}}, {outcome}, "licence": "CC0-1.0", "summary": "Synthetic test data."}}"#,
        a.join(", ")
    )
}

/// The value `v`, or a withdrawal.
fn outcome(v: Option<i64>) -> String {
    match v {
        Some(v) => format!(r#""value": {{"type": "number", "value": "{v}"}}"#),
        None => r#""withdrawn": "Recorded in error.""#.to_string(),
    }
}

/// The row `n` of an account's day (the number of the day in [`DAYS`]).
pub fn row(ns: &str, account: &str, day: usize, n: usize, v: Option<i64>) -> String {
    let n = n.to_string();
    let args = [("account", "string", account), ("day", "date", DAYS[day]), ("n", "number", n.as_str())];
    line(&format!("{ns}/ledger/row"), &args, &outcome(v))
}

/// `ledger/bank`, `ledger/noted` or `tax_ledger/correction` of an account's day.
pub fn of_day(ns: &str, f: &str, account: &str, day: usize, v: Option<i64>) -> String {
    line(&format!("{ns}/{f}"), &[("account", "string", account), ("day", "date", DAYS[day])], &outcome(v))
}

pub fn bank(ns: &str, account: &str, day: usize, v: i64) -> String {
    of_day(ns, "ledger/bank", account, day, Some(v))
}

pub fn noted(ns: &str, account: &str, day: usize, v: i64) -> String {
    of_day(ns, "ledger/noted", account, day, Some(v))
}

fn sale(ns: &str, company: &str, quarter: &str, n: &str, v: i64) -> String {
    let args = [("company", "string", company), ("quarter", "number", quarter), ("n", "number", n)];
    line(&format!("{ns}/vat/sale"), &args, &outcome(Some(v)))
}

pub fn filed(ns: &str, company: &str, quarter: &str, v: i64) -> String {
    let args = [("company", "string", company), ("quarter", "number", quarter)];
    line(&format!("{ns}/vat/filed"), &args, &outcome(Some(v)))
}

pub fn cells(ns: &str) -> Vec<String> {
    let mut v = vec![
        row(ns, "1200", 0, 1, Some(60)),
        row(ns, "1200", 0, 2, Some(40)),
        row(ns, "1200", 1, 1, Some(250)),
        row(ns, "1200", 2, 1, Some(1200)),
        row(ns, "1200", 3, 1, Some(7)),
        bank(ns, "1200", 0, 100),
        bank(ns, "1200", 1, 200),
        bank(ns, "1200", 2, 1250),
        noted(ns, "1200", 1, 50),
        row(ns, "1000", 0, 1, Some(10)),
        row(ns, "1000", 1, 1, Some(20)),
        row(ns, "2000", 0, 1, Some(15)),
        noted(ns, "2000", 0, 5),
        row(ns, "3000", 0, 1, Some(8)),
        sale(ns, "1200", "1", "1", 42),
        filed(ns, "1200", "1", 42),
        sale(ns, "1000", "1", "1", 5),
        filed(ns, "1000", "1", 5),
    ];
    for (d, (one, two)) in [(10, 10), (20, 0), (0, 0), (0, 0)].into_iter().enumerate() {
        v.push(bank(ns, "1000", d, one));
        v.push(bank(ns, "2000", d, two));
    }
    v
}

// ---- a home ---------------------------------------------------------------------------------------------------------------------------

/// The classes and figures of the books under `ns`, the resolver's own host.
pub fn define(r: &Resolver, ns: &str, checked: bool) {
    for (name, text) in [
        ("ledger", ledger(ns, checked)),
        ("vat", vat(ns, checked)),
        ("tax_ledger", tax_ledger(ns, &format!("{ns}/ledger"))),
    ] {
        r.define_class(&format!("{ns}/{name}"), text.as_bytes()).unwrap_or_else(|e| panic!("define {name}: {e:?}"));
    }
    r.define_formula(&format!("{ns}/year"), &year(ns), &parse(&account_sig()))
        .unwrap_or_else(|e| panic!("year: {e:?}"));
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

impl Home {
    /// The classes and figures and no cell.
    pub fn empty(label: &str, checked: bool) -> Home {
        let dir = TempDir::new(label);
        let path = publisher_home(dir.path());
        define(&open(&path), NS, checked);
        Home { dir, path, runs: std::cell::Cell::new(0) }
    }

    pub fn new(label: &str) -> Home {
        let h = Home::empty(label, true);
        h.publish(&cells(NS));
        h
    }

    /// `datumesh --offline <args>`.
    pub fn run(&self, args: &[&str]) -> (i32, String, String) {
        let mut all = vec!["--offline"];
        all.extend_from_slice(args);
        dm(&self.path, &all)
    }

    pub fn ok(&self, args: &[&str]) -> (String, String) {
        let (code, out, err) = self.run(args);
        assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
        (out, err)
    }

    /// `datumesh publish <file>`, at the time it is.
    pub fn publish(&self, lines: &[String]) {
        self.runs.set(self.runs.get() + 1);
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let file = jsonl(&self.dir, &format!("cells-{}.jsonl", self.runs.get()), &refs);
        self.ok(&["publish", &file.to_string_lossy()]);
    }

    /// `get --checks`: the figure is `value`, and what is told is `said`.
    pub fn says(&self, call: &str, value: &str, said: &Said, what: &str) {
        let (out, err) = self.ok(&["get", "--checks", call]);
        assert_eq!(value_of(&asked(&out)), value, "{what}: {call}: {out}");
        said.is_member(beside(&parse(out.trim_end()), what), what);
        said.told(&words(&out, &err), &format!("{what}: {call}"));
    }
}

/// The envelope in the line of `get --checks`, `{"checks": ..., "envelope": ...}`, as it is written there. The first member is not there
/// for an answer without a value, and where the checks are not known.
pub fn asked(out: &str) -> String {
    let line = out.lines().next().unwrap_or_else(|| panic!("nothing on standard output"));
    let v = parse(line);
    let envelope = jcs(v.get("envelope").unwrap_or_else(|| panic!("no envelope: {line}")));
    let checks = v.get("checks").map(|c| format!(r#""checks":{},"#, jcs(c))).unwrap_or_default();
    assert_eq!(line, format!(r#"{{{checks}"envelope":{envelope}}}"#), "the two members and no other");
    envelope
}

/// The value of the envelope at the head of a `get`'s output.
pub fn value_of(out: &str) -> String {
    let v = parse(out.lines().next().unwrap_or_else(|| panic!("nothing on standard output")));
    let value = v.get("receipt").and_then(|r| r.get("value")).and_then(Value::as_str);
    value.unwrap_or_else(|| panic!("no value: {out}")).to_string()
}

/// `<ns>/<f>(account: "<account>")`.
pub fn of(ns: &str, f: &str, account: &str) -> String {
    format!(r#"{ns}/{f}(account: "{account}")"#)
}

pub fn day_call(ns: &str, f: &str, account: &str, day: usize) -> String {
    format!(r#"{ns}/{f}(account: "{account}", day: {})"#, DAYS[day])
}

// ---- what is told ------------------------------------------------------------------------------------------------------------------------

/// How the line about the checks may begin: a line that does not is about something else.
const HEADS: [&str; 6] =
    ["Not agreed: ", "Checked: ", "No check on its way", "Not checked: ", "Explained: ", "Its checks are not known"];
/// The line where a mesh gave the figure and does not say its checks.
pub const NOT_KNOWN: &str = "Its checks are not known: the mesh that answered does not say.";
const CALL: &str = "  not agreed: ";

/// The lines about checks in both streams, in the order they were written.
pub fn words(out: &str, err: &str) -> Vec<String> {
    let about = |l: &&str| HEADS.iter().any(|h| l.starts_with(h)) || l.starts_with(CALL);
    out.lines().chain(err.lines()).filter(about).map(str::to_string).collect()
}

/// Nothing about checks in either stream, in any member.
pub fn silent(out: &str, err: &str, what: &str) {
    assert!(words(out, err).is_empty(), "{what}: nothing was asked:\n{out}\n{err}");
    assert!(!out.contains("\"checks\"") && !err.contains("not looked at"), "{what}: nothing was asked:\n{out}\n{err}");
}

/// What the checks on a figure's way say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub agreed: usize,
    pub explained: usize,
    pub not_agreed: usize,
    pub not_checked: usize,
    /// The checks that do not agree, ascending, all of them.
    pub calls: Vec<String>,
}

pub fn said(counts: [usize; 4], calls: &[String]) -> Said {
    let [agreed, explained, not_agreed, not_checked] = counts;
    assert_eq!(calls.len(), not_agreed, "the test's own numbers");
    Said { agreed, explained, not_agreed, not_checked, calls: calls.to_vec() }
}

impl Said {
    pub fn total(&self) -> usize {
        self.agreed + self.explained + self.not_agreed + self.not_checked
    }

    pub fn status(&self) -> &'static str {
        if self.not_agreed > 0 {
            "not_agreed"
        } else if self.not_checked > 0 {
            "not_checked"
        } else if self.explained > 0 {
            "explained"
        } else if self.agreed > 0 {
            "agreed"
        } else {
            "no_check"
        }
    }

    /// The lines, word for word: the worst word with its count and the total, then the parts between it and `agreed`.
    pub fn exact(&self) -> Vec<String> {
        let total = self.total();
        let (not_checked, explained) = ((self.not_checked, "not checked"), (self.explained, "explained"));
        let (mut head, parts) = match self.status() {
            "not_agreed" => (format!("Not agreed: {} of {total}.", self.not_agreed), vec![not_checked, explained]),
            "not_checked" => (format!("Not checked: {} of {total}.", self.not_checked), vec![explained]),
            "explained" => (format!("Explained: {} of {total}.", self.explained), Vec::new()),
            "agreed" => (format!("Checked: {total} agreed."), Vec::new()),
            _ => ("No check on its way.".to_string(), Vec::new()),
        };
        let more: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, word)| format!("{n} {word}")).collect();
        if !more.is_empty() {
            head.push_str(&format!(" {}.", more.join(", ")));
        }
        let mut lines = vec![head];
        lines.extend(self.calls.iter().take(10).map(|c| format!("{CALL}{c}")));
        lines
    }

    /// `got`, the lines about the checks, says this, and nothing else.
    pub fn told(&self, got: &[String], what: &str) {
        assert_eq!(got, self.exact(), "{what}");
    }

    /// The member `checks` of a tool's structured content, exactly.
    pub fn is_member(&self, checks: &Value, what: &str) {
        let n = |k: &str| checks.get(k).and_then(Value::as_number_text).unwrap_or("none").to_string();
        let got = [n("agreed"), n("explained"), n("not_agreed"), n("not_checked")];
        let want = [self.agreed, self.explained, self.not_agreed, self.not_checked].map(|n| n.to_string());
        assert_eq!(got, want, "{what}: agreed, explained, not agreed, not checked: {}", jcs(checks));
        assert_eq!(checks.get("status").and_then(Value::as_str), Some(self.status()), "{what}: {}", jcs(checks));
        let first: Vec<String> = match checks.get("first_not_agreed") {
            Some(Value::Array(a)) => a.iter().map(|c| c.as_str().unwrap().to_string()).collect(),
            _ => Vec::new(),
        };
        assert_eq!(first, self.calls.iter().take(10).cloned().collect::<Vec<_>>(), "{what}: {}", jcs(checks));
        assert!(checks.get("unfinished").is_none(), "{what}: {}", jcs(checks));
    }

    /// The text of a tool's answer says it, in the same words, wherever they stand in the text, and nothing else of the kind.
    pub fn in_text(&self, text: &str, what: &str) {
        let want = self.exact();
        for line in &want {
            assert!(text.contains(line.trim_start()), "{what}: {line:?} in {text}");
        }
        for head in HEADS {
            assert!(want[0].starts_with(head) || !text.contains(head), "{what}: {head:?} besides: {text}");
        }
    }
}

/// Every member `checks` in the value, wherever it stands, in order.
pub fn members(v: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match (k.as_str(), x) {
                    ("checks", Value::Object(_)) => out.push(x),
                    _ => out.extend(members(x)),
                }
            }
        }
        Value::Array(a) => out.extend(a.iter().flat_map(members)),
        _ => {}
    }
    out
}

/// The member `checks` of one figure's answer: beside what the answer has (the envelope, the scenario, a calculation's or a list's own
/// members), and in none of them.
pub fn beside<'a>(answer: &'a Value, what: &str) -> &'a Value {
    let checks = answer.get("checks").unwrap_or_else(|| panic!("{what}: no checks beside: {}", jcs(answer)));
    assert_eq!(members(answer).len(), 1, "{what}: once, and nowhere inside: {}", jcs(answer));
    checks
}

/// The JSON object without its members of these names, as text.
pub fn less(v: &Value, names: &[&str]) -> String {
    let Value::Object(m) = v else { panic!("an object: {}", jcs(v)) };
    jcs(&Value::Object(m.iter().filter(|(k, _)| !names.contains(&k.as_str())).cloned().collect()))
}

pub fn of_1200(ns: &str) -> Said {
    said([1, 1, 1, 1], &[day_call(ns, "ledger/bank_agrees", "1200", 2)])
}

pub fn agreed(n: usize) -> Said {
    said([n, 0, 0, 0], &[])
}

pub fn none() -> Said {
    Said::default()
}
