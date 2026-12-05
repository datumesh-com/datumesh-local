//! Helpers of the table-import tests (CONTRACT-table-import.md, T9 "The command as tested"): the fixture table shaped
//! like the publishing trial's (P2: `co2.csv` / `co2.sqlite`, country, year, million tonnes), the flags the trial's
//! agents needed, SQLite and PostgreSQL copies of the table built from the CSV, and readers of the command's output.
//!
//! The command (T1, T2b, T2c; the implementer follows the contract, nothing here exists before the feature):
//!
//! ```text
//! datumesh [--home <dir>] import-table <source> [--query <SELECT>] [--password-file <file>]
//!     (--own | --relayed-from <name> <url> [--retrieved <instant>])
//!     [--map <mapping.json>] [--function <name>] [--key <arg>=<column>[:<type>]]... [--value <column>[:<type>]]
//!     [--unit <unit>] [--licence <id>] [--summary <text>] [--attribution <text>] [--description <text>]
//!     [--label <text>] [--asof <column|instant>] [--bound <instant>]
//!     [--out <file.jsonl> | --publish | --to-folder <dir> [--signing-key <file>]]
//!     [--where <filter>] [--limit <n>] [--skip-bad] [--dry-run]
//! ```

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use datumesh_core::json::{self, Value};

use crate::files_host::{dm, jcs};

/// The trial's function name, under the files host of the tests.
pub const CO2: &str = "example.org/co2/annual";
/// The same function in the local namespace (`--publish` publishes under `local/` only).
pub const CO2_LOCAL: &str = "local/co2/annual";
pub const CO2_LOCAL_FULL: &str = "local.invalid/co2/annual";

/// The unit the trial's table is imported with. Today's list (units.md, spec-0.7.1) has no `Mt`: the proposal that adds
/// it (PROPOSAL-units-year-integer.md 1) is not decided, so these tests use `1`, a unit today's list has. **This is the
/// seam:** when the list gains `Mt`, this constant (and `co2-map.json`'s `returns.unit`) becomes `"Mt"`, and nothing
/// else in the tests changes.
pub const TRIAL_UNIT: &str = "1";
/// The type of the `year` key: `string`, as 38 of the trial's runs chose. The typed year (the same proposal, 2) is not
/// decided; when it is, this becomes `"year"`.
pub const YEAR_TYPE: &str = "string";

/// The trial's instant (the runs' `tx` and `asof`, 28 Nov 2026): a fixed history import, so the lines are the same at
/// every run.
pub const T0: &str = "2026-11-28T00:00:00.000000Z";
/// Later than any clock these tests run under.
pub const FUTURE: &str = "2099-01-01T00:00:00.000000Z";

/// The trial's source: Our World in Data (the `about` table's source and attribution).
pub const SOURCE_NAME: &str = "ourworldindata.org";
pub const SOURCE_URL: &str = "https://github.com/owid/co2-data";
pub const ATTRIBUTION: &str = "Our World in Data, based on the Global Carbon Budget (Global Carbon Project).";
pub const SUMMARY: &str = "Annual CO2 emissions, in million tonnes of CO2 a year (total, excluding land-use change).";
pub const LABEL: &str = "annual CO2 emissions";
pub const DESCRIPTION: &str = "Annual CO2 emissions of a country or the World, in million tonnes of CO2 a year (total, excluding land-use change). Source: Our World in Data, CO2 and Greenhouse Gas Emissions, https://github.com/owid/co2-data (column co2).";

/// The receipt summary the trial's flags give: the summary text, a space, the attribution text (T2c).
pub fn trial_summary() -> String {
    format!("{SUMMARY} {ATTRIBUTION}")
}

/// The fixture's rows: (country, year, the CSV's text of the value, its canonical form).
pub const ROWS: &[(&str, &str, &str, &str)] = &[
    ("South Africa", "2022", "423.617", "423.617"),
    ("South Africa", "2023", "442.750", "442.75"),
    ("South Africa", "2024", "466.270", "466.27"),
    ("Germany", "2015", "798.771", "798.771"),
    ("Germany", "2024", "573.925", "573.925"),
    ("China", "2024", "12401.106", "12401.106"),
    ("India", "2008", "1491.020", "1491.02"),
    ("World", "2000", "25507.824", "25507.824"),
    ("World", "2001", "25681.363", "25681.363"),
    ("World", "2002", "26252.637", "26252.637"),
    ("World", "2003", "27640.973", "27640.973"),
    ("World", "2004", "28609.527", "28609.527"),
];
/// How many of the CSV's values are not canonical (trailing zeros: 442.750, 466.270, 1491.020).
pub const CSV_NORMALISED: usize = 3;

pub fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/table-import").join(name)
}

pub fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The trial's description by flags (no `--map`), relayed from Our World in Data, at the fixed instant `T0`.
pub fn trial_flags(function: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![
        "--function".into(),
        function.into(),
        "--key".into(),
        "country=country:string".into(),
        "--key".into(),
        format!("year=year:{YEAR_TYPE}"),
        "--value".into(),
        "co2_mt:number".into(),
        "--unit".into(),
        TRIAL_UNIT.into(),
        "--licence".into(),
        "CC-BY-4.0".into(),
        "--summary".into(),
        SUMMARY.into(),
        "--attribution".into(),
        ATTRIBUTION.into(),
        "--label".into(),
        LABEL.into(),
        "--description".into(),
        DESCRIPTION.into(),
        "--asof".into(),
        T0.into(),
        "--bound".into(),
        T0.into(),
    ];
    v.extend(relayed());
    v
}

/// The same flags without the whose-data flag (neither `--own` nor `--relayed-from`).
pub fn trial_flags_unowned(function: &str) -> Vec<String> {
    let mut v = trial_flags(function);
    let at = v.iter().position(|a| a == "--relayed-from").unwrap();
    v.drain(at..at + 3);
    v
}

/// The same flags with times left to the run (no `--asof`, no `--bound`).
pub fn trial_flags_now(function: &str) -> Vec<String> {
    let mut v = trial_flags(function);
    for flag in ["--asof", "--bound"] {
        let at = v.iter().position(|a| a == flag).unwrap();
        v.drain(at..at + 2);
    }
    v
}

pub fn relayed() -> Vec<String> {
    vec!["--relayed-from".into(), SOURCE_NAME.into(), SOURCE_URL.into()]
}

/// Replaces the value of `flag` in `args` (the word after it).
pub fn set_flag(args: &mut [String], flag: &str, value: &str) {
    let at = args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} in {args:?}"));
    args[at + 1] = value.to_string();
}

/// Removes `flag` and its value from `args`.
pub fn drop_flag(args: &mut Vec<String>, flag: &str) {
    let at = args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} in {args:?}"));
    args.drain(at..at + 2);
}

/// `datumesh --home <home> import-table <source> <args>...`
pub fn import(home: &Path, source: &str, args: &[String]) -> (i32, String, String) {
    let mut all: Vec<&str> = vec!["import-table", source];
    all.extend(args.iter().map(String::as_str));
    dm(home, &all)
}

/// `args` followed by `--out <out>`.
pub fn with_out(args: &[String], out: &Path) -> Vec<String> {
    let mut v = args.to_vec();
    v.extend(["--out".to_string(), path_str(out)]);
    v
}

/// The report: the JSON line on stdout that has `written` (T9.4).
pub fn import_report(out: &str) -> Value {
    let line = out
        .lines()
        .filter(|l| l.starts_with('{'))
        .find(|l| l.contains("\"written\""))
        .unwrap_or_else(|| panic!("a report line on stdout: {out}"));
    json::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{e}: {line}"))
}

/// A count of the report (a decimal string, as the files report's counts).
pub fn count(report: &Value, k: &str) -> usize {
    let v = report.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} in {}", jcs(report)));
    v.parse().unwrap_or_else(|_| panic!("{k} is a decimal count: {v}"))
}

/// The lines of a publish-lines file, each parsed.
pub fn read_lines(path: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| json::parse(l.as_bytes()).unwrap_or_else(|e| panic!("{e}: {l}")))
        .collect()
}

/// The raw text lines of a file.
pub fn raw_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap().lines().map(str::to_string).collect()
}

pub fn cells(lines: &[Value]) -> Vec<&Value> {
    lines.iter().filter(|l| l.get("cell").is_some()).collect()
}

pub fn function_lines(lines: &[Value]) -> Vec<&Value> {
    lines.iter().filter(|l| l.get("function").is_some()).collect()
}

pub fn catalog_lines(lines: &[Value]) -> Vec<&Value> {
    lines.iter().filter(|l| l.get("catalog").is_some()).collect()
}

/// A typed scalar's lexical value, `{"type": .., "value": ..}`.
pub fn scalar(v: &Value) -> (String, String) {
    let t = v.get("type").and_then(Value::as_str).unwrap_or_else(|| panic!("a type in {}", jcs(v)));
    let x = v.get("value").and_then(Value::as_str).unwrap_or_else(|| panic!("a value in {}", jcs(v)));
    (t.to_string(), x.to_string())
}

/// A cell line's argument `k` (its lexical value).
pub fn arg(cell_line: &Value, k: &str) -> String {
    let a = cell_line.get("cell").and_then(|c| c.get("args")).and_then(|a| a.get(k));
    scalar(a.unwrap_or_else(|| panic!("argument {k} in {}", jcs(cell_line)))).1
}

/// A cell line's value (its lexical form).
pub fn value_of(cell_line: &Value) -> String {
    scalar(cell_line.get("value").unwrap_or_else(|| panic!("a value in {}", jcs(cell_line)))).1
}

pub fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} in {}", jcs(v))).to_string()
}

/// The cell line of (country, year).
pub fn cell_for<'a>(lines: &'a [Value], country: &str, year: &str) -> &'a Value {
    cells(lines)
        .into_iter()
        .find(|c| arg(c, "country") == country && arg(c, "year") == year)
        .unwrap_or_else(|| panic!("a cell for {country} {year}"))
}

/// A CSV file written in `dir` from its text.
pub fn write_csv(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

/// The fixture's CSV with one value changed (country, year, new text).
pub fn csv_with(country: &str, year: &str, new_value: &str) -> String {
    let mut out = String::from("country,year,co2_mt\n");
    for (c, y, v, _) in ROWS {
        let v = if *c == country && *y == year { new_value } else { v };
        out.push_str(&format!("{c},{y},{v}\n"));
    }
    out
}

/// The SQLite copy of the trial's table, as the trial's `co2.sqlite`: `co2_annual(country TEXT, year INTEGER, co2_mt
/// REAL)` (so the values are binary floating point and the years integers) and its `about` table.
pub fn co2_sqlite(dir: &Path) -> PathBuf {
    let p = dir.join("co2.sqlite");
    let c = rusqlite::Connection::open(&p).unwrap();
    c.execute_batch(
        "CREATE TABLE co2_annual (country TEXT NOT NULL, year INTEGER NOT NULL, co2_mt REAL);
         CREATE TABLE about (key TEXT PRIMARY KEY, value TEXT);
         INSERT INTO about VALUES
           ('source', 'Our World in Data, CO2 and Greenhouse Gas Emissions, https://github.com/owid/co2-data (column co2), fetched 2026-11-28'),
           ('licence', 'CC BY 4.0, https://creativecommons.org/licenses/by/4.0/'),
           ('attribution', 'Our World in Data, based on the Global Carbon Budget (Global Carbon Project)'),
           ('columns', 'co2_annual(country, year, co2_mt): one row per country and year; co2_mt in million tonnes');",
    )
    .unwrap();
    for (country, year, text, _) in ROWS {
        let v: f64 = text.parse().unwrap();
        let y: i64 = year.parse().unwrap();
        c.execute("INSERT INTO co2_annual VALUES (?1, ?2, ?3)", rusqlite::params![country, y, v]).unwrap();
    }
    p
}

pub const CO2_QUERY: &str = "SELECT country, year, co2_mt FROM co2_annual ORDER BY rowid";

/// `sqlite:<path>`
pub fn sqlite_source(p: &Path) -> String {
    format!("sqlite:{}", p.display())
}

/// The SHA-256 of a file's bytes, lowercase hex.
pub fn sha256_file(p: &Path) -> String {
    datumesh_core::sha256_hex(&std::fs::read(p).unwrap())
}

/// The dry run's `describe` line (T9.6): the JSON line on stdout with the member `describe`.
pub fn describe_of(out: &str) -> Value {
    let line = out
        .lines()
        .find(|l| l.starts_with("{\"describe\""))
        .unwrap_or_else(|| panic!("a describe line on stdout: {out}"));
    let v = json::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{e}: {line}"));
    v.get("describe").cloned().unwrap()
}

pub fn strings_of(v: &Value, k: &str) -> Vec<String> {
    match v.get(k) {
        Some(Value::Array(a)) => a.iter().map(|x| x.as_str().unwrap().to_string()).collect(),
        other => panic!("{k}: an array of strings, not {other:?}"),
    }
}

/// The first line of stderr (a usage error's message; the usage text may follow).
pub fn first_line(err: &str) -> &str {
    err.lines().next().unwrap_or("")
}

/// Whether an instant is in the canonical form (3.3): `YYYY-MM-DDTHH:MM:SS.ffffffZ`.
pub fn is_instant(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 27
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
        && b[26] == b'Z'
        && b.iter().enumerate().all(|(i, c)| [4, 7, 10, 13, 16, 19, 26].contains(&i) || c.is_ascii_digit())
}

/// Now, as an instant (to bracket a run's clock).
pub fn now_instant() -> String {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    let secs = d.as_secs() as i64;
    let micros = d.subsec_micros();
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{micros:06}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}
