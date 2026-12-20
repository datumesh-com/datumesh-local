//! The table loader and "load everything and keep" (CONTRACT-table-import.md T1 to T6, T9). A table is a source with a
//! description (the mapping file, or the same members given by flags, the flags winning). `TableLoader` describes it
//! and loads its rows as lean cells; `Keeper`, the sink of a run, keeps them: to `--out` (publish lines), to the local
//! mesh (`--publish`, `Resolver::publish_cells`) or to a folder (`--to-folder`, `files::publish_to_folder`).

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use datumesh_core::json::{self, Value};
use datumesh_core::lexical;
use datumesh_engine::Clock;

use crate::config::Config;
use crate::loader::driver::{self, Driver, FileKind, Raw, Unavailable};
use crate::loader::{CellSink, Flow, LeanCell, Loaded, Loader, RowError, SourceBudget, SourceError};
use crate::Resolver;

/// The rows a run reads when no `--limit` is given (T3, "Bounds").
pub(crate) const DEFAULT_MAX_ROWS: u64 = 1_000_000;
/// The rows of a dry run (T1).
const DRY_ROWS: u64 = 100;
/// The bad rows listed before the command stops (T3, T9.5).
const MAX_LISTED: u64 = 10;
/// The normalised values named on stderr before "... and n more".
const MAX_NAMED: usize = 5;
/// The run's instant, where no `--asof` and no `--bound` says it: a placeholder in the lines, filled in with the clock
/// just before they are kept, so that a binding starts no earlier than the clock that publishes it (rule A). Its JSON
/// form cannot occur in data: a NUL is written `\u0000` (RFC 8785).
const STAMP: &str = "\u{0}datumesh-now\u{0}";
const STAMP_JCS: &[u8] = br"\u0000datumesh-now\u0000";

/// What a row needs in memory while `--publish` or `--to-folder` publishes the whole lines file in one call: measured
/// about 7.7 KB (2.3 GiB at 300,000 rows), 8 KiB with a margin.
const BYTES_A_ROW: u64 = 8 * 1024;

/// The usage text of `import-table --help` (stdout, exit 0): every flag of T1, T2b and T2c.
pub(crate) const IMPORT_USAGE: &str =
    "usage: datumesh import-table <source> [--query <SELECT>] [--password-file <file>]
                      --licence <id> --summary <text>
                      (--own | --relayed-from <name> <url> --retrieved <instant|date|now>)
                      [--map <mapping.json>] [--function <name>] [--key <arg>=<column>[:<type>]]...
                      [--value <column>[:<type>]] [--unit <unit>]
                      [--attribution <text>] [--description <text>] [--label <text>]
                      [--asof <column|instant>] [--bound <instant>]
                      [--out <file.jsonl> | --publish | --to-folder <dir> [--signing-key <file>]]
                      [--where <filter>] [--limit <n>] [--skip-bad] [--allow-chunks] [--dry-run]
  <source>: a .csv, .tsv or .jsonl file; sqlite:<path> or postgres://... with --query (a read-only SELECT).
  --licence and --summary are required, from the flags or from a --map mapping file (its \"licence\" and \"summary\").
  --value <column>:string imports a text column (the return is the type name); with no :<type> and no --unit, a
  column whose values are not all numbers is taken as text and said on stderr (a numeric column still needs --unit).
  --key <arg>=<column>: with no :<type> the type is inferred (month, date, year, integer, else string) and said on stderr.
  --own: the data is the publisher's own. --relayed-from <name> <url>: it was taken from another body (its DNS name
  and the https:// address); exactly one of --own and --relayed-from is required. The name is the DNS name of the body
  that publishes the data, not the site that hosts the file: data in a GitHub repository is named after its owner, as in
  --relayed-from tidewater-survey.example https://forge.example/tidewater/harbour-levels
  --retrieved (required with --relayed-from): when the data was fetched from the source: an instant (2025-03-14T09:30:00Z),
  a date (2025-03-14, written as midnight UTC) or now (the time of this run). It is written on every cell's source.
  --attribution <text>: the credit the licence asks for; the summary becomes \"<summary> Attribution: <text>\" (or
  \"Attribution: <text>\" when there is no --summary).
  --allow-chunks  Publish the table 1,000 rows at a time, so memory stays small. If the load fails part way, the rows already published stay; run the same command again to finish.
  --out writes publish lines; --publish writes to the local mesh; --to-folder writes a folder for the host of the function's namespace.
";

/// A usage error (exit 2, its first line is the message) or a refusal (exit 1, nothing written).
#[derive(Debug)]
pub(crate) enum ImportError {
    Usage(String),
    Refused(String),
}

type Res<T> = Result<T, ImportError>;

fn usage<T>(m: impl AsRef<str>) -> Res<T> {
    Err(ImportError::Usage(format!("import-table: {}", m.as_ref())))
}

fn refused<T>(m: impl AsRef<str>) -> Res<T> {
    Err(ImportError::Refused(format!("import-table: {}", m.as_ref())))
}

fn io_refused(e: std::io::Error) -> ImportError {
    ImportError::Refused(format!("import-table: {e}"))
}

fn s(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn jcs(v: &Value) -> String {
    String::from_utf8_lossy(&v.to_jcs()).into_owned()
}

// ---------------------------------------------------------------------------------------------------------------------
// Flags (T1, T2b, T2c)

/// The flags of the command, as given.
#[derive(Default)]
pub(crate) struct Args {
    source: Option<String>,
    query: Option<String>,
    password_file: Option<String>,
    own: bool,
    relayed: Option<(String, String)>,
    retrieved: Option<String>,
    map: Option<String>,
    function: Option<String>,
    keys: Vec<String>,
    value: Option<String>,
    unit: Option<String>,
    licence: Option<String>,
    summary: Option<String>,
    attribution: Option<String>,
    description: Option<String>,
    label: Option<String>,
    asof: Option<String>,
    bound: Option<String>,
    out: Option<String>,
    publish: bool,
    to_folder: Option<String>,
    signing_key: Option<String>,
    where_: Option<String>,
    limit: Option<u64>,
    skip_bad: bool,
    allow_chunks: bool,
    dry_run: bool,
}

/// The valued flags that set one string.
fn slot<'a>(a: &'a mut Args, flag: &str) -> Option<&'a mut Option<String>> {
    Some(match flag {
        "--query" => &mut a.query,
        "--password-file" => &mut a.password_file,
        "--retrieved" => &mut a.retrieved,
        "--map" => &mut a.map,
        "--function" => &mut a.function,
        "--value" => &mut a.value,
        "--unit" => &mut a.unit,
        "--licence" => &mut a.licence,
        "--summary" => &mut a.summary,
        "--attribution" => &mut a.attribution,
        "--description" => &mut a.description,
        "--label" => &mut a.label,
        "--asof" => &mut a.asof,
        "--bound" => &mut a.bound,
        "--out" => &mut a.out,
        "--to-folder" => &mut a.to_folder,
        "--signing-key" => &mut a.signing_key,
        "--where" => &mut a.where_,
        _ => return None,
    })
}

fn value_of(rest: &[String], i: usize, flag: &str) -> Res<String> {
    match rest.get(i + 1) {
        Some(v) => Ok(v.clone()),
        None => usage(format!("{flag} takes a value")),
    }
}

/// Reads the command's flags. Usage errors only; the whose-data rule needs the mapping and is checked by [`run`].
pub(crate) fn parse_args(rest: &[String]) -> Res<Args> {
    let mut a = Args::default();
    let mut i = 0;
    while i < rest.len() {
        let flag = rest[i].as_str();
        if let Some(target) = slot(&mut a, flag) {
            *target = Some(value_of(rest, i, flag)?);
            i += 2;
            continue;
        }
        match flag {
            "--own" => {
                a.own = true;
                i += 1;
            }
            "--publish" => {
                a.publish = true;
                i += 1;
            }
            "--skip-bad" => {
                a.skip_bad = true;
                i += 1;
            }
            "--allow-chunks" => {
                a.allow_chunks = true;
                i += 1;
            }
            "--dry-run" => {
                a.dry_run = true;
                i += 1;
            }
            "--key" => {
                a.keys.push(value_of(rest, i, flag)?);
                i += 2;
            }
            "--limit" => {
                let v = value_of(rest, i, flag)?;
                a.limit = Some(
                    v.parse::<u64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| ImportError::Usage("import-table: --limit: a row count above 0".into()))?,
                );
                i += 2;
            }
            "--relayed-from" => {
                let name = value_of(rest, i, flag)?;
                let url = rest.get(i + 2).cloned().ok_or_else(|| {
                    ImportError::Usage("import-table: --relayed-from takes a name and an https:// URL".into())
                })?;
                if lexical::check_dns_name(&name, "--relayed-from").is_err() {
                    return usage(format!(
                        "--relayed-from {name}: not a DNS name (the source's domain, for example tidewater-survey.example)"
                    ));
                }
                if !(url.starts_with("https://") && url.len() > "https://".len()) {
                    return usage("--relayed-from: the address must be an https:// URL");
                }
                a.relayed = Some((name, url));
                i += 3;
            }
            _ if flag.starts_with("--") => return usage(format!("unknown option {flag}")),
            _ => {
                if a.source.is_some() {
                    return usage("one source only");
                }
                a.source = Some(flag.to_string());
                i += 1;
            }
        }
    }
    if a.own && a.relayed.is_some() {
        return usage(
            "--own and --relayed-from exclude each other: the data is either the publisher's own or relayed from \
             another body.",
        );
    }
    if a.source.is_none() {
        return usage("no source: give a .csv, .tsv or .jsonl file, sqlite:<path>, or a postgres:// URL with --query");
    }
    let targets = [a.out.is_some(), a.publish, a.to_folder.is_some()].iter().filter(|t| **t).count();
    if targets > 1 {
        return usage("give one of --out, --publish or --to-folder, not two");
    }
    if targets == 0 && !a.dry_run {
        return usage("give --out <file.jsonl>, --publish or --to-folder <folder> (or --dry-run)");
    }
    if a.signing_key.is_some() && a.to_folder.is_none() {
        return usage("--signing-key goes with --to-folder");
    }
    if a.allow_chunks && !(a.publish || a.to_folder.is_some()) {
        return usage("--allow-chunks goes with --publish or --to-folder");
    }
    Ok(a)
}

// ---------------------------------------------------------------------------------------------------------------------
// Canonical numbers (T9.3): exact decimals, text read by its digits and exponent, never through a float.

/// A decimal: `(-1)^neg * digits * 10^exp`, the digits without sign or point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dec {
    neg: bool,
    digits: String,
    exp: i64,
}

/// A number's text: an optional sign, digits with an optional point, an optional exponent. None for anything else.
pub(crate) fn parse_dec(text: &str) -> Option<Dec> {
    let t = text.trim();
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let (mantissa, exp10) = match body.find(['e', 'E']) {
        Some(p) => {
            let e = &body[p + 1..];
            let e_digits = e.strip_prefix(['+', '-']).unwrap_or(e);
            if e_digits.is_empty() || !e_digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            (&body[..p], e.parse::<i64>().ok()?)
        }
        None => (body, 0),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa, ""),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().all(|c| c.is_ascii_digit()) || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let digits = format!("{int}{frac}");
    Some(Dec { neg, digits, exp: exp10 - frac.len() as i64 })
}

/// The canonical text of a decimal (3.1): no sign on zero, no leading zeros, no trailing zeros after the point, no
/// exponent.
pub(crate) fn dec_canonical(d: &Dec) -> String {
    let digits = d.digits.trim_start_matches('0');
    if digits.is_empty() {
        return "0".to_string();
    }
    let (int, frac) = if d.exp >= 0 {
        (format!("{digits}{}", "0".repeat(d.exp as usize)), String::new())
    } else {
        let k = (-d.exp) as usize;
        if digits.len() > k {
            (digits[..digits.len() - k].to_string(), digits[digits.len() - k..].to_string())
        } else {
            ("0".to_string(), format!("{}{digits}", "0".repeat(k - digits.len())))
        }
    };
    let frac = frac.trim_end_matches('0');
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    let mut out = String::new();
    if d.neg && !(int == "0" && frac.is_empty()) {
        out.push('-');
    }
    out.push_str(int);
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// The exact product of two decimals.
pub(crate) fn dec_mul(a: &Dec, b: &Dec) -> Dec {
    let x: Vec<u32> = a.digits.bytes().rev().map(|c| u32::from(c - b'0')).collect();
    let y: Vec<u32> = b.digits.bytes().rev().map(|c| u32::from(c - b'0')).collect();
    let mut p = vec![0u32; x.len() + y.len() + 1];
    for (i, dx) in x.iter().enumerate() {
        for (j, dy) in y.iter().enumerate() {
            p[i + j] += dx * dy;
        }
    }
    let mut carry = 0u32;
    for d in p.iter_mut() {
        let v = *d + carry;
        *d = v % 10;
        carry = v / 10;
    }
    let digits: String = p.iter().rev().map(|d| char::from(b'0' + *d as u8)).collect();
    Dec { neg: a.neg != b.neg, digits, exp: a.exp + b.exp }
}

/// The text of a raw value, for a key or a value read as text.
fn raw_text(r: &Raw) -> String {
    match r {
        Raw::Null => String::new(),
        Raw::Text(t) => t.clone(),
        Raw::Int(i) => i.to_string(),
        Raw::Real(x) => format!("{x}"),
    }
}

/// A value's canonical text and whether the canonical form changed its text (counted, T9.3). A SQL integer and a
/// float are not counted: they have no text to change.
fn number_value(r: &Raw, scale: &Dec) -> Result<(String, Option<String>), String> {
    let (dec, changed) = match r {
        Raw::Int(i) => (parse_dec(&i.to_string()).ok_or("not a number")?, None),
        Raw::Real(x) => {
            if !x.is_finite() {
                return Err(format!("{x} is not a finite number"));
            }
            (parse_dec(&format!("{x}")).ok_or("not a number")?, None)
        }
        Raw::Text(t) => {
            let d = parse_dec(t).ok_or_else(|| format!("{} is not a number", t.trim()))?;
            let changed = (dec_canonical(&d) != t.trim()).then(|| t.trim().to_string());
            (d, changed)
        }
        Raw::Null => return Err("is empty".into()),
    };
    let scaled = dec_mul(&dec, scale);
    Ok((dec_canonical(&scaled), changed))
}

// ---------------------------------------------------------------------------------------------------------------------
// Keys: dates and booleans (T2, T9.3)

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// A calendar date from its text under a `strftime`-style format (`%Y`, `%m`, `%d`, `%%`), or as `YYYY-MM-DD`.
fn parse_date(text: &str, format: Option<&str>) -> Option<String> {
    let format = format.unwrap_or("%Y-%m-%d");
    let (mut y, mut m, mut d) = (None, None, None);
    let t = text.as_bytes();
    let mut pos = 0usize;
    let mut fmt = format.chars();
    while let Some(c) = fmt.next() {
        if c != '%' {
            if t.get(pos) != Some(&(c as u8)) {
                return None;
            }
            pos += 1;
            continue;
        }
        let code = fmt.next()?;
        let (width_min, width_max) = match code {
            'Y' => (4, 4),
            'm' | 'd' => (1, 2),
            '%' => {
                if t.get(pos) != Some(&b'%') {
                    return None;
                }
                pos += 1;
                continue;
            }
            _ => return None,
        };
        let start = pos;
        while pos < t.len() && pos - start < width_max && t[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos - start < width_min {
            return None;
        }
        let v: i64 = text[start..pos].parse().ok()?;
        match code {
            'Y' => y = Some(v),
            'm' => m = Some(v),
            _ => d = Some(v),
        }
    }
    if pos != t.len() {
        return None;
    }
    let (y, m, d) = (y?, m?, d?);
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

fn parse_bool(text: &str) -> Option<String> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "1" => Some("true".into()),
        "false" | "0" => Some("false".into()),
        _ => None,
    }
}

/// The unit seam (T9.10): whether a unit is listed (`lexical::is_literal_unit`, the list of units.md), and a listed
/// spelling it differs from only in case.
pub(crate) fn unit_check(unit: &str) -> Result<(), String> {
    if lexical::is_literal_unit(unit) {
        return Ok(());
    }
    let near = crate::units::case_matches(unit);
    let hint = if near.is_empty() {
        String::new()
    } else {
        format!(" (did you mean {}? datumesh units --exact <spelling> shows one)", crate::units::quoted_or(&near))
    };
    Err(format!("--unit {unit}: not a unit listed in units.md (spec-0.7.1){hint}"))
}

// ---------------------------------------------------------------------------------------------------------------------
// The description

#[derive(Debug, Clone)]
enum KeyCol {
    Column { idx: usize, name: String, map: Option<Vec<(String, String)>>, format: Option<String> },
    Const(String),
}

#[derive(Debug, Clone)]
struct ArgPlan {
    name: String,
    ty: String,
    valid: bool,
    key: KeyCol,
}

#[derive(Debug, Clone)]
enum AsofCol {
    Column { idx: usize, name: String },
    Const(String),
}

/// Whose data it is (T2c).
#[derive(Debug, Clone)]
enum Who {
    Own,
    Relayed { name: String, url: String, retrieved: Option<String> },
}

/// The source description, resolved against the source's columns.
#[derive(Debug)]
pub(crate) struct Plan {
    /// The function's full name (`local/…` as `local.invalid/…` for `--publish`).
    function: String,
    args: Vec<ArgPlan>,
    returns_ty: String,
    unit: Option<String>,
    value_idx: usize,
    value_name: String,
    scale: Dec,
    null_error: bool,
    asof: Option<AsofCol>,
    bound: Option<String>,
    retrieved: Option<String>,
    who: Who,
    licence: String,
    summary: String,
    label: String,
    description: Option<String>,
}

impl Plan {
    /// One row of the source, mapped to a lean cell (T4 `load`). `Ok(None)` is an empty value, skipped (T9.3).
    fn map_row(&self, place: u64, raw: &[Raw]) -> Result<Option<LeanCell>, RowError> {
        let err = |column: &str, message: String| RowError { place, column: column.to_string(), message };
        let mut keys = Vec::with_capacity(self.args.len());
        for arg in &self.args {
            match &arg.key {
                KeyCol::Const(c) => keys.push(c.clone()),
                KeyCol::Column { idx, name, map, format } => {
                    let r = raw.get(*idx).unwrap_or(&Raw::Null);
                    if *r == Raw::Null {
                        return Err(err(name, "is empty: a key needs a value".into()));
                    }
                    let text = raw_text(r);
                    let mapped = match map {
                        Some(m) => m
                            .iter()
                            .find(|(k, _)| *k == text)
                            .map(|(_, v)| v.clone())
                            .ok_or_else(|| err(name, format!("{text} is not in the map of {}", arg.name)))?,
                        None => text.clone(),
                    };
                    let key = match arg.ty.as_str() {
                        "date" => parse_date(&mapped, format.as_deref()).ok_or_else(|| {
                            let want = format.clone().unwrap_or_else(|| "YYYY-MM-DD".into());
                            err(name, format!("{mapped} is not a date in the format {want}"))
                        })?,
                        "boolean" => parse_bool(&mapped)
                            .ok_or_else(|| err(name, format!("{mapped} is not a boolean (true or false)")))?,
                        "integer" => {
                            lexical::check_integer(&mapped, name).map_err(|_| {
                                err(name, format!("{mapped} is not an integer (digits, no leading zero)"))
                            })?;
                            mapped
                        }
                        "year" => {
                            lexical::check_year(&mapped, name)
                                .map_err(|_| err(name, format!("{mapped} is not a year (YYYY)")))?;
                            mapped
                        }
                        "month" => {
                            lexical::check_month(&mapped, name)
                                .map_err(|_| err(name, format!("{mapped} is not a month (YYYY-MM)")))?;
                            mapped
                        }
                        _ => mapped,
                    };
                    keys.push(key);
                }
            }
        }
        let vr = raw.get(self.value_idx).unwrap_or(&Raw::Null);
        if *vr == Raw::Null {
            if self.null_error {
                return Err(err(&self.value_name, "is empty (the mapping says null: error)".into()));
            }
            return Ok(None);
        }
        let (value, normalised) = if self.returns_ty == "string" {
            (raw_text(vr), None)
        } else {
            number_value(vr, &self.scale).map_err(|m| err(&self.value_name, m))?
        };
        let asof = match &self.asof {
            None => None,
            Some(AsofCol::Const(c)) => Some(c.clone()),
            Some(AsofCol::Column { idx, name }) => {
                let text = raw_text(raw.get(*idx).unwrap_or(&Raw::Null));
                if lexical::check_instant(&text, name).is_err() {
                    return Err(err(name, format!("{text} is not an instant (YYYY-MM-DDTHH:MM:SS.ffffffZ)")));
                }
                Some(text)
            }
        };
        Ok(Some(LeanCell { place, keys, value, asof, normalised }))
    }

    /// The function's signature (T9.2).
    fn signature(&self) -> Value {
        let args = Value::Object(
            self.args
                .iter()
                .map(|a| (a.name.clone(), obj(vec![("type", s(a.ty.clone())), ("valid", Value::Bool(a.valid))])))
                .collect(),
        );
        let order = Value::Array(self.args.iter().map(|a| s(a.name.clone())).collect());
        // A number return is an object (type, unit); any other return is the bare type name.
        let returns = if self.returns_ty == "number" {
            let mut r = vec![("type", s(self.returns_ty.clone()))];
            if let Some(u) = &self.unit {
                r.push(("unit", s(u.clone())));
            }
            obj(r)
        } else {
            s(self.returns_ty.clone())
        };
        obj(vec![("args", args), ("order", order), ("returns", returns)])
    }

    fn typed(ty: &str, v: &str) -> Value {
        obj(vec![("type", s(ty)), ("value", s(v))])
    }

    /// The function line `{bound, function, signature}` (T9.2).
    /// With no bound (`--out` with times left to the run) the line has none: the publish starts the binding.
    fn function_line(&self, bound: Option<&str>) -> Value {
        let mut members = Vec::new();
        if let Some(b) = bound {
            members.push(("bound", s(b)));
        }
        members.push(("function", s(self.function.clone())));
        members.push(("signature", self.signature()));
        obj(members)
    }

    /// The catalogue line, when the description has one (T9.2).
    fn catalog_line(&self) -> Option<Value> {
        let d = self.description.as_ref()?;
        Some(obj(vec![
            ("catalog", s(self.function.clone())),
            ("description", s(d.clone())),
            ("kind", s("function")),
            ("label", s(self.label.clone())),
        ]))
    }

    /// The cell line of a lean cell at its `asof` (= `tx`, T2, T9.2).
    /// With `leave_times` (`--out`, no `--asof`) the line has no `asof` and no `tx`: the publish's clock gives both.
    fn cell_line(&self, c: &LeanCell, asof: &str, leave_times: bool) -> Value {
        let args = Value::Object(
            self.args.iter().zip(&c.keys).map(|(a, k)| (a.name.clone(), Self::typed(&a.ty, k))).collect(),
        );
        let mut members = Vec::new();
        if !leave_times {
            members.push(("asof", s(asof)));
        }
        members.push(("cell", obj(vec![("args", args), ("fn", s(self.function.clone()))])));
        members.push(("licence", s(self.licence.clone())));
        members.push(("summary", s(self.summary.clone())));
        if !leave_times {
            members.push(("tx", s(asof)));
        }
        members.push(("value", Self::typed(&self.returns_ty, &c.value)));
        if let Who::Relayed { name, url, retrieved } = &self.who {
            let retrieved = retrieved.clone().or_else(|| self.retrieved.clone()).unwrap_or_else(|| asof.to_string());
            members.push((
                "source",
                obj(vec![("name", s(name.clone())), ("retrieved", s(retrieved)), ("url", s(url.clone()))]),
            ));
        }
        obj(members)
    }
}

fn mapping_string(m: Option<&Value>) -> Option<String> {
    match m {
        Some(Value::String(x)) => Some(x.clone()),
        _ => None,
    }
}

fn read_mapping(path: &str) -> Res<Value> {
    let text =
        std::fs::read_to_string(path).map_err(|e| ImportError::Refused(format!("import-table: --map {path}: {e}")))?;
    json::parse(text.as_bytes()).map_err(|e| ImportError::Refused(format!("import-table: --map {path}: {e}")))
}

/// A `source` object of a mapping (`name`, `url`, optionally `retrieved`), checked as the flags are.
fn mapping_source(v: &Value) -> Res<(String, String, Option<String>)> {
    let name = mapping_string(v.get("name")).unwrap_or_default();
    let url = mapping_string(v.get("url")).unwrap_or_default();
    if lexical::check_dns_name(&name, "source.name").is_err() {
        return usage(format!("mapping source.name {name}: not a DNS name"));
    }
    if !(url.starts_with("https://") && url.len() > "https://".len()) {
        return usage("mapping source.url: the address must be an https:// URL");
    }
    Ok((name, url, mapping_string(v.get("retrieved"))))
}

/// `arg=column[:type]` (a `--key`): the argument, its column and its type (empty when none is written: inferred).
fn key_flag(text: &str) -> Res<(String, String, String)> {
    let Some((arg, rest)) = text.split_once('=') else {
        return usage(format!("--key {text}: give <arg>=<column>[:<type>]"));
    };
    let (column, ty) = rest.split_once(':').unwrap_or((rest, ""));
    if arg.is_empty() || column.is_empty() {
        return usage(format!("--key {text}: give <arg>=<column>[:<type>]"));
    }
    if !ty.is_empty() && !matches!(ty, "string" | "date" | "boolean" | "integer" | "year" | "month") {
        return usage(format!(
            "--key {text}: type {ty} is not a key type (string, date, boolean, integer, year or month)"
        ));
    }
    Ok((arg.to_string(), column.to_string(), ty.to_string()))
}

/// Whether `v` is `YYYY-MM` with a month from 01 to 12.
fn is_month(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 7
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..].iter().all(u8::is_ascii_digit)
        && (1..=12).contains(&v[5..].parse::<u32>().unwrap_or(0))
}

/// Whether `v` is an ISO date `YYYY-MM-DD` that exists in the calendar.
fn is_date(v: &str) -> bool {
    let b = v.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return false;
    }
    let (y, m, d): (u32, u32, u32) =
        (v[..4].parse().unwrap_or(0), v[5..7].parse().unwrap_or(0), v[8..].parse().unwrap_or(0));
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// Whether `v` is exactly four digits, 0001 to 9999.
fn is_year(v: &str) -> bool {
    v.len() == 4 && v.bytes().all(|c| c.is_ascii_digit()) && v != "0000"
}

/// Whether `v` is a whole number in canonical spelling: `-?(0|[1-9][0-9]*)`.
fn is_integer(v: &str) -> bool {
    let d = v.strip_prefix('-').unwrap_or(v);
    !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()) && (d == "0" || !d.starts_with('0'))
}

/// A `--key <arg>=<column>` with no type takes the first type every value of its column matches (month, date, year when
/// the column is named for a year, integer, else string), and says so on stderr. Reads the rows once more.
fn infer_key_types(
    keys: &mut [(String, String, String)],
    columns: &[String],
    driver: &Driver,
    a: &Args,
    err: &mut dyn Write,
) -> Res<()> {
    let todo: Vec<(usize, usize)> = keys
        .iter()
        .enumerate()
        .filter(|(_, (_, _, t))| t.is_empty())
        .filter_map(|(i, (_, c, _))| columns.iter().position(|x| x == c).map(|idx| (i, idx)))
        .collect();
    if todo.is_empty() {
        return Ok(());
    }
    // Per key: whether every value so far is a month, a date, four digits, a whole number.
    let mut all = vec![[true; 4]; todo.len()];
    let limit = if a.dry_run { Some(a.limit.map_or(DRY_ROWS, |l| l.min(DRY_ROWS))) } else { a.limit };
    let cap = if a.limit.is_none() { DEFAULT_MAX_ROWS } else { u64::MAX };
    let mut seen = 0u64;
    let read = driver.for_each(a.where_.as_deref(), limit, &mut |_, raw| {
        seen += 1;
        if seen > cap {
            return Ok(false);
        }
        for (n, (_, idx)) in todo.iter().enumerate() {
            let text = match raw.get(*idx) {
                Some(Raw::Text(t)) => t.clone(),
                Some(Raw::Int(i)) => i.to_string(),
                _ => String::new(),
            };
            let f = &mut all[n];
            f[0] &= is_month(&text);
            f[1] &= is_date(&text);
            f[2] &= is_year(&text);
            f[3] &= is_integer(&text);
        }
        Ok(true)
    });
    if let Err(u) = read {
        return refused(unavailable_text(u.detail, &u.message));
    }
    for (n, (i, _)) in todo.iter().enumerate() {
        let (arg, column, ty) = &mut keys[*i];
        let f = all[n];
        let named_year = {
            let c = column.to_lowercase();
            c == "year" || c == "yr" || c.ends_with("_year")
        };
        let (t, reason) = if seen == 0 {
            ("string", "not every value is a month, a date, a year or a whole number")
        } else if f[0] {
            ("month", "every value is YYYY-MM")
        } else if f[1] {
            ("date", "every value is YYYY-MM-DD")
        } else if f[2] && named_year {
            ("year", "every value is four digits and the column is named for a year")
        } else if f[3] {
            ("integer", "every value is a whole number")
        } else {
            ("string", "not every value is a month, a date, a year or a whole number")
        };
        *ty = t.to_string();
        writeln!(
            err,
            "import-table: --key {arg}={column} has no type: inferred {t} ({reason}); write --key {arg}={column}:{t} to set it"
        )
        .map_err(io_refused)?;
    }
    Ok(())
}

/// Whether a value column with no type and no unit holds text: some value (empty ones left out) is not a number. Reads
/// the rows once more, as the key inference does (all rows up to the row cap, or the first `--limit`).
fn column_is_text(driver: &Driver, a: &Args, idx: usize) -> Res<bool> {
    let limit = if a.dry_run { Some(a.limit.map_or(DRY_ROWS, |l| l.min(DRY_ROWS))) } else { a.limit };
    let cap = if a.limit.is_none() { DEFAULT_MAX_ROWS } else { u64::MAX };
    let mut seen = 0u64;
    let mut text = false;
    let read = driver.for_each(a.where_.as_deref(), limit, &mut |_, raw| {
        seen += 1;
        if seen > cap {
            return Ok(false);
        }
        let v = raw_text(raw.get(idx).unwrap_or(&Raw::Null));
        if !v.trim().is_empty() && parse_dec(&v).is_none() {
            text = true;
            return Ok(false);
        }
        Ok(true)
    });
    if let Err(u) = read {
        return refused(unavailable_text(u.detail, &u.message));
    }
    Ok(text)
}

/// The source's driver, from its name and the flags (T1). The password is read from `--password-file` (0600) or
/// `PGPASSWORD`; a password in the URL is refused.
fn open_driver(a: &Args) -> Res<Driver> {
    let source = a.source.clone().unwrap_or_default();
    if source.starts_with("mysql://") {
        return usage("MySQL is not in this version (PostgreSQL, SQLite, CSV, TSV and JSON lines)");
    }
    if let Some(path) = source.strip_prefix("sqlite:") {
        let query = a
            .query
            .clone()
            .ok_or_else(|| ImportError::Usage("import-table: a database needs --query <SELECT>".into()))?;
        return Ok(Driver::Sqlite { path: PathBuf::from(path), query });
    }
    if source.starts_with("postgres://") {
        let query = a
            .query
            .clone()
            .ok_or_else(|| ImportError::Usage("import-table: a database needs --query <SELECT>".into()))?;
        let Some((scheme, rest)) = source.split_once("://") else { return usage("a postgres:// URL") };
        let (url, in_url) = match rest.rsplit_once('@') {
            Some((userinfo, host)) => match userinfo.split_once(':') {
                Some((user, _)) => (format!("{scheme}://{user}@{host}"), true),
                None => (source.clone(), false),
            },
            None => (source.clone(), false),
        };
        if in_url {
            return usage("a password in the URL is refused: give it with --password-file <file> (mode 0600)");
        }
        let password = match &a.password_file {
            Some(p) => Some(read_password(p)?),
            None => std::env::var("PGPASSWORD").ok(),
        };
        return Ok(Driver::Postgres { url, password, query });
    }
    if a.password_file.is_some() {
        return usage("--password-file goes with a postgres:// source");
    }
    if a.query.is_some() {
        return usage("--query takes a database: a file is read as it is");
    }
    let kind = match std::path::Path::new(&source).extension().and_then(|e| e.to_str()) {
        Some("csv") => FileKind::Csv,
        Some("tsv") => FileKind::Tsv,
        Some("jsonl") => FileKind::Jsonl,
        Some("parquet" | "xlsx") => {
            return usage("this format is not in this version (CSV, TSV, JSON lines, SQLite, PostgreSQL)")
        }
        _ => return usage(format!("{source}: not a .csv, .tsv or .jsonl file, sqlite:<path> or postgres:// URL")),
    };
    Ok(Driver::File { path: PathBuf::from(source), kind })
}

/// The password of a `--password-file`: its mode must be 0600 (T1).
fn read_password(path: &str) -> Res<String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| ImportError::Refused(format!("import-table: --password-file {path}: {e}")))?;
    // File modes exist on Unix only; elsewhere the file's access rules are the system's.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode != 0o600 {
            return refused(format!("--password-file {path}: mode {mode:o}, but it must be 0600 (its owner only)"));
        }
    }
    #[cfg(not(unix))]
    let _ = &meta;
    let text = std::fs::read_to_string(path)
        .map_err(|e| ImportError::Refused(format!("import-table: --password-file {path}: {e}")))?;
    let pw = text.trim_end_matches(['\n', '\r']).to_string();
    if pw.is_empty() {
        return usage("--password-file is empty");
    }
    Ok(pw)
}

/// Whether a source's driver reads a file (where `--where` is refused).
fn is_file(d: &Driver) -> bool {
    matches!(d, Driver::File { .. })
}

// ---------------------------------------------------------------------------------------------------------------------
// The loader

/// The description of a table as `describe` answers it (T9.6).
pub(crate) struct Described {
    pub(crate) kind: String,
    pub(crate) columns: Vec<String>,
    pub(crate) pushdown: Vec<&'static str>,
    pub(crate) source: String,
    pub(crate) mark: String,
}

/// A table as a loader: its driver and its description resolved against its columns.
pub(crate) struct TableLoader {
    driver: Driver,
    plan: Plan,
    columns: Vec<String>,
    kind: String,
    /// The default row bound, when no `--limit` was given.
    default_cap: Option<u64>,
}

fn to_unavailable(e: SourceError) -> Unavailable {
    match e {
        SourceError::Unavailable { detail, message } => Unavailable { detail, message },
        SourceError::Budget(part) => {
            Unavailable { detail: "failed", message: format!("the request budget ran out ({part})") }
        }
        SourceError::ReadOnly => Unavailable { detail: "failed", message: "a table is read-only".into() },
    }
}

impl Loader for TableLoader {
    fn describe(&self) -> Result<Described, SourceError> {
        Ok(Described {
            kind: self.kind.clone(),
            columns: self.columns.clone(),
            pushdown: driver::pushdown(&self.driver).to_vec(),
            source: driver::id(&self.driver),
            mark: driver::mark(&self.driver)?,
        })
    }

    fn load(
        &self,
        filter: Option<&str>,
        limit: Option<u64>,
        sink: &mut dyn CellSink,
        budget: &mut SourceBudget,
    ) -> Result<Loaded, SourceError> {
        budget.charge()?;
        let mut skipped = 0u64;
        let mut seen = 0u64;
        let cap = self.default_cap;
        let read = self.driver.for_each(filter, limit, &mut |place, raw| {
            seen += 1;
            if let Some(c) = cap {
                if seen > c {
                    return Err(Unavailable {
                        detail: "failed",
                        message: format!(
                            "more than {c} rows: give --limit <n> to import more (a run reads at most {DEFAULT_MAX_ROWS} rows by default)"
                        ),
                    });
                }
            }
            let item = match self.plan.map_row(place, raw) {
                Ok(Some(cell)) => Ok(cell),
                Ok(None) => {
                    skipped += 1;
                    return Ok(true);
                }
                Err(e) => Err(e),
            };
            match sink.row(item).map_err(to_unavailable)? {
                Flow::Continue => Ok(true),
                Flow::Stop => Ok(false),
            }
        });
        let read = read.map_err(|u| SourceError::Unavailable { detail: u.detail, message: u.message })?;
        Ok(Loaded { read, skipped })
    }

    fn mark(&self) -> Result<String, SourceError> {
        Ok(driver::mark(&self.driver)?)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Keep

/// The clock of a run's resolver: the run's instant, set to the instant the lines are written with, once the rows are
/// read (a binding starts no earlier than this clock, rule A, and a receipt is issued at it).
struct RunClock(Mutex<String>);

impl datumesh_engine::Clock for RunClock {
    fn now(&self) -> String {
        self.0.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

/// Where a run's lines go.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Dry,
    Out(PathBuf),
    Publish,
    Folder(PathBuf),
}

/// The lines of the body: a file of the run, or memory (a dry run's few lines).
enum Body {
    File(BufWriter<File>),
    Mem(Vec<u8>),
}

impl Write for Body {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Body::File(w) => w.write(buf),
            Body::Mem(v) => v.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Body::File(w) => w.flush(),
            Body::Mem(_) => Ok(()),
        }
    }
}

#[derive(Default)]
struct Counts {
    accepted: u64,
    unchanged: u64,
    normalised: u64,
    /// The first normalised values: row, as read, as written (named on stderr, at most `MAX_NAMED`).
    named: Vec<(u64, String, String)>,
    rejected: u64,
    failed: u64,
    listed: u64,
}

/// The sink of a run: keeps each accepted row as a cell line (unless the target already has its value), lists the bad
/// rows, and refuses what makes the run fatal (a bound, an asof or a retrieved instant, a repeat of a row's keys).
struct Keeper<'a> {
    plan: &'a Plan,
    now: String,
    target: Target,
    skip_bad: bool,
    resolver: Option<&'a Resolver>,
    err: &'a mut dyn Write,
    body: Body,
    rejects: Option<BufWriter<File>>,
    rejects_path: Option<PathBuf>,
    seen: HashMap<[u8; 16], u64>,
    counts: Counts,
    min_tx: Option<String>,
    fatal: Option<ImportError>,
}

impl Keeper<'_> {
    fn accept(&mut self, c: LeanCell) -> Res<Flow> {
        let asof = c.asof.clone().unwrap_or_else(|| self.now.clone());
        let stamp = c.asof.clone().unwrap_or_else(|| STAMP.to_string());
        if asof > self.now {
            return refused(format!(
                "--asof {asof} is later than now ({}): an instant in the future is refused",
                self.now
            ));
        }
        if let Some(b) = &self.plan.bound {
            if asof < *b {
                return refused(format!(
                    "--bound {b} is later than a cell's tx ({asof}): the cell would be unbound as of its tx"
                ));
            }
        }
        let mut id = c.keys.join("\u{1f}");
        id.push('\u{1e}');
        id.push_str(&stamp);
        let digest = datumesh_core::sha256(id.as_bytes());
        let mut key = [0u8; 16];
        key.copy_from_slice(&digest[..16]);
        if let Some(prev) = self.seen.get(&key) {
            let column = match &self.plan.args.first().map(|a| &a.key) {
                Some(KeyCol::Column { name, .. }) => name.clone(),
                _ => "keys".to_string(),
            };
            let e = RowError {
                place: c.place,
                column,
                message: format!("repeats row {prev}: the same keys at the same asof"),
            };
            return self.reject(e);
        }
        self.seen.insert(key, c.place);
        self.counts.accepted += 1;
        if let Some(read) = &c.normalised {
            self.counts.normalised += 1;
            if self.counts.named.len() < MAX_NAMED {
                self.counts.named.push((c.place, read.clone(), c.value.clone()));
            }
        }
        if self.min_tx.as_ref().is_none_or(|m| stamp < *m) {
            self.min_tx = Some(stamp.clone());
        }
        let leave_times = c.asof.is_none() && matches!(self.target, Target::Out(_));
        let line = self.plan.cell_line(&c, &stamp, leave_times);
        if self.target == Target::Publish {
            if let Some(r) = self.resolver {
                if let Some((value, _asof)) = r.latest_version_of(&line) {
                    if value == c.value {
                        self.counts.unchanged += 1;
                        return Ok(Flow::Continue);
                    }
                }
            }
        }
        self.body.write_all(&line.to_jcs()).map_err(io_refused)?;
        self.body.write_all(b"\n").map_err(io_refused)?;
        Ok(Flow::Continue)
    }

    fn reject(&mut self, e: RowError) -> Res<Flow> {
        if self.skip_bad {
            self.counts.rejected += 1;
            let line = obj(vec![
                ("column", s(e.column.clone())),
                ("error", s(e.message.clone())),
                ("row", s(e.place.to_string())),
            ]);
            self.write_reject(&line)?;
            return Ok(Flow::Continue);
        }
        self.counts.failed += 1;
        if self.counts.listed < MAX_LISTED {
            self.counts.listed += 1;
            writeln!(self.err, "import-table: row {}: {}: {}", e.place, e.column, e.message).map_err(io_refused)?;
        }
        Ok(if self.counts.failed >= MAX_LISTED { Flow::Stop } else { Flow::Continue })
    }

    /// A bad row with `--skip-bad`: into `<out>.rejects.jsonl` for `--out`, else onto stderr.
    fn write_reject(&mut self, line: &Value) -> Res<()> {
        if let Some(p) = self.rejects_path.clone() {
            if self.rejects.is_none() {
                self.rejects = Some(BufWriter::new(File::create(&p).map_err(io_refused)?));
            }
            if let Some(w) = self.rejects.as_mut() {
                w.write_all(&line.to_jcs()).map_err(io_refused)?;
                w.write_all(b"\n").map_err(io_refused)?;
            }
        } else {
            writeln!(self.err, "{}", jcs(line)).map_err(io_refused)?;
        }
        Ok(())
    }
}

impl CellSink for Keeper<'_> {
    fn row(&mut self, item: Result<LeanCell, RowError>) -> Result<Flow, SourceError> {
        let flow = match item {
            Ok(c) => self.accept(c),
            Err(e) => self.reject(e),
        };
        match flow {
            Ok(f) => Ok(f),
            Err(fatal) => {
                self.fatal = Some(fatal);
                Ok(Flow::Stop)
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The command

/// Who the data is, from the flags and the mapping (T2c): the flags win; a mapping may say `own` or give a `source`.
fn whose(a: &Args, map: Option<&Value>) -> Res<Who> {
    if a.own {
        return Ok(Who::Own);
    }
    if let Some((name, url)) = &a.relayed {
        return Ok(Who::Relayed { name: name.clone(), url: url.clone(), retrieved: a.retrieved.clone() });
    }
    let own = matches!(map.and_then(|m| m.get("own")), Some(Value::Bool(true)));
    let source = match map.and_then(|m| m.get("source")) {
        Some(v) => Some(mapping_source(v)?),
        None => None,
    };
    match (own, source) {
        (true, Some(_)) => usage(
            "--own and --relayed-from exclude each other: the data is either the publisher's own or relayed from another body.",
        ),
        (true, None) => Ok(Who::Own),
        (false, Some((name, url, retrieved))) => Ok(Who::Relayed { name, url, retrieved: a.retrieved.clone().or(retrieved) }),
        (false, None) => usage(
            "whose data is this? Give --own if it is the publisher's own, or --relayed-from <name> <url> if it was taken from another body (its DNS name and the https:// address it was taken from).",
        ),
    }
}

/// The three forms of `--retrieved`, as the refusals and the help show them.
const RETRIEVED_FORMS: &str =
    "Give an instant (2025-03-14T09:30:00Z), a date (2025-03-14, taken as midnight UTC) or now (the time of this run).";

/// A `--retrieved` value as the canonical instant (3.3): an instant (a short one without a fraction is completed), a
/// bare date (midnight UTC, with a note on stderr) or `now` (the run's clock). Anything else is `E_CANON_INSTANT`.
fn normal_retrieved(r: &str, now: &str, err: &mut dyn Write) -> Res<String> {
    let all_digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    let is_date = r.len() == 10
        && r.as_bytes()[4] == b'-'
        && r.as_bytes()[7] == b'-'
        && all_digits(&r[..4])
        && all_digits(&r[5..7])
        && all_digits(&r[8..]);
    let canonical = if r == "now" {
        now.to_string()
    } else if is_date {
        format!("{r}T00:00:00.000000Z")
    } else if r.len() == 20 && r.ends_with('Z') && r.as_bytes()[10] == b'T' {
        format!("{}.000000Z", &r[..19])
    } else {
        r.to_string()
    };
    if lexical::check_instant(&canonical, "--retrieved").is_err() {
        return refused(format!("E_CANON_INSTANT --retrieved {r}: not an instant, a date or now. {RETRIEVED_FORMS}"));
    }
    if is_date {
        writeln!(err, "import-table: note: --retrieved {r} is a date; written as {canonical} (midnight UTC)")
            .map_err(io_refused)?;
    }
    Ok(canonical)
}

/// The run's "now": the clock a caller gave (a test's), else the system's.
fn clock_now(clock: Option<&Arc<dyn datumesh_engine::Clock + Send + Sync>>) -> String {
    match clock {
        Some(c) => c.now(),
        None => datumesh_engine::SystemClock.now(),
    }
}

/// Reads the command: the description, the source's columns, the three checks of T2b, then the load and the keep.
pub(crate) fn run(
    config: &Config,
    a: &Args,
    out: &mut dyn Write,
    err: &mut dyn Write,
    clock: Option<&Arc<dyn datumesh_engine::Clock + Send + Sync>>,
) -> Res<i32> {
    let now = clock_now(clock);
    let map = match &a.map {
        Some(p) => Some(read_mapping(p)?),
        None => None,
    };
    let m = map.as_ref();
    let mut who = whose(a, m)?;
    if let Who::Relayed { name, url, .. } = &who {
        let authority =
            url.split_once("://").map_or(url.as_str(), |(_, r)| r).split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").to_lowercase();
        if *name == host {
            writeln!(
                err,
                "import-table: note: --relayed-from {name} is the host of the address {url}; if the body that publishes the data is another, give its DNS name instead"
            )
            .map_err(io_refused)?;
        }
    }

    // The function and its arguments (T2).
    let function = match a.function.clone().or_else(|| mapping_string(m.and_then(|v| v.get("function")))) {
        Some(f) => f,
        None => return usage("no function: give --function <name> or --map <file>"),
    };
    let publish = a.publish;
    // One name rule for every route (part D, D24): `local/f`, `@local/f` and `local.invalid/f` name the same
    // function of this machine, written `local.invalid/f`.
    let bare = function.strip_prefix('@').filter(|r| r.starts_with("local/")).unwrap_or(&function);
    let full = match bare.strip_prefix("local/") {
        Some(rest) => format!("{}/{rest}", config.host),
        None => bare.to_string(),
    };
    if publish && !full.starts_with(&format!("{}/", config.host)) {
        return refused(format!("--publish: {function} is not under local/ (publish's namespace)"));
    }
    if lexical::check_function_name(&full, "function").is_err() {
        return refused(format!("--function {function}: {}", crate::interval::not_a_function_name(&full)));
    }
    let host = full.split('/').next().unwrap_or_default().to_string();
    if let Who::Relayed { name, .. } = &who {
        if *name == host {
            return refused(format!(
                "{name} relays its own data: a publisher does not relay itself (its own data is --own)"
            ));
        }
    }
    let sig = m.and_then(|v| v.get("define")).and_then(|d| d.get("signature"));
    let sig_args: Vec<(String, Value)> = match sig.and_then(|x| x.get("args")) {
        Some(Value::Object(members)) => members.clone(),
        _ => Vec::new(),
    };
    let mut order: Vec<String> = match sig.and_then(|x| x.get("order")) {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => sig_args.iter().map(|(k, _)| k.clone()).collect(),
    };
    let mut flag_keys: Vec<(String, String, String)> = Vec::new();
    for k in &a.keys {
        flag_keys.push(key_flag(k)?);
    }
    for (arg, _, _) in &flag_keys {
        if !order.contains(arg) {
            order.push(arg.clone());
        }
    }
    let map_keys: Vec<(String, Value)> = match m.and_then(|v| v.get("keys")) {
        Some(Value::Object(members)) => members.clone(),
        _ => Vec::new(),
    };

    // The source, opened for its columns (T1); `--where` needs a database.
    let driver = open_driver(a)?;
    if a.where_.is_some() && is_file(&driver) {
        return usage("--where needs a database: a file's rows are read in order (use --limit)");
    }
    let columns = match driver.columns() {
        Ok(c) => c,
        Err(u) => return refused(unavailable_text(u.detail, &u.message)),
    };
    let col_of = |name: &str| columns.iter().position(|c| c == name);
    infer_key_types(&mut flag_keys, &columns, &driver, a, err)?;
    let missing_col = |name: &str| {
        ImportError::Refused(format!(
            "import-table: E_SOURCE_UNAVAILABLE schema: the source has no column {name} (its columns: {})",
            columns.join(", ")
        ))
    };

    // The arguments: each from a flag or the mapping's key; every argument mapped, no key unknown (T2, before a row).
    let mut args: Vec<ArgPlan> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for arg in &order {
        let flag = flag_keys.iter().find(|(n, _, _)| n == arg);
        let mapped_key = map_keys.iter().find(|(n, _)| n == arg).map(|(_, v)| v);
        let decl = sig_args.iter().find(|(n, _)| n == arg).map(|(_, v)| v);
        if flag.is_none() && mapped_key.is_none() {
            lines.push(format!("import-table: E_ARG_MISSING {arg}: no key maps this argument of {full}"));
            continue;
        }
        let ty = match flag {
            Some((_, _, t)) => t.clone(),
            None => match decl.and_then(|d| mapping_string(d.get("type"))) {
                Some(t) => t,
                None => return usage(format!("argument {arg} has no type: give --key {arg}=<column>:<type>")),
            },
        };
        let valid = match (flag, decl.and_then(|d| d.get("valid"))) {
            (Some(_), _) => ty == "date",
            (None, Some(Value::Bool(b))) => *b,
            (None, _) => ty == "date",
        };
        let key = match (flag, mapped_key) {
            (Some((_, column, _)), _) => {
                let Some(idx) = col_of(column) else { return Err(missing_col(column)) };
                KeyCol::Column { idx, name: column.clone(), map: None, format: None }
            }
            (None, Some(v)) => match mapping_string(v.get("const")) {
                Some(c) => KeyCol::Const(c),
                None => {
                    let column = mapping_string(v.get("column")).unwrap_or_default();
                    let Some(idx) = col_of(&column) else { return Err(missing_col(&column)) };
                    let map = match v.get("map") {
                        Some(Value::Object(members)) => Some(
                            members
                                .iter()
                                .filter_map(|(k, x)| x.as_str().map(|x| (k.clone(), x.to_string())))
                                .collect(),
                        ),
                        _ => None,
                    };
                    KeyCol::Column { idx, name: column, map, format: mapping_string(v.get("format")) }
                }
            },
            (None, None) => unreachable!("checked above"),
        };
        if !matches!(ty.as_str(), "string" | "date" | "boolean" | "integer" | "year" | "month") {
            return usage(format!(
                "argument {arg} has type {ty}: not a key type in this version (string, date, boolean, integer, year or month)"
            ));
        }
        args.push(ArgPlan { name: arg.clone(), ty, valid, key });
    }
    for (k, _) in &map_keys {
        if !order.contains(k) {
            lines.push(format!("import-table: E_ARG_UNKNOWN {k}: not an argument of {full}"));
        }
    }
    if !lines.is_empty() {
        return refused(lines.join("\n"));
    }
    if args.is_empty() {
        return usage("no keys: give --key <arg>=<column> for each argument, or --map <file>");
    }

    // The value, its type and unit (T2, T9.10).
    let ret = m.and_then(|v| v.get("define")).and_then(|d| d.get("signature")).and_then(|x| x.get("returns"));
    let (value_flag_col, value_flag_ty) = match a.value.as_deref() {
        Some(v) => match v.split_once(':') {
            Some((c, t)) => (Some(c.to_string()), Some(t.to_string())),
            None => (Some(v.to_string()), None),
        },
        None => (None, None),
    };
    let typed_value = value_flag_ty.is_some() || mapping_string(ret.and_then(|r| r.get("type"))).is_some();
    let mut returns_ty =
        value_flag_ty.or_else(|| mapping_string(ret.and_then(|r| r.get("type")))).unwrap_or_else(|| "number".into());
    if !matches!(returns_ty.as_str(), "number" | "string") {
        return refused(format!("value type {returns_ty} is not in this version (number or string)"));
    }
    let unit = a.unit.clone().or_else(|| mapping_string(ret.and_then(|r| r.get("unit"))));
    if let Some(u) = &unit {
        if let Err(e) = unit_check(u) {
            return refused(format!("{e}; the listed units are in units.md"));
        }
    }
    let mv = m.and_then(|v| v.get("value"));
    let value_name = match value_flag_col.or_else(|| mapping_string(mv.and_then(|v| v.get("column")))) {
        Some(c) => c,
        None => return usage("no value column: give --value <column> or --map <file>"),
    };
    let Some(value_idx) = col_of(&value_name) else { return Err(missing_col(&value_name)) };
    if !typed_value && unit.is_none() && column_is_text(&driver, a, value_idx)? {
        returns_ty = "string".into();
        writeln!(
            err,
            "import-table: --value {value_name} has no type and no --unit, and its values are not numbers: taken as text (string); write --value {value_name}:string to set it"
        )
        .map_err(io_refused)?;
    }
    let scale = match mv.and_then(|v| v.get("scale")) {
        None => parse_dec("1").expect("one"),
        Some(Value::String(t)) => match parse_dec(t) {
            Some(d) => d,
            None => return refused(format!("mapping value.scale {t}: not a number")),
        },
        Some(v @ Value::Number(_)) => {
            parse_dec(v.as_number_text().unwrap_or("1")).unwrap_or_else(|| parse_dec("1").expect("one"))
        }
        Some(_) => return refused("mapping value.scale: a number"),
    };
    let null_error = match mapping_string(mv.and_then(|v| v.get("null"))).as_deref() {
        None | Some("skip") => false,
        Some("error") => true,
        Some(other) => return refused(format!("mapping value.null {other}: skip or error")),
    };

    // The asof, the bound, the retrieved instant (T2, T2b).
    let asof_spec: Option<Result<String, String>> = match &a.asof {
        Some(x) => Some(Err(x.clone())),
        None => match m.and_then(|v| v.get("asof")) {
            Some(v) => {
                if let Some(c) = mapping_string(v.get("const")) {
                    Some(Ok(c))
                } else {
                    mapping_string(v.get("column")).map(Err)
                }
            }
            None => None,
        },
    };
    let asof = match asof_spec {
        None => None,
        Some(Ok(instant)) => {
            if lexical::check_instant(&instant, "--asof").is_err() {
                return refused(format!("--asof {instant}: not an instant (YYYY-MM-DDTHH:MM:SS.ffffffZ)"));
            }
            Some(AsofCol::Const(instant))
        }
        Some(Err(name)) => match col_of(&name) {
            Some(idx) => Some(AsofCol::Column { idx, name }),
            None => {
                if lexical::check_instant(&name, "--asof").is_ok() {
                    Some(AsofCol::Const(name))
                } else {
                    return refused(format!("--asof {name}: neither a column of the source nor an instant"));
                }
            }
        },
    };
    let bound =
        a.bound.clone().or_else(|| mapping_string(m.and_then(|v| v.get("define")).and_then(|d| d.get("bound"))));
    if let Some(b) = &bound {
        if lexical::check_instant(b, "--bound").is_err() {
            return refused(format!("--bound {b}: not an instant (YYYY-MM-DDTHH:MM:SS.ffffffZ)"));
        }
        if *b > now {
            return refused(format!(
                "--bound {b} is later than now ({now}): a binding that starts later is refused here"
            ));
        }
    }
    let retrieved = match &who {
        // `now` without an asof is the run's one instant, the same string as every cell's tx (the stamp is replaced
        // by the run's clock when the lines are written), so retrieved is never later than tx or issued.
        Who::Relayed { retrieved: Some(r), .. } if r == "now" && asof.is_none() => Some(STAMP.to_string()),
        Who::Relayed { retrieved: Some(r), .. } => Some(normal_retrieved(r, &now, err)?),
        // A relayed source with no retrieved is refused, from the flags or from a mapping (owner, 6 Dec).
        Who::Relayed { retrieved: None, .. } => {
            return refused(format!(
                "E_RETRIEVED_MISSING a relayed source needs a retrieved time (--retrieved <when>, or `retrieved` in the mapping's source): when the data was fetched from the source. {RETRIEVED_FORMS}"
            ))
        }
        Who::Own => None,
    };
    if let Some(r) = &retrieved {
        // The spec's rule (8.1, 8.2): retrieved <= issued, and the run's issue instant is not before now.
        if r != STAMP && *r > now {
            return refused(format!(
                "E_TIME_ORDER --retrieved {r} is later than the run ({now}): a source cannot be retrieved after the receipt is issued"
            ));
        }
    }
    if let Who::Relayed { retrieved: r, .. } = &mut who {
        r.clone_from(&retrieved);
    }
    if let Some(AsofCol::Const(c)) = &asof {
        if *c > now {
            return refused(format!("--asof {c} is later than now ({now}): an instant in the future is refused"));
        }
    }

    // The licence, the summary, the catalogue line (T2, T2b).
    let licence =
        match a.licence.clone().or_else(|| mapping_string(m.and_then(|v| v.get("licence")))) {
            Some(l) => l,
            None => return usage(
                "--licence is required: the licence's identifier (or its https:// address), as the mapping's licence",
            ),
        };
    if lexical::check_licence(&licence, "--licence").is_err() {
        return refused(format!("--licence {licence}: not a licence identifier or an https:// URL"));
    }
    let summary_text = a.summary.clone().or_else(|| mapping_string(m.and_then(|v| v.get("summary"))));
    let attribution = a.attribution.clone().or_else(|| mapping_string(m.and_then(|v| v.get("attribution"))));
    let summary = match (summary_text, attribution) {
        (Some(s), Some(at)) => format!("{s} Attribution: {at}"),
        (Some(s), None) => s,
        (None, Some(at)) => format!("Attribution: {at}"),
        (None, None) => {
            return usage("--summary or --attribution: a receipt needs a summary; give --summary <text>, --attribution <text> or both")
        }
    };
    let description = a.description.clone().or_else(|| mapping_string(m.and_then(|v| v.get("description"))));
    let label = a
        .label
        .clone()
        .or_else(|| mapping_string(m.and_then(|v| v.get("label"))))
        .unwrap_or_else(|| function.rsplit('/').next().unwrap_or(&function).replace('_', " "));
    let kind = mapping_string(m.and_then(|v| v.get("kind"))).unwrap_or_else(|| "changing".into());
    if !matches!(kind.as_str(), "changing" | "versioned" | "fixed") {
        return usage(format!("mapping kind {kind}: changing, versioned or fixed"));
    }

    let plan = Plan {
        function: full.clone(),
        args,
        returns_ty,
        unit,
        value_idx,
        value_name,
        scale,
        null_error,
        asof,
        bound,
        retrieved,
        who,
        licence,
        summary,
        label,
        description,
    };
    let loader = TableLoader {
        driver,
        plan,
        columns,
        kind,
        default_cap: if a.limit.is_none() { Some(DEFAULT_MAX_ROWS) } else { None },
    };
    let target = if a.dry_run {
        Target::Dry
    } else if let Some(o) = &a.out {
        Target::Out(PathBuf::from(o))
    } else if a.publish {
        Target::Publish
    } else {
        Target::Folder(PathBuf::from(a.to_folder.clone().unwrap_or_default()))
    };
    let limit = if a.dry_run { Some(a.limit.map_or(DRY_ROWS, |l| l.min(DRY_ROWS))) } else { a.limit };
    keep(config, a, &loader, target, limit, &now, clock, out, err)
}

/// The load and the keep: a dry run prints the description and the lines it would write; the others write the body,
/// then the header and body to their target (or refuse, writing nothing).
#[allow(clippy::too_many_arguments)]
fn keep(
    config: &Config,
    a: &Args,
    loader: &TableLoader,
    target: Target,
    limit: Option<u64>,
    now: &str,
    clock: Option<&Arc<dyn datumesh_engine::Clock + Send + Sync>>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Res<i32> {
    let plan = &loader.plan;
    let pid = std::process::id();
    let data = &config.data_dir;
    let (body_path, lines_path) = match &target {
        Target::Out(o) => {
            (PathBuf::from(format!("{}.partial", o.display())), PathBuf::from(format!("{}.lines.partial", o.display())))
        }
        _ => (data.join(format!("import-table-{pid}.body")), data.join(format!("import-table-{pid}.jsonl"))),
    };
    let rejects_path = match &target {
        Target::Out(o) if a.skip_bad => Some(PathBuf::from(format!("{}.rejects.jsonl", o.display()))),
        _ => None,
    };
    let run_clock = Arc::new(RunClock(Mutex::new(now.to_string())));
    let resolver = if target == Target::Publish {
        let clock: Arc<dyn datumesh_engine::Clock + Send + Sync> = run_clock.clone();
        Some(
            Resolver::open_with_clock(config.clone(), clock)
                .map_err(|e| ImportError::Refused(format!("import-table: {e}")))?,
        )
    } else {
        None
    };
    let body = if target == Target::Dry {
        Body::Mem(Vec::new())
    } else {
        Body::File(BufWriter::new(File::create(&body_path).map_err(io_refused)?))
    };
    let dry_described = if target == Target::Dry { Some(loader.describe().map_err(source_refused)?) } else { None };
    let mut keeper = Keeper {
        plan,
        now: now.to_string(),
        target: target.clone(),
        skip_bad: a.skip_bad,
        resolver: resolver.as_ref(),
        err: &mut *err,
        body,
        rejects: None,
        rejects_path: if target == Target::Dry { None } else { rejects_path },
        seen: HashMap::new(),
        counts: Counts::default(),
        min_tx: None,
        fatal: None,
    };
    let result = loader.load(a.where_.as_deref(), limit, &mut keeper, &mut SourceBudget::unlimited());
    let fatal = keeper.fatal.take();
    let counts = std::mem::take(&mut keeper.counts);
    let min_tx = keeper.min_tx.take();
    let rejects = keeper.rejects.take();
    let mut body = std::mem::replace(&mut keeper.body, Body::Mem(Vec::new()));
    drop(keeper);
    let loaded = match result {
        Ok(l) => l,
        Err(e) => {
            cleanup(&body_path, &lines_path, &target);
            return Err(source_refused(e));
        }
    };
    if let Some(f) = fatal {
        cleanup(&body_path, &lines_path, &target);
        return Err(f);
    }
    if counts.failed > 0 {
        cleanup(&body_path, &lines_path, &target);
        let stopped = if counts.failed >= MAX_LISTED { "stopped at the tenth bad row" } else { "bad rows" };
        return refused(format!(
            "nothing written ({stopped}; {} listed, --skip-bad writes the good rows)",
            counts.failed
        ));
    }
    // A dry run reads at most the first rows: when the table has more, its counts are of those rows only.
    let partial = if target == Target::Dry && loaded.read >= DRY_ROWS {
        // The rows a run would read: after --where and --limit.
        let total = loader
            .driver
            .for_each(a.where_.as_deref(), a.limit, &mut |_, _| Ok(true))
            .map_err(|u| refused::<()>(unavailable_text(u.detail, &u.message)).unwrap_err())?;
        (total > loaded.read).then_some(total)
    } else {
        None
    };
    if counts.normalised > 0 {
        let of = if partial.is_some() { format!(" in the first {} rows", loaded.read) } else { String::new() };
        writeln!(err, "import-table: normalised {} values{of} to their canonical spelling:", counts.normalised)
            .map_err(io_refused)?;
        for (row, read, written) in &counts.named {
            writeln!(err, "  row {row}: {read} -> {written}").map_err(io_refused)?;
        }
        if counts.normalised > counts.named.len() as u64 {
            writeln!(err, "  ... and {} more", counts.normalised - counts.named.len() as u64).map_err(io_refused)?;
        }
    }
    if let Some(total) = partial {
        writeln!(err, "import-table: preview: the first {} of {total} rows; nothing written", loaded.read)
            .map_err(io_refused)?;
    }
    body.flush().map_err(io_refused)?;
    if let Some(mut r) = rejects {
        r.flush().map_err(io_refused)?;
    }

    // A table that will not fit in memory while it is published is refused, not killed (local 0.6.1).
    if matches!(target, Target::Publish | Target::Folder(_)) && !a.allow_chunks {
        // The lines that go to the one call: the accepted rows, less those the mesh already holds (not written).
        let rows = counts.accepted.saturating_sub(counts.unchanged);
        if let Some(text) = memory_refusal(rows, free_memory()) {
            cleanup(&body_path, &lines_path, &target);
            return Err(ImportError::Refused(text));
        }
    }
    // `--out` with no bound and no asof leaves the start to the publish: the function line has no bound.
    let bound = match (&target, plan.bound.clone().or(min_tx)) {
        (Target::Out(_), None) => None,
        (Target::Out(_), Some(b)) if b == STAMP => None,
        (_, b) => Some(b.unwrap_or_else(|| STAMP.to_string())),
    };
    let now_final = clock_now(clock);
    if let Ok(mut at) = run_clock.0.lock() {
        *at = now_final.clone();
    }
    let header = |with_function: bool| -> Vec<Value> {
        let mut v = Vec::new();
        if with_function {
            v.push(plan.function_line(bound.as_deref()));
        }
        if let Some(c) = plan.catalog_line() {
            v.push(c);
        }
        v
    };
    let mut report: Vec<(String, Value)> = vec![
        ("function".into(), s(plan.function.clone())),
        ("read".into(), s(loaded.read.to_string())),
        ("rejected".into(), s(counts.rejected.to_string())),
        ("skipped".into(), s(loaded.skipped.to_string())),
        ("normalised".into(), s(counts.normalised.to_string())),
    ];

    match &target {
        Target::Dry => {
            let d = dry_described.expect("a dry run describes");
            let described = obj(vec![
                ("columns", Value::Array(d.columns.iter().map(|c| s(c.clone())).collect())),
                ("function", s(plan.function.clone())),
                ("kind", s(d.kind.clone())),
                ("mark", s(d.mark.clone())),
                ("pushdown", Value::Array(d.pushdown.iter().map(|p| s(*p)).collect())),
                ("signature", plan.signature()),
                ("source", s(d.source.clone())),
            ]);
            writeln!(out, "{}", jcs(&obj(vec![("describe", described)]))).map_err(io_refused)?;
            for v in header(true) {
                let mut line = v.to_jcs();
                line.push(b'\n');
                write_finalized(out, &line, &now_final)?;
            }
            if let Body::Mem(bytes) = &body {
                write_finalized(out, bytes, &now_final)?;
            }
            report.push(("written".into(), s("0")));
            report.push(("unchanged".into(), s("0")));
            report.push(("dry_run".into(), Value::Bool(true)));
            writeln!(out, "{}", jcs(&obj(report_refs(&report)))).map_err(io_refused)?;
            Ok(0)
        }
        Target::Out(o) => {
            drop(body);
            write_lines(&lines_path, &header(true), &body_path, &now_final)?;
            std::fs::rename(&lines_path, o).map_err(io_refused)?;
            let _ = std::fs::remove_file(&body_path);
            report.push(("written".into(), s(counts.accepted.to_string())));
            report.push(("unchanged".into(), s("0")));
            report.push(("out".into(), s(o.display().to_string())));
            writeln!(out, "{}", jcs(&obj(report_refs(&report)))).map_err(io_refused)?;
            Ok(0)
        }
        Target::Publish | Target::Folder(_) if a.allow_chunks => {
            drop(body);
            let rows = counts.accepted.saturating_sub(counts.unchanged);
            let mut sent = Chunked { rows, written: 0, unchanged: 0 };
            let done = publish_chunks(
                config,
                a,
                plan,
                &target,
                resolver.as_ref(),
                &header,
                &body_path,
                &lines_path,
                &now_final,
                err,
                &mut sent,
            );
            cleanup(&body_path, &lines_path, &target);
            done?;
            report.push(("written".into(), s(sent.written.to_string())));
            report.push(("unchanged".into(), s((counts.unchanged + sent.unchanged).to_string())));
            match &target {
                Target::Folder(folder) => report.push(("folder".into(), s(folder.display().to_string()))),
                _ => report.push(("published".into(), s("local"))),
            }
            writeln!(out, "{}", jcs(&obj(report_refs(&report)))).map_err(io_refused)?;
            Ok(0)
        }
        Target::Publish => {
            drop(body);
            let resolver = resolver.expect("a resolver for --publish");
            // The function line only when the name is not bound to this signature already (T9.8): another signature
            // is refused, never rebound.
            let ours = plan.signature();
            let include_function = match resolver.bound_signature(&plan.function) {
                None => true,
                Some(theirs) if jcs(&theirs) == jcs(&ours) => false,
                Some(theirs) => {
                    cleanup(&body_path, &lines_path, &target);
                    return refused(format!(
                        "{} is bound to another signature: the flags and the mapping give {}, the bound one is {}; a name is never rebound unasked",
                        plan.function,
                        jcs(&ours),
                        jcs(&theirs)
                    ));
                }
            };
            write_lines(&lines_path, &header(include_function), &body_path, &now_final)?;
            let published = resolver.publish_cells(&lines_path);
            cleanup(&body_path, &lines_path, &target);
            let published = published.map_err(|e| ImportError::Refused(format!("import-table: {e}")))?;
            report.push(("written".into(), s(published.counts.versions.to_string())));
            report.push(("unchanged".into(), s(counts.unchanged.to_string())));
            report.push(("published".into(), s("local")));
            writeln!(out, "{}", jcs(&obj(report_refs(&report)))).map_err(io_refused)?;
            Ok(0)
        }
        Target::Folder(folder) => {
            drop(body);
            write_lines(&lines_path, &header(true), &body_path, &now_final)?;
            let host = plan.function.split('/').next().unwrap_or_default().to_string();
            let key = a.signing_key.as_ref().map(PathBuf::from);
            let published = crate::files::publish_to_folder(
                config,
                folder,
                &host,
                key.as_deref(),
                std::slice::from_ref(&lines_path),
                true,
                true,
                err,
            );
            cleanup(&body_path, &lines_path, &target);
            let report_value = published.map_err(|e| ImportError::Refused(format!("import-table: {e}")))?;
            let versions = field_count(&report_value, "versions");
            report.push(("written".into(), s(versions.to_string())));
            report.push(("unchanged".into(), s(field_count(&report_value, "unchanged").to_string())));
            report.push(("folder".into(), s(folder.display().to_string())));
            writeln!(out, "{}", jcs(&obj(report_refs(&report)))).map_err(io_refused)?;
            Ok(0)
        }
    }
}

/// The rows of a chunk (`--allow-chunks`).
const CHUNK_ROWS: usize = 1_000;

/// What a chunked load has published so far.
struct Chunked {
    /// The rows to publish in all (for the failure text).
    rows: u64,
    written: u64,
    unchanged: u64,
}

/// A test switch, not a user option: `DATUMESH_TEST_FAIL_CHUNK=<n>` makes the n-th chunk (1-based) of a chunked load
/// fail before it is published.
#[cfg(feature = "test-switches")]
fn test_fail_chunk() -> Option<usize> {
    std::env::var("DATUMESH_TEST_FAIL_CHUNK").ok()?.trim().parse().ok()
}

#[cfg(not(feature = "test-switches"))]
fn test_fail_chunk() -> Option<usize> {
    None
}

/// Publishes the body file `CHUNK_ROWS` lines at a time (`--allow-chunks`): the function line (and the catalogue line)
/// with the first chunk only. A failure part way leaves the chunks before it published; the rerun finishes the load,
/// the rows already written being left out as unchanged.
#[allow(clippy::too_many_arguments)]
fn publish_chunks(
    config: &Config,
    a: &Args,
    plan: &Plan,
    target: &Target,
    resolver: Option<&Resolver>,
    header: &dyn Fn(bool) -> Vec<Value>,
    body_path: &Path,
    lines_path: &Path,
    now: &str,
    err: &mut dyn Write,
    sent: &mut Chunked,
) -> Res<()> {
    // The function line only when `--publish`'s name is not bound to this signature already (T9.8).
    let include_function = match (target, resolver) {
        (Target::Publish, Some(r)) => {
            let ours = plan.signature();
            match r.bound_signature(&plan.function) {
                None => true,
                Some(theirs) if jcs(&theirs) == jcs(&ours) => false,
                Some(theirs) => {
                    return refused(format!(
                        "{} is bound to another signature: the flags and the mapping give {}, the bound one is {}; a name is never rebound unasked",
                        plan.function,
                        jcs(&ours),
                        jcs(&theirs)
                    ));
                }
            }
        }
        _ => true,
    };
    let fail_at = test_fail_chunk();
    let mut notes: Vec<u8> = Vec::new();
    let mut first_notes: Vec<u8> = Vec::new();
    let mut last_notes: Vec<u8> = Vec::new();
    let mut src = std::io::BufReader::new(File::open(body_path).map_err(io_refused)?);
    let mut done_rows = 0u64;
    let mut chunk = 0usize;
    loop {
        chunk += 1;
        let mut text: Vec<u8> = Vec::new();
        let mut n = 0usize;
        let mut line = Vec::new();
        while n < CHUNK_ROWS {
            line.clear();
            if src.read_until(b'\n', &mut line).map_err(io_refused)? == 0 {
                break;
            }
            text.extend_from_slice(&line);
            n += 1;
        }
        if n == 0 && chunk > 1 {
            break;
        }
        let stopped = |cause: String| {
            ImportError::Refused(format!(
                "import-table: stopped after {done_rows} of {} rows were published (chunks of 1,000); run the same command again to publish the rest. {cause}",
                sent.rows
            ))
        };
        if fail_at == Some(chunk) {
            return Err(stopped("injected fault (DATUMESH_TEST_FAIL_CHUNK)".into()));
        }
        let mut file = BufWriter::new(File::create(lines_path).map_err(io_refused)?);
        if chunk == 1 {
            for v in header(include_function) {
                let mut l = v.to_jcs();
                l.push(b'\n');
                write_finalized(&mut file, &l, now)?;
            }
        }
        write_finalized(&mut file, &text, now)?;
        file.flush().map_err(io_refused)?;
        drop(file);
        match target {
            Target::Folder(folder) => {
                let host = plan.function.split('/').next().unwrap_or_default().to_string();
                let key = a.signing_key.as_ref().map(PathBuf::from);
                let r = crate::files::publish_to_folder(
                    config,
                    folder,
                    &host,
                    key.as_deref(),
                    std::slice::from_ref(&lines_path.to_path_buf()),
                    true,
                    true,
                    &mut notes,
                )
                .map_err(|e| stopped_or_plain(chunk, done_rows, sent.rows, e.to_string()))?;
                // The publisher's notes (a unit's description, the folder's check) are said for the first chunk and
                // the last one, and not at all when the load stops.
                if chunk == 1 {
                    first_notes = std::mem::take(&mut notes);
                } else {
                    last_notes = std::mem::take(&mut notes);
                }
                sent.written += field_count(&r, "versions");
                sent.unchanged += field_count(&r, "unchanged");
            }
            _ => {
                let r = resolver.expect("a resolver for --publish");
                let p = r
                    .publish_cells(lines_path)
                    .map_err(|e| stopped_or_plain(chunk, done_rows, sent.rows, e.to_string()))?;
                sent.written += p.counts.versions as u64;
            }
        }
        done_rows += n as u64;
        if n < CHUNK_ROWS {
            break;
        }
    }
    err.write_all(&first_notes).and_then(|()| err.write_all(&last_notes)).map_err(io_refused)
}

/// A failure of the first chunk has published nothing: the plain refusal; later, the "stopped after" text.
fn stopped_or_plain(chunk: usize, done: u64, of: u64, cause: String) -> ImportError {
    if chunk == 1 {
        ImportError::Refused(format!("import-table: {cause}"))
    } else {
        ImportError::Refused(format!(
            "import-table: stopped after {done} of {of} rows were published (chunks of 1,000); run the same command again to publish the rest. {cause}"
        ))
    }
}

/// Writes `bytes` to `w`, with the stamp's JSON form replaced by `now` (the run's instant, read after the rows).
fn write_finalized(w: &mut dyn Write, bytes: &[u8], now: &str) -> Res<()> {
    let mut rest = bytes;
    while let Some(at) = rest.windows(STAMP_JCS.len()).position(|x| x == STAMP_JCS) {
        w.write_all(&rest[..at]).map_err(io_refused)?;
        w.write_all(now.as_bytes()).map_err(io_refused)?;
        rest = &rest[at + STAMP_JCS.len()..];
    }
    w.write_all(rest).map_err(io_refused)
}

/// The header lines, then the body file's lines, into `lines`, with the stamp filled in.
fn write_lines(lines: &Path, header: &[Value], body: &Path, now: &str) -> Res<()> {
    let mut file = BufWriter::new(File::create(lines).map_err(io_refused)?);
    for v in header {
        let mut line = v.to_jcs();
        line.push(b'\n');
        write_finalized(&mut file, &line, now)?;
    }
    let mut src = std::io::BufReader::new(File::open(body).map_err(io_refused)?);
    let mut line = Vec::new();
    loop {
        line.clear();
        if src.read_until(b'\n', &mut line).map_err(io_refused)? == 0 {
            break;
        }
        write_finalized(&mut file, &line, now)?;
    }
    file.flush().map_err(io_refused)
}

/// The report's members as the borrowed pairs `obj` takes.
fn report_refs(report: &[(String, Value)]) -> Vec<(&str, Value)> {
    report.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()
}

/// A count of a report (a decimal string, as the files report gives it).
fn field_count(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_str).and_then(|x| x.parse().ok()).unwrap_or(0)
}

/// A source's failure as the command says it: `E_SOURCE_UNAVAILABLE` with its detail word, or a database's own words.
fn unavailable_text(detail: &str, message: &str) -> String {
    if detail == "db" {
        message.to_string()
    } else {
        format!("E_SOURCE_UNAVAILABLE {detail}: {message}")
    }
}

fn source_refused(e: SourceError) -> ImportError {
    match e {
        SourceError::Unavailable { detail, message } => {
            ImportError::Refused(format!("import-table: {}", unavailable_text(detail, &message)))
        }
        SourceError::Budget(part) => ImportError::Refused(format!("import-table: the request budget ran out ({part})")),
        SourceError::ReadOnly => ImportError::Refused("import-table: a table is read-only".into()),
    }
}

/// The refusal text when `rows` need more than `free` bytes (None: fits, or the free memory is unknown).
fn memory_refusal(rows: u64, free: Option<u64>) -> Option<String> {
    let free = free?;
    let need = rows.saturating_mul(BYTES_A_ROW);
    (need > free).then(|| {
        format!(
            "import-table: {rows} rows need about {:.1} GB of memory, {:.1} GB is free; split the table, or load it in chunks with --allow-chunks",
            need as f64 / 1e9,
            free as f64 / 1e9
        )
    })
}

/// A file's first number (None when the file is missing, unreadable or says `max`).
#[cfg(target_os = "linux")]
fn first_number(path: &str) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.split_whitespace().next()?.parse().ok()
}

/// The value of `key` in a `memory.stat` text.
#[cfg(target_os = "linux")]
fn stat_value(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' ')?.trim().parse().ok())
}

/// Bytes free to this process: the container's memory limit less its use (cgroup v2, else v1; the use leaves out
/// `inactive_file`, page cache the kernel takes back before it kills anything), else `MemAvailable`. None where it
/// cannot be read, and on other systems than Linux: the check is skipped.
fn free_memory() -> Option<u64> {
    // A test switch, not a user option: the free memory the refusal sees.
    #[cfg(feature = "test-switches")]
    if let Some(n) = std::env::var("DATUMESH_TEST_FREE_MEMORY").ok().and_then(|v| v.trim().parse().ok()) {
        return Some(n);
    }
    system_free_memory()
}

#[cfg(target_os = "linux")]
fn system_free_memory() -> Option<u64> {
    let stat = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    if let (Some(max), Some(cur)) =
        (first_number("/sys/fs/cgroup/memory.max"), first_number("/sys/fs/cgroup/memory.current"))
    {
        let cache = stat_value(&stat("/sys/fs/cgroup/memory.stat"), "inactive_file").unwrap_or(0);
        return Some(max.saturating_sub(cur.saturating_sub(cache)));
    }
    if let (Some(limit), Some(used)) = (
        first_number("/sys/fs/cgroup/memory/memory.limit_in_bytes"),
        first_number("/sys/fs/cgroup/memory/memory.usage_in_bytes"),
    ) {
        // v1 reports "no limit" as about 2^63: none.
        if limit < (1u64 << 60) {
            let cache = stat_value(&stat("/sys/fs/cgroup/memory/memory.stat"), "total_inactive_file").unwrap_or(0);
            return Some(limit.saturating_sub(used.saturating_sub(cache)));
        }
    }
    let kb = std::fs::read_to_string("/proc/meminfo")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok())?;
    Some(kb * 1024)
}

#[cfg(not(target_os = "linux"))]
fn system_free_memory() -> Option<u64> {
    None
}

/// Removes what a run wrote that is not its output: a refused run writes nothing.
fn cleanup(body: &Path, lines: &Path, target: &Target) {
    let _ = std::fs::remove_file(body);
    let _ = std::fs::remove_file(lines);
    if let Target::Out(o) = target {
        let _ = std::fs::remove_file(format!("{}.partial", o.display()));
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    #[test]
    fn refuses_only_above_what_is_free() {
        assert_eq!(memory_refusal(1000, None), None);
        assert_eq!(memory_refusal(1000, Some(1000 * BYTES_A_ROW)), None);
        let t = memory_refusal(450_000, Some(2_400_000_000)).expect("refused");
        assert_eq!(t, "import-table: 450000 rows need about 3.7 GB of memory, 2.4 GB is free; split the table, or load it in chunks with --allow-chunks");
    }
}
