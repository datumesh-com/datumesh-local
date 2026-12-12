//! The unit list of spec-0.7.3 (units.md), shipped with the command (CONTRACT-units-year-integer.md 6.4, items 1 to 4).
//!
//! `defaults/units.md` is a copy of the spec's units.md, embedded at build time. Its fenced `units-*` blocks are the
//! list (727 strings); the meanings come from the tables of sections 2.2, 2.3 and 2.6, and for the SI block from the
//! prefix and atom tables of section 2.5. Nothing here reads the network or the home's files, except `--path`, which
//! writes the embedded text into the home.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use datumesh_core::json::Value;

use crate::Error;

/// The spec's units.md as this package carries it.
pub const UNITS_MD: &str = include_str!("../defaults/units.md");

/// One unit of the list: its string, its meaning, and the group (the tag of its `units-*` block).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub unit: String,
    pub meaning: String,
    pub group: String,
}

/// The list, parsed once from [`UNITS_MD`], in the order of the file.
pub fn list() -> &'static [Unit] {
    static LIST: OnceLock<Vec<Unit>> = OnceLock::new();
    LIST.get_or_init(|| parse(UNITS_MD))
}

/// The meaning of a listed unit, if it is listed.
pub fn meaning(unit: &str) -> Option<&'static str> {
    list().iter().find(|u| u.unit == unit).map(|u| u.meaning.as_str())
}

/// Whether a unit is on the list.
pub fn is_listed(unit: &str) -> bool {
    list().iter().any(|u| u.unit == unit)
}

/// The units of the list that are newer than spec-0.7.1: the blocks spec-0.7.3 added, and `ppm` and `ppb`.
pub fn newer_than_071(unit: &str) -> bool {
    list().iter().any(|u| u.unit == unit && matches!(u.group.as_str(), "si" | "tonne" | "time" | "fixed"))
        || matches!(unit, "ppm" | "ppb")
}

fn parse(text: &str) -> Vec<Unit> {
    let mut units: Vec<(String, String)> = Vec::new();
    let mut tables: BTreeMap<String, String> = BTreeMap::new();
    let mut prefixes: BTreeMap<String, String> = BTreeMap::new();
    let mut atoms: BTreeMap<String, String> = BTreeMap::new();
    let mut block: Option<String> = None;
    let mut currency_blocks = 0;
    let mut section = String::new();
    let mut table_kind = "";
    let mut in_list_section = true;
    for line in text.lines() {
        if let Some(tag) = line.strip_prefix("```units-") {
            currency_blocks += usize::from(tag == "currency");
            let group = if tag == "currency" && currency_blocks == 2 { "currency-withdrawn" } else { tag };
            block = Some(group.to_string());
            continue;
        }
        if line.starts_with("```") {
            block = None;
            continue;
        }
        if let Some(group) = &block {
            units.extend(line.split_whitespace().map(|u| (u.to_string(), group.clone())));
            continue;
        }
        if line.starts_with("### ") {
            section = line.to_string();
            in_list_section = !line.starts_with("### 2.7");
            table_kind = "";
            continue;
        }
        if !in_list_section || !line.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.contains(&"Prefix") {
            table_kind = "prefix";
            continue;
        }
        if cells.contains(&"Atom") {
            table_kind = "atom";
            continue;
        }
        if section.starts_with("### 2.5") {
            // Prefix and atom tables: a backticked symbol cell, then its name.
            for i in 1..cells.len().saturating_sub(1) {
                if let Some(sym) = wrapped(cells[i]) {
                    let name = cells[i + 1].to_string();
                    match table_kind {
                        "prefix" => drop(prefixes.insert(sym.to_string(), name)),
                        "atom" => drop(atoms.insert(sym.to_string(), name)),
                        _ => {}
                    }
                }
            }
            continue;
        }
        if !(section.starts_with("### 2.2") || section.starts_with("### 2.3") || section.starts_with("### 2.6")) {
            continue;
        }
        // Meaning tables: the first cell is one symbol or a comma-separated list of symbols.
        if cells.len() < 3 {
            continue;
        }
        let symbols: Vec<&str> =
            cells[1].split(',').map(|p| wrapped(p.trim())).collect::<Option<Vec<_>>>().unwrap_or_default();
        for sym in symbols {
            tables.entry(sym.to_string()).or_insert_with(|| cells[2].to_string());
        }
    }
    units
        .into_iter()
        .map(|(unit, group)| {
            let meaning = meaning_of(&unit, &group, &tables, &prefixes, &atoms);
            Unit { unit, meaning, group }
        })
        .collect()
}

/// The text inside one pair of backticks, if the whole text is one.
fn wrapped(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('`')?.strip_suffix('`')?;
    (!inner.is_empty() && !inner.contains('`')).then_some(inner)
}

fn meaning_of(
    unit: &str,
    group: &str,
    tables: &BTreeMap<String, String>,
    prefixes: &BTreeMap<String, String>,
    atoms: &BTreeMap<String, String>,
) -> String {
    if let Some(m) = tables.get(unit) {
        return m.clone();
    }
    match group {
        "currency" => "currency code (ISO 4217)".into(),
        "currency-withdrawn" => "withdrawn currency code (ISO 4217), kept for historical reference rates".into(),
        "si" => {
            if let Some(atom) = atoms.get(unit) {
                return atom.clone();
            }
            // The longest prefix whose rest is an atom: `kg` is `k` and `g`, `daHz` is `da` and `Hz`.
            let mut best: Option<(usize, String)> = None;
            for (sym, name) in prefixes {
                if let (Some(rest), true) = (unit.strip_prefix(sym.as_str()), !sym.is_empty()) {
                    if let Some(atom) = atoms.get(rest) {
                        if best.as_ref().is_none_or(|(len, _)| sym.len() > *len) {
                            best = Some((sym.len(), format!("{name}{atom}")));
                        }
                    }
                }
            }
            best.map(|(_, m)| m).unwrap_or_else(|| "SI unit with a prefix".into())
        }
        _ => "unit of the list".into(),
    }
}

/// The units matching a query: every unit when there is none; otherwise the units whose string or meaning contains
/// the query, case-insensitively.
pub fn matching(query: Option<&str>) -> Vec<&'static Unit> {
    let q = query.map(|q| q.trim().to_lowercase());
    list()
        .iter()
        .filter(|u| match &q {
            None => true,
            Some(q) => u.unit.to_lowercase().contains(q.as_str()) || u.meaning.to_lowercase().contains(q.as_str()),
        })
        .collect()
}

/// The listed spellings that differ from `unit` only in case (`Ml`: `ML`, `mL`), in the order of the list.
pub fn case_matches(unit: &str) -> Vec<&'static str> {
    let l = unit.to_lowercase();
    list().iter().filter(|u| u.unit != unit && u.unit.to_lowercase() == l).map(|u| u.unit.as_str()).collect()
}

/// `"ML"` and `"mL"`: spellings quoted, joined for a sentence.
pub fn quoted_or(spellings: &[&str]) -> String {
    let q: Vec<String> = spellings.iter().map(|s| format!("\"{s}\"")).collect();
    match q.split_last() {
        Some((last, head)) if !head.is_empty() => format!("{} or {last}", head.join(", ")),
        _ => q.join(""),
    }
}

/// The text of `datumesh units` for a set of units: one line each, the unit then its meaning.
pub fn text_of(units: &[&Unit]) -> String {
    units.iter().map(|u| format!("{:<8} {}\n", u.unit, u.meaning)).collect()
}

/// The JSON of `datumesh units --json`: an array of `{"unit", "meaning", "group"}`.
pub fn json_of(units: &[&Unit]) -> Value {
    Value::Array(
        units
            .iter()
            .map(|u| {
                Value::Object(vec![
                    ("group".into(), Value::String(u.group.clone())),
                    ("meaning".into(), Value::String(u.meaning.clone())),
                    ("unit".into(), Value::String(u.unit.clone())),
                ])
            })
            .collect(),
    )
}

/// Writes the embedded units.md to `dir/units.md` when that file is absent or differs, and returns its path.
pub fn write_to(dir: &Path) -> Result<std::path::PathBuf, Error> {
    std::fs::create_dir_all(dir).map_err(|e| Error::Request(format!("{}: {e}", dir.display())))?;
    let path = dir.join("units.md");
    if std::fs::read_to_string(&path).map(|t| t != UNITS_MD).unwrap_or(true) {
        std::fs::write(&path, UNITS_MD).map_err(|e| Error::Request(format!("{}: {e}", path.display())))?;
    }
    Ok(path)
}

/// The lines `publish` prints for the units and types a set of publish lines uses: the meaning of every unit it
/// accepted, then, when a unit or type is newer than spec-0.7.1, the minimum reader; and a warning for a number in
/// `a` or `mo` on an argument named like a year.
pub fn publish_notes(lines: &[Value]) -> Vec<String> {
    let mut used: BTreeMap<String, ()> = BTreeMap::new();
    let mut newer_type = false;
    let mut newer_unit = false;
    let mut notes = Vec::new();
    for line in lines {
        for name_key in ["function", "formula"] {
            let Some(name) = line.get(name_key).and_then(Value::as_str) else { continue };
            let Some(sig) = line.get("signature").or_else(|| line.get("descriptor")) else { continue };
            let sig = match sig {
                Value::String(text) => match datumesh_core::json::parse(text.as_bytes()) {
                    Ok(v) => v,
                    Err(_) => continue,
                },
                other => other.clone(),
            };
            let mut found = Vec::new();
            collect_units_and_types(&sig, &mut found);
            for (unit, ty) in found {
                if let Some(u) = unit {
                    if is_listed(&u) {
                        used.insert(u.clone(), ());
                    }
                    newer_unit |= newer_than_071(&u);
                }
                newer_type |= matches!(ty.as_deref(), Some("integer" | "year" | "month"));
            }
            notes.extend(year_warnings(name, &sig));
        }
    }
    for unit in used.keys() {
        if let Some(m) = meaning(unit) {
            notes.push(format!("unit {unit}: {m}"));
        }
    }
    if newer_type || newer_unit {
        notes.push(
            "minimum reader: spec-0.7.3 (datumesh-local 0.6.0 and later read a unit or type this descriptor uses; \
             earlier readers refuse year, integer, month and the units newer than spec-0.7.1)"
                .into(),
        );
    }
    notes
}

/// The (unit, type) pairs of a signature: the return's and every argument's.
fn collect_units_and_types(sig: &Value, out: &mut Vec<(Option<String>, Option<String>)>) {
    let mut push = |v: &Value| {
        let unit = match v.get("unit") {
            Some(Value::String(s)) => Some(s.clone()),
            _ => None,
        };
        let ty = v.get("type").and_then(Value::as_str).map(str::to_string);
        if unit.is_some() || ty.is_some() {
            out.push((unit, ty));
        }
    };
    if let Some(r) = sig.get("returns") {
        push(r);
    }
    if let Some(Value::Object(args)) = sig.get("args") {
        for (_, a) in args {
            push(a);
        }
    }
}

/// The warning for a number in `a` or `mo` declared on an argument named like a year (`year`, `yr`, `*_year`).
fn year_warnings(name: &str, sig: &Value) -> Vec<String> {
    let Some(Value::Object(args)) = sig.get("args") else { return Vec::new() };
    args.iter()
        .filter(|(arg, _)| arg == "year" || arg == "yr" || arg.ends_with("_year"))
        .filter(|(_, a)| {
            a.get("type").and_then(Value::as_str) == Some("number")
                && matches!(a.get("unit").and_then(Value::as_str), Some("a" | "mo"))
        })
        .map(|(arg, a)| {
            let unit = a.get("unit").and_then(Value::as_str).unwrap_or_default();
            format!(
                "warning: {name}: argument {arg} is a number in {unit}: a number in {unit} is a duration; a calendar year is the type year"
            )
        })
        .collect()
}

/// Stderr text for a failure's canonical code, when the list or the types can say what was meant (suggestions only:
/// the code stays the spec's, and nothing is accepted from the suggestion).
pub fn hint(message: &str) -> Option<String> {
    if message.contains("E_CANON_UNIT") {
        if let Some(unit) = quoted_after(message, "units.md: ") {
            return Some(unit_hint(&unit));
        }
        if message.contains("a number argument") {
            return Some(
                "a number needs a unit; a calendar year is {\"type\": \"year\", \"valid\": true} (no unit), and a whole \
                 number with no unit is the type \"integer\""
                    .into(),
            );
        }
        return Some("datumesh units lists the units (datumesh units <query>)".into());
    }
    if message.contains("E_CANON_TYPE") {
        let text = quoted_after(message, "type").unwrap_or_default();
        return Some(type_hint(&text));
    }
    if message.contains("E_CANON_NUMBER") {
        let text = quoted_after(message, "number").or_else(|| quoted_after(message, "E_CANON_NUMBER"))?;
        let canonical = canonical_number(&text)?;
        return Some(format!(
            "the canonical spelling is \"{canonical}\"; to publish a table, import-table normalises its numbers: datumesh import-table data.csv --own --function data.example.org/woodland/planted_area --key year=year:year --value planted_ha --unit ha --to-folder site"
        ));
    }
    if message.contains("E_CANON_YEAR") {
        return Some("a year is YYYY from 0001 to 9999, written with four digits, for example \"2024\"".into());
    }
    if message.contains("E_CANON_MONTH") {
        return Some("a month is YYYY-MM, for example \"2024-03\"".into());
    }
    None
}

/// The first `"..."` text after `marker` in a message (the message quotes the offending text with `{:?}`).
fn quoted_after(message: &str, marker: &str) -> Option<String> {
    let at = message.find(marker)? + marker.len();
    let rest = &message[at..];
    let start = rest.find('"')? + 1;
    let mut out = String::new();
    let mut chars = rest[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next()?),
            '"' => return Some(out),
            c => out.push(c),
        }
    }
    None
}

fn canonical_number(text: &str) -> Option<String> {
    if !text.contains('.') {
        return None;
    }
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    (trimmed != text).then(|| trimmed.to_string())
}

fn unit_hint(unit: &str) -> String {
    let u = unit.trim();
    let lower = u.to_lowercase();
    let list_hint = "datumesh units lists them (with `datumesh units <query>`)";
    if lower == "year" || lower == "calendar year" {
        return format!("a calendar year is {{\"type\": \"year\", \"valid\": true}}, not a unit; {list_hint}");
    }
    let aliases: &[(&str, &str)] = &[
        ("tonne", "t"),
        ("megatonne", "Mt"),
        ("million tonnes", "Mt"),
        ("yr", "a"),
        ("%", "percent"),
        ("cel", "degC"),
        ("dimensionless", "1"),
        ("unitless", "1"),
        ("none", "1"),
        ("ratio", "1"),
    ];
    if let Some((_, to)) = aliases.iter().find(|(from, _)| *from == lower) {
        return format!("use \"{to}\" ({list_hint})");
    }
    if let Some(exact) = list().iter().find(|x| x.unit.to_lowercase() == lower) {
        return format!("use \"{}\" ({list_hint})", exact.unit);
    }
    // A listed unit with a substance or a label after it: the unit, and the substance in the function's label.
    if let Some(first) = u.split_whitespace().next().filter(|f| *f != u && is_listed(f)) {
        return format!("use \"{first}\" and name the substance in the function's label ({list_hint})");
    }
    // A rate or a period: the numerator, and the key carries the period.
    if let Some(num) = u
        .split('/')
        .next()
        .filter(|n| *n != u && is_listed(n.trim()))
        .or_else(|| u.split(" per ").next().filter(|n| *n != u && is_listed(n.trim())))
    {
        return format!("use \"{}\" and let the key carry the period ({list_hint})", num.trim());
    }
    // A spelling a few edits away from a listed unit.
    let near =
        list().iter().map(|x| (edit_distance(&x.unit.to_lowercase(), &lower), x.unit.as_str())).min_by_key(|(d, _)| *d);
    if let Some((_, unit)) = near.filter(|(d, _)| *d <= 2) {
        return format!("did you mean \"{unit}\"? ({list_hint})");
    }
    format!("{list_hint}; a unit is listed or it is not written")
}

fn type_hint(text: &str) -> String {
    const TYPES: [&str; 9] = ["number", "string", "boolean", "date", "instant", "blob", "integer", "year", "month"];
    let lower = text.trim().to_lowercase();
    let alias = match lower.as_str() {
        "int" | "i64" | "i32" | "whole" | "count" => Some("integer"),
        "gyear" | "yyyy" => Some("year"),
        "float" | "decimal" | "double" | "real" => Some("number"),
        _ => None,
    };
    let list = TYPES.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(", ");
    match alias.or_else(|| TYPES.iter().find(|t| edit_distance(t, &lower) <= 2).copied()) {
        Some(t) => format!("did you mean \"{t}\"? the types are {list}"),
        None => format!("the types are {list}"),
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != *cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// `datumesh units [query] [--json] [--path]`: the list, its query, its JSON, or the path of the embedded units.md.
pub fn command(
    config_dir: &Path,
    query: &[String],
    json: bool,
    path: bool,
    exact: Option<&str>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32, Error> {
    let io = |e: std::io::Error| Error::Request(e.to_string());
    if path {
        let written = write_to(config_dir)?;
        writeln!(out, "{}", written.display()).map_err(io)?;
        return Ok(0);
    }
    if let Some(spelling) = exact {
        let Some(u) = list().iter().find(|u| u.unit == spelling) else {
            let near = case_matches(spelling);
            let hint = if near.is_empty() { String::new() } else { format!(" (did you mean {}?)", quoted_or(&near)) };
            writeln!(err, "no unit is spelled \"{spelling}\" in units.md{hint}").map_err(io)?;
            return Ok(1);
        };
        if json {
            out.write_all(&json_of(&[u]).to_jcs()).map_err(io)?;
            out.write_all(b"\n").map_err(io)?;
        } else {
            out.write_all(text_of(&[u]).as_bytes()).map_err(io)?;
        }
        return Ok(0);
    }
    let q = (!query.is_empty()).then(|| query.join(" "));
    let units = matching(q.as_deref());
    if units.is_empty() {
        writeln!(err, "no unit matches {:?}", q.unwrap_or_default()).map_err(io)?;
        return Ok(0);
    }
    if json {
        out.write_all(&json_of(&units).to_jcs()).map_err(io)?;
        out.write_all(b"\n").map_err(io)?;
    } else {
        out.write_all(text_of(&units).as_bytes()).map_err(io)?;
    }
    Ok(0)
}
