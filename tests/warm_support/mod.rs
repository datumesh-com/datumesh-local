//! Shared by `warm_expander.rs` and `warm_run.rs` (included with `#[path]`): a home with the class `acct` (the "pack"), its cells,
//! and the `datumesh warm` command run through `datumesh_local::cli::run` (the entry point the other CLI tests use). Written from
//! BRIEF-warm-up-stage1.md (build, 25 Dec) before the source: every form the brief leaves open is marked OPEN in the test that
//! uses it. The class (key `account`): stored `opened`, `cat` (string), `flag` (boolean), `size` (number), `moves(account, day)`;
//! computed `balance(account, day)` (a chain by day: the day before plus that day's move), `divz(account, day)` (a division by
//! zero), `snap(account, day, stood)` (a second view argument); the function `local/fy(id)` records the days `given_by` reads.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::{Config, Resolver};

pub const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;
pub const ACCT: &str = "local.invalid/acct";
pub const T_PUB: &str = "2026-12-01T10:00:00.000000Z";

pub fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

fn sig_acct(returns: &str) -> String {
    format!(
        r#"{{"args": {{"account": {{"type": "string", "valid": false}}}}, "order": ["account"], "returns": {returns}}}"#
    )
}

fn sig_day(returns: &str) -> String {
    format!(
        r#"{{"args": {{"account": {{"type": "string", "valid": false}}, "day": {{"type": "date", "valid": false, "view": true}}}}, "order": ["account", "day"], "returns": {returns}}}"#
    )
}

fn sig_snap() -> String {
    r#"{"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false, "view": true}, "stood": {"type": "date", "valid": false, "view": true}}, "order": ["account", "day", "stood"], "returns": {"type": "number", "unit": "1"}}"#
        .to_string()
}

fn sig_scaled() -> String {
    r#"{"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false, "view": true}, "factor": {"type": "number", "unit": "1", "valid": false}, "offset": {"type": "number", "unit": "1", "valid": false}}, "order": ["account", "day", "factor", "offset"], "returns": {"type": "number", "unit": "1"}}"#
        .to_string()
}

/// `stood` is a view argument with a default: a far literal date (one name for the figure), or the asof (a new name every day).
/// A default of the asof needs a VALID-TIME date argument (core descriptor.rs: "default asof is on a valid-time date, instant,
/// year or month", E_CANON_TYPE otherwise), so there `"valid": true`; `view` is independent of `valid` (a separate mark, only
/// the value true). A literal default is a lexical value of the argument's type and needs neither.
fn sig_default(valid: bool, default: &str) -> String {
    format!(
        r#"{{"args": {{"account": {{"type": "string", "valid": false}}, "day": {{"type": "date", "valid": false, "view": true}}, "stood": {{"type": "date", "valid": {valid}, "view": true, "default": "{default}"}}}}, "order": ["account", "day", "stood"], "returns": {{"type": "number", "unit": "1"}}}}"#
    )
}

/// A small class of its own (`local/dflts`: key `account`), so that one bad method cannot stop the other cases: the chain
/// `balance`, and `dflt` (a literal default for `stood`) and `asofd` (a valid-time `stood` defaulting to the asof).
pub fn class_defaults_text() -> String {
    let formula = |src: &str, s: String| format!(r#"{{"formula": {}, "signature": {s}}}"#, q(src));
    let methods = [
        format!(r#""opened": {{"stored": {}}}"#, sig_acct(NUM)),
        format!(r#""moves": {{"stored": {}}}"#, sig_day(NUM)),
        format!(
            r#""balance": {}"#,
            formula(
                "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)",
                sig_day(NUM)
            )
        ),
        format!(r#""dflt": {}"#, formula("this.balance(day)", sig_default(false, "2099-12-31"))),
        format!(r#""asofd": {}"#, formula("this.balance(day)", sig_default(true, "asof"))),
    ]
    .join(", ");
    format!(
        r#"{{"keys": {{"account": {{"key_normalisation": "none", "type": "string"}}}}, "extent": {{"objects_from": ["opened"]}}, "methods": {{{methods}}}, "order": ["account"], "steward": {STEWARD}}}"#
    )
}

fn sig_span() -> String {
    r#"{"args": {"account": {"type": "string", "valid": false}, "from": {"type": "date", "valid": false}, "to": {"type": "date", "valid": false}}, "order": ["account", "from", "to"], "returns": {"type": "number", "unit": "1"}}"#
        .to_string()
}

const NUM: &str = r#"{"type": "number", "unit": "1"}"#;

pub fn class_text() -> String {
    class_text_with(false)
}

/// `class_text`, and with `range` also `highest(account, from, to)`: the greatest `balance` over the days of the range
/// (a figure over a range of days, each day's balance a finished figure of its own).
fn class_text_with(range: bool) -> String {
    let m = |name: &str, body: String| format!("\"{name}\": {body}");
    let stored = |s: String| format!(r#"{{"stored": {s}}}"#);
    let formula = |src: &str, s: String| format!(r#"{{"formula": {}, "signature": {s}}}"#, q(src));
    let mut methods = vec![
        m("opened", stored(sig_acct(NUM))),
        m("cat", stored(sig_acct(r#""string""#))),
        m("flag", stored(sig_acct(r#""boolean""#))),
        m("size", stored(sig_acct(NUM))),
        m("moves", stored(sig_day(NUM))),
        m(
            "balance",
            formula(
                "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)",
                sig_day(NUM),
            ),
        ),
        m("divz", formula("this.moves(day) / (this.moves(day) - this.moves(day))", sig_day(NUM))),
        m("snap", formula("this.balance(day)", sig_snap())),
        m("scaled", formula("this.balance(day) * factor + offset", sig_scaled())),
        m("span", formula("this.balance(to) - this.balance(from)", sig_span())),
    ];
    if range {
        let src = "max(local.invalid/acct/balance(account: account, day: [from .. to]))";
        methods.push(m("highest", formula(src, sig_span())));
    }
    let methods = methods.join(", ");
    format!(
        r#"{{"keys": {{"account": {{"key_normalisation": "none", "type": "string"}}}}, "extent": {{"objects_from": ["opened"]}}, "methods": {{{methods}}}, "order": ["account"], "steward": {STEWARD}}}"#
    )
}

pub fn cell(function: &str, args: &[(&str, &str, &str)], vtype: &str, value: &str, licence: &str) -> String {
    // an argument's value: a string is written escaped (a key encoding holds quotes), a boolean as JSON true or false
    let a: Vec<String> = args
        .iter()
        .map(|(k, t, v)| {
            let value = if *t == "boolean" { v.to_string() } else { q(v) };
            format!(r#""{k}": {{"type": "{t}", "value": {value}}}"#)
        })
        .collect();
    let v = if vtype == "boolean" { value.to_string() } else { q(value) };
    format!(
        r#"{{"cell": {{"fn": "{function}", "args": {{{}}}}}, "value": {{"type": "{vtype}", "value": {v}}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "{licence}", "summary": "A figure."}}"#,
        a.join(", ")
    )
}

pub struct Home {
    pub dir: TempDir,
    pub path: PathBuf,
    pub tmp: TempDir,
}

/// A home with the class `acct`, the function `local/fy`, and the accounts `(name, cat, flag, size)`; `moves` for the days
/// 2026-01-01 .. for `n_days` days, each account's move on day `i` (0-based) being `i % 7 + 1` (times 2 for the second account).
pub fn home(label: &str, accounts: &[(&str, &str, bool, i64)], n_days: usize) -> Home {
    home_inner(label, accounts, n_days, false, false)
}

/// As `home`, with the method `highest(account, from, to)` besides the others of `local/acct` (see `class_text_with`).
pub fn home_with_range(label: &str, accounts: &[(&str, &str, bool, i64)], n_days: usize) -> Home {
    home_inner(label, accounts, n_days, false, true)
}

/// As `home`, with the class `local/dflts` (and, for each account, its `opened` and `moves` cells) besides `local/acct`.
pub fn home_with_defaults(label: &str, accounts: &[(&str, &str, bool, i64)], n_days: usize) -> Home {
    home_inner(label, accounts, n_days, true, false)
}

fn home_inner(label: &str, accounts: &[(&str, &str, bool, i64)], n_days: usize, defaults: bool, range: bool) -> Home {
    let dir = TempDir::new(label);
    let path = crate::files_host::publisher_home(dir.path());
    let mut c = Config::in_dir(&path).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_class("local/acct", class_text_with(range).as_bytes()).unwrap_or_else(|e| panic!("define acct: {e:?}"));
    if defaults {
        r.define_class("local/dflts", class_defaults_text().as_bytes())
            .unwrap_or_else(|e| panic!("define dflts: {e:?}"));
    }
    let fy_sig =
        json::parse(br#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": "date"}"#)
            .unwrap();
    r.define_stored("local/fy", &fy_sig).unwrap();
    let begin_sig = json::parse(br#"{"args": {}, "order": [], "returns": "date"}"#).unwrap();
    r.define_stored("local/begin", &begin_sig).unwrap();
    let tmp = TempDir::new(&format!("{label}-rows"));
    let mut lines = vec![
        cell("local/begin", &[], "date", "2024-12-01", "CC0-1.0"),
        cell("local/fy", &[("id", "string", "1")], "date", "2024-06-30", "CC0-1.0"),
        cell("local/fy", &[("id", "string", "2")], "date", "2025-06-30", "CC0-1.0"),
        cell("local/fy", &[("id", "string", "3")], "date", "2023-06-30", "CC0-1.0"),
    ];
    for (k, (name, cat, flag, size)) in accounts.iter().enumerate() {
        let f = |m: &str| format!("local/acct/{m}");
        lines.push(cell(&f("opened"), &[("account", "string", name)], "number", "1", "CC0-1.0"));
        lines.push(cell(&f("cat"), &[("account", "string", name)], "string", cat, "CC0-1.0"));
        lines.push(cell(
            &f("flag"),
            &[("account", "string", name)],
            "boolean",
            if *flag { "true" } else { "false" },
            "CC0-1.0",
        ));
        if defaults {
            let g = |m: &str| format!("local/dflts/{m}");
            lines.push(cell(&g("opened"), &[("account", "string", name)], "number", "1", "CC0-1.0"));
            for i in 0..n_days {
                let v = (i as i64 % 7 + 1) * (k as i64 + 1);
                lines.push(cell(
                    &g("moves"),
                    &[("account", "string", name), ("day", "date", &day_n(i))],
                    "number",
                    &v.to_string(),
                    "CC0-1.0",
                ));
            }
        }
        if *size > 0 {
            lines.push(cell(&f("size"), &[("account", "string", name)], "number", &size.to_string(), "CC0-1.0"));
        }
        for i in 0..n_days {
            let day = day_n(i);
            let v = (i as i64 % 7 + 1) * (k as i64 + 1);
            lines.push(cell(
                &f("moves"),
                &[("account", "string", name), ("day", "date", &day)],
                "number",
                &v.to_string(),
                "CC0-1.0",
            ));
        }
    }
    clock.set(T_PUB);
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap_or_else(|e| panic!("rows: {e:?}"));
    drop(r);
    Home { dir, path, tmp }
}

/// The day `2026-01-01 + i` (a plain calendar count for the first 400 days).
pub fn day_n(i: usize) -> String {
    let mut y = 2026;
    let mut d = i;
    loop {
        let len = if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 366 } else { 365 };
        if d < len {
            break;
        }
        d -= len;
        y += 1;
    }
    let ml = |m: usize| match m {
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let mut m = 1;
    while d >= ml(m) {
        d -= ml(m);
        m += 1;
    }
    format!("{y:04}-{m:02}-{:02}", d + 1)
}

impl Home {
    /// Write `file` (a JSON text) and run `datumesh warm <file> --day <day> <extra...>`: (exit code, stdout, stderr).
    pub fn warm(&self, file: &str, day: &str, extra: &[&str]) -> (i32, String, String) {
        self.warm_with(true, file, day, extra)
    }

    /// The same without `--offline`: for a case that must fetch from a peer (case 19; the home's config.json does not say
    /// offline: it is the default, false, and the builder's offline flag is in memory only).
    pub fn warm_online(&self, file: &str, day: &str, extra: &[&str]) -> (i32, String, String) {
        self.warm_with(false, file, day, extra)
    }

    fn warm_with(&self, offline: bool, file: &str, day: &str, extra: &[&str]) -> (i32, String, String) {
        let p = self.tmp.path().join("warm_up.json");
        std::fs::write(&p, file).unwrap();
        let mut all = vec!["--home".to_string(), self.path.to_string_lossy().into_owned()];
        if offline {
            all.push("--offline".to_string());
        }
        all.push("warm".to_string());
        all.push(p.to_string_lossy().into_owned());
        if !day.is_empty() {
            all.push("--day".to_string());
            all.push(day.to_string());
        }
        all.extend(extra.iter().map(|a| a.to_string()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = datumesh_local::cli::run(&all, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    /// `--dry-run`: the exit code and the last line of standard output as JSON.
    pub fn list(&self, file: &str, day: &str, extra: &[&str]) -> (i32, Value, String) {
        let mut e = vec!["--dry-run"];
        e.extend(extra);
        let (code, out, err) = self.warm(file, day, &e);
        let last = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("null");
        (code, json::parse(last.as_bytes()).unwrap_or(Value::Null), err)
    }

    /// The configuration member `fuel` (a whole number of steps, for tests only; OPEN: written to config.json).
    pub fn set_fuel(&self, steps: u64) {
        let p = self.path.join("config.json");
        let mut v = read_config(&p);
        if let Value::Object(m) = &mut v {
            m.retain(|(k, _)| k != "fuel");
            m.push(("fuel".to_string(), json::parse(steps.to_string().as_bytes()).unwrap()));
        }
        std::fs::write(&p, v.to_jcs()).unwrap();
    }

    /// `datumesh get <request>` on this home: the receipt's value, or None for an error.
    pub fn get_value(&self, request: &str) -> Option<String> {
        let mut all = vec![
            "--home".to_string(),
            self.path.to_string_lossy().into_owned(),
            "--offline".to_string(),
            "get".to_string(),
            request.to_string(),
        ];
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = datumesh_local::cli::run(&all.split_off(0), &mut out, &mut err);
        if code != 0 {
            return None;
        }
        let v = json::parse(String::from_utf8(out).unwrap().trim_end().as_bytes()).ok()?;
        v.get("receipt").and_then(|r| r.get("value")).and_then(Value::as_str).map(str::to_string)
    }
}

/// The home's config.json: its first lines are `//` comments (the config reader accepts them), which `json::parse` does not.
/// They are dropped; the file is written back without them (the config reader accepts that).
pub fn read_config(p: &Path) -> Value {
    let text = String::from_utf8(std::fs::read(p).unwrap()).unwrap();
    let kept: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
    json::parse(kept.join("\n").as_bytes()).unwrap_or_else(|e| panic!("config.json: {e:?}"))
}

pub fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(o) => {
            o.as_number_text().map(str::to_string).unwrap_or_else(|| String::from_utf8_lossy(&o.to_jcs()).into_owned())
        }
        None => String::new(),
    }
}

pub fn array(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    }
}

/// The `figures` entries of a `--dry-run` answer. OPEN: the top-level member is assumed to be `figures` (the export's form).
pub fn entries(list: &Value) -> Vec<Value> {
    array(list.get("figures"))
}

pub fn entry<'a>(es: &'a [Value], name: &str) -> &'a Value {
    es.iter().find(|e| text_of(e.get("name")) == name).unwrap_or_else(|| panic!("no entry {name} in the list"))
}

pub fn strings(v: Option<&Value>) -> Vec<String> {
    array(v).iter().map(|x| text_of(Some(x))).collect()
}

/// The `warm` object on the last line of standard output of a run.
pub fn end_line(out: &str) -> Value {
    let last = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("null");
    json::parse(last.as_bytes()).unwrap_or(Value::Null)
}

pub fn num(v: &Value, k: &str) -> i64 {
    v.get("warm").and_then(|w| w.get(k)).and_then(Value::as_number_text).and_then(|t| t.parse().ok()).unwrap_or(-1)
}

pub fn is_dir(p: &Path) -> bool {
    p.is_dir()
}

pub fn _unused(_: Arc<()>) {}
