//! The word `stop(text)` in the program (SPEC 5.5, 5.6, 7.2, 15.7, 15.12; provisional; BRIEF-stop.md). Written from the
//! specification and the brief before the source, NOT compiled or run here. All through the command and the MCP tools in
//! process, on a publisher's home (offline, `local/`), as `recheck.rs` and `computed_slices.rs` do.
//!
//! The world: `local/row(id)` recorded (a = 4, b = 40), `local/gate(id)` = `if row < 10 then row * 2 else stop(TEXT)` (8 for a, a
//! stop for b), `local/above(id)` = `gate + 1` (9 for a), `local/safe(id)` = `otherwise(above, 7)`; `local/flag(line)` recorded
//! (L1 = 0, L2 = 1, L3 = 2, L4 = 1, L5 = 0, no cell for L0) and `local/chk(line)` over L0..L5: 1 for L1 and L5, a stop with
//! TEXT_ONE for L2 and L4, with TEXT_TWO for L3, no value for L0.
//!
//! What these tests fix, from the brief: a person reads `No figure. <text>` and, on the next line, `Stopped at: <cell>` (no such
//! line without a cell); the exit code is that of another fault; the structured content and the text of an MCP answer say it,
//! the text once only; a computed slice's `left_out` has `stops`; `warm` names the stop of a figure that failed; `export` leaves
//! out a kept figure that would stop now and names it; the kept tests of a function take `E_FORMULA_STOP` with and without a
//! text; `recheck` finds no difference in a home where a figure stops; a stop another mesh answered and a local formula read
//! stays a stop; `stop` as an operand is `E_FORMULA_PLACEMENT`.
//!
//! Open in the contract and chosen here (told in the report): the lines are looked for in both streams, standard error and
//! standard output, since the brief says only "on the command line"; `whatif` is checked for the text and the cell anywhere in
//! its answer; the text kept of a test shows in `describe`'s case lines.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "warm_support/mod.rs"]
mod support;
#[path = "support/tools.rs"]
mod tools;

use std::path::PathBuf;
use std::sync::Arc;

use common::{envelope, jsonl, resolver, s, upstream, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};
use tools::{everything, is_error, items, jcs, structured, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const T_LATER: &str = "2026-12-05T10:00:00.000000Z";

const TEXT: &str = "The row is too large: ask local/row";
const TEXT_FOLDER: &str = "The reading is too large: ask n";
const TEXT_ONE: &str = "Row one is missing: ask local/flag";
const TEXT_TWO: &str = "Row two is missing: ask local/flag";

const SIG_ID: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;
const SIG_LINE: &str = r#"{"args": {"line": {"type": "string", "valid": false}}, "order": ["line"], "returns": {"type": "number", "unit": "1"}}"#;
const SIG_CHK: &str = r#"{"args": {"line": {"extent": ["L0", "L1", "L2", "L3", "L4", "L5"], "type": "string", "valid": false}}, "order": ["line"], "returns": {"type": "number", "unit": "1"}}"#;
const GATE_SRC: &str =
    r#"if local/row(id: id) < 10 then local/row(id: id) * 2 else stop("The row is too large: ask local/row")"#;
const CHK_SRC: &str = r#"if local/flag(line: line) = 0 then 1 else (if local/flag(line: line) = 1 then stop("Row one is missing: ask local/flag") else stop("Row two is missing: ask local/flag"))"#;

/// The canonical call of `gate` for `id`, as the cell below says it.
fn gate_cell(id: &str) -> String {
    format!(r#"local.invalid/gate(id: "{id}")"#)
}

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

fn line_of(f: &str, k: &str, id: &str, v: &str, at: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "{f}", "args": {{"{k}": {{"type": "string", "value": "{id}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{at}", "asof": "{at}", "licence": "CC0-1.0", "summary": "A figure."}}"#
    )
}

/// Records one row at `at` (the clock stands there, so rule A holds).
fn put_row(home: &std::path::Path, id: &str, v: &str, at: &str) {
    let mut c = Config::in_dir(home).unwrap();
    c.offline = true;
    let r = Resolver::open_with_clock(c, ManualClock::new(at)).unwrap();
    let tmp = TempDir::new("stop-put");
    let line = line_of("local/row", "id", id, v, at);
    r.publish(&jsonl(&tmp, "v.jsonl", &[&line])).unwrap();
}

fn home(label: &str) -> (TempDir, PathBuf) {
    let dir = TempDir::new(label);
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_stored("local/row", &sig(SIG_ID)).unwrap();
    r.define_stored("local/flag", &sig(SIG_LINE)).unwrap();
    r.define_formula("local/gate", GATE_SRC, &sig(SIG_ID)).unwrap();
    r.define_formula("local/above", "local/gate(id: id) + 1", &sig(SIG_ID)).unwrap();
    r.define_formula("local/safe", "otherwise(local/above(id: id), 7)", &sig(SIG_ID)).unwrap();
    r.define_formula("local/chk", CHK_SRC, &sig(SIG_CHK)).unwrap();
    clock.set(T_PUB);
    let mut lines = vec![line_of("local/row", "id", "a", "4", T_PUB), line_of("local/row", "id", "b", "40", T_PUB)];
    for (l, v) in [("L1", "0"), ("L2", "1"), ("L3", "2"), ("L4", "1"), ("L5", "0")] {
        lines.push(line_of("local/flag", "line", l, v, T_PUB));
    }
    let tmp = TempDir::new(&format!("{label}-rows"));
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    drop(r);
    (dir, home)
}

/// `datumesh --offline <args>` on the home.
fn run(home: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--offline"];
    all.extend_from_slice(args);
    dm(home, &all)
}

/// A person's lines, in either stream: `No figure. <text>` and, right after it, `Stopped at: <cell>`, or no such line at all
/// when there is no cell.
fn assert_lines(out: &str, err: &str, text: &str, cell: Option<&str>) {
    let all: Vec<&str> = err.lines().chain(out.lines()).collect();
    let head = format!("No figure. {text}");
    let i = all.iter().position(|l| *l == head).unwrap_or_else(|| panic!("no line {head:?}:\n{err}\n---\n{out}"));
    match cell {
        Some(c) => {
            let want = format!("Stopped at: {c}");
            assert_eq!(all.get(i + 1).copied(), Some(want.as_str()), "the line after {head:?}:\n{err}\n---\n{out}");
        }
        None => assert!(!all.iter().any(|l| l.starts_with("Stopped at:")), "no cell, no line:\n{err}\n---\n{out}"),
    }
}

fn first_json(out: &str) -> Value {
    let line = out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("no JSON in {out:?}"));
    json::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{e:?}: {line}"))
}

fn assert_stop_member(env: &Value, text: &str, cell: Option<&str>) {
    assert_eq!(s(env, "outcome"), "not_covered", "{}", jcs(env));
    assert_eq!(s(env, "fault"), "E_FORMULA_STOP", "{}", jcs(env));
    let stop = env.get("stop").unwrap_or_else(|| panic!("a stop member in {}", jcs(env)));
    assert_eq!(s(stop, "text"), text);
    assert_eq!(stop.get("cell").and_then(Value::as_str), cell, "{}", jcs(stop));
}

// ---- the command line ------------------------------------------------------------------------------------------------

/// A figure above a check that stops: no figure, the text, the cell below, exit 3 as another fault; the envelope says it.
#[test]
fn get_says_no_figure_with_the_text_and_the_cell_below() {
    let (_d, home) = home("lst-get");
    let (code, out, err) = run(&home, &["get", r#"local/above(id: "b")"#]);
    assert_eq!(code, 3, "{err}");
    assert_lines(&out, &err, TEXT, Some(&gate_cell("b")));
    assert_stop_member(&first_json(&out), TEXT, Some(&gate_cell("b")));
    // The same exit code as a cell with no value.
    let (other, _, _) = run(&home, &["get", r#"local/row(id: "zz")"#]);
    assert_eq!(code, other);
}

/// The cell whose own formula stops names itself; `otherwise` around a figure that stops does not catch it; a good figure says
/// nothing of the kind.
#[test]
fn the_cell_that_stops_names_itself_and_an_otherwise_does_not_catch_it_and_a_good_figure_is_quiet() {
    let (_d, home) = home("lst-get2");
    for call in [r#"local/gate(id: "b")"#, r#"local/safe(id: "b")"#] {
        let (code, out, err) = run(&home, &["get", call]);
        assert_eq!(code, 3, "{call}: {err}");
        assert_lines(&out, &err, TEXT, Some(&gate_cell("b")));
    }
    let (code, out, err) = run(&home, &["get", r#"local/above(id: "a")"#]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(s(first_json(&out).get("receipt").unwrap(), "value"), "9");
    assert!(!out.contains("No figure") && !err.contains("No figure") && !err.contains("Stopped at"), "{out}\n{err}");
}

/// A calculation: with a stop below, the text and the cell; with a stop in its own text, the text and no cell line; the exit
/// code is that of another fault.
#[test]
fn calc_says_no_figure_with_the_cell_when_there_is_one_below_and_without_when_there_is_not() {
    let (_d, home) = home("lst-calc");
    let (code, out, err) = run(&home, &["calc", r#"local.invalid/above(id: "b") + 1"#]);
    assert_lines(&out, &err, TEXT, Some(&gate_cell("b")));
    let (other, _, _) = run(&home, &["calc", "1 / 0"]);
    assert_ne!(code, 0);
    assert_eq!(code, other, "the exit code of another fault");
    let (code, out, err) =
        run(&home, &["calc", r#"if local.invalid/row(id: "a") < 10 then stop("The calculation says no") else 1"#]);
    assert_eq!(code, other, "{err}");
    assert_lines(&out, &err, "The calculation says no", None);
}

/// `whatif`: overrides that make the check fail stop the scenario, with the text and the cell; ones that make it good give the
/// value; several requests under one change answer each; `--json` carries the text too.
#[test]
fn whatif_stops_where_the_check_fails_and_gives_its_value_where_it_is_good() {
    let (_d, home) = home("lst-whatif");
    let (code, out, err) =
        run(&home, &["whatif", r#"local/above(id: "a")"#, "--set", r#"local.invalid/row(id: "a")=40"#]);
    assert_eq!(code, 3, "{err}");
    let all = format!("{err}\n{out}");
    assert!(all.contains(TEXT) && all.contains(&gate_cell("a")), "the text and the cell: {all}");
    let (code, out, err) =
        run(&home, &["whatif", r#"local/above(id: "b")"#, "--set", r#"local.invalid/row(id: "b")=1"#]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("= 3"), "gate 2, above 3: {out}");
    // Several under one change: the first stops, the second is good.
    let (code, out, err) = run(
        &home,
        &[
            "whatif",
            r#"local/above(id: "a")"#,
            r#"local/above(id: "b")"#,
            "--set",
            r#"local.invalid/row(id: "a")=40"#,
            "--set",
            r#"local.invalid/row(id: "b")=1"#,
            "--json",
        ],
    );
    assert_eq!(code, 3, "{err}");
    let all = format!("{err}\n{out}");
    assert!(all.contains(TEXT) && all.contains("local.invalid/gate(id:"), "{all}");
    assert!(out.contains(r#""scenario""#), "the good one is a scenario: {out}");
    // Nothing was kept: the real figure of a is still 9.
    let (code, out, _) = run(&home, &["get", r#"local/above(id: "a")"#]);
    assert_eq!((code, s(first_json(&out).get("receipt").unwrap(), "value")), (0, "9".to_string()));
}

/// A computed slice: the members with a value, and `left_out` with the texts of the stops beside the reasons.
#[test]
fn a_computed_slice_says_which_texts_its_stops_gave() {
    let (_d, home) = home("lst-slice");
    let (code, out, err) = run(&home, &["get", "local/chk(line: *)"]);
    assert_eq!(code, 0, "{err}");
    let v = first_json(&out);
    let members = match v.get("members") {
        Some(Value::Array(a)) => a.len(),
        other => panic!("no members: {other:?}"),
    };
    assert_eq!(members, 2, "L1 and L5: {out}");
    let lo = v.get("left_out").unwrap_or_else(|| panic!("left_out in {out}"));
    let n = |v: Option<&Value>| v.and_then(Value::as_number_text).map(str::to_string);
    assert_eq!(n(lo.get("count")), Some("4".into()), "{out}");
    let reasons = lo.get("reasons").unwrap();
    assert_eq!(n(reasons.get("E_FORMULA_STOP")), Some("3".into()), "{out}");
    assert_eq!(n(reasons.get("not_covered")), Some("1".into()), "{out}");
    let stops = lo.get("stops").unwrap_or_else(|| panic!("stops in {out}"));
    assert_eq!(n(stops.get(TEXT_ONE)), Some("2".into()), "{out}");
    assert_eq!(n(stops.get(TEXT_TWO)), Some("1".into()), "{out}");
}

// ---- MCP ---------------------------------------------------------------------------------------------------------------

fn server(home: &std::path::Path) -> McpServer {
    let mut c = Config::in_dir(home).unwrap();
    c.offline = true;
    McpServer::new(Arc::new(Resolver::open(c).unwrap()))
}

/// A failed answer of a stop: `isError`, the text of the answer has the two lines and says the text once, and the structured
/// content carries the stop.
fn assert_mcp_stop(v: &Value, text: &str, cell: Option<&str>) {
    assert!(is_error(v), "{}", jcs(v));
    let said = items(v).join("\n");
    assert_lines(&said, "", text, cell);
    assert_eq!(said.matches(text).count(), 1, "the text once only: {said}");
    let all = jcs(structured(v));
    assert!(all.contains(text), "the structured content carries the text: {all}");
    if let Some(c) = cell {
        assert!(all.contains(&c.replace('"', "\\\"")), "and the cell: {all}");
    }
}

#[test]
fn mcp_get_calc_and_whatif_say_the_stop_in_the_structure_and_in_the_text() {
    let (_d, home) = home("lst-mcp");
    let srv = server(&home);
    let v = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, tools::q(r#"local/above(id: "b")"#)));
    assert_mcp_stop(&v, TEXT, Some(&gate_cell("b")));
    let env = structured(&v).get("envelope").unwrap_or_else(|| panic!("the envelope: {}", jcs(structured(&v))));
    assert_stop_member(env, TEXT, Some(&gate_cell("b")));
    let v = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, tools::q(r#"local.invalid/above(id: "b") + 1"#)));
    assert_mcp_stop(&v, TEXT, Some(&gate_cell("b")));
    let own = r#"if local.invalid/row(id: "a") < 10 then stop("The calculation says no") else 1"#;
    let v = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, tools::q(own)));
    assert_mcp_stop(&v, "The calculation says no", None);
    let args = format!(
        r#"{{"request":{},"overrides":[{{"cell":{},"value":40}}]}}"#,
        tools::q(r#"local/above(id: "a")"#),
        tools::q(r#"local.invalid/row(id: "a")"#)
    );
    let v = tool(&srv, "whatif", &args);
    assert_mcp_stop(&v, TEXT, Some(&gate_cell("a")));
    // A good figure is no failure and says nothing of stops.
    let v = tool(&srv, "get", &format!(r#"{{"request":{}}}"#, tools::q(r#"local/above(id: "a")"#)));
    assert!(!is_error(&v), "{}", jcs(&v));
    assert!(!everything(&v).contains("No figure"), "{}", everything(&v));
}

// ---- warm --------------------------------------------------------------------------------------------------------------

const TEXT_WARM: &str = "The account is not flagged: ask flag";

/// A home with the class `local/acct` of the warm tests and a method `stoppy` besides: `if this.flag() then this.moves(day) else
/// stop(...)`; a1 is flagged and a2 is not.
fn warm_home(label: &str) -> support::Home {
    let dir = TempDir::new(label);
    let path = publisher_home(dir.path());
    let mut c = Config::in_dir(&path).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    let src = format!(r#"if this.flag() then this.moves(day) else stop("{TEXT_WARM}")"#);
    let sig_day = r#"{"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false, "view": true}}, "order": ["account", "day"], "returns": {"type": "number", "unit": "1"}}"#;
    let method = format!(r#""stoppy": {{"formula": {}, "signature": {sig_day}}}, "#, support::q(&src));
    let text = support::class_text().replacen("\"methods\": {", &format!("\"methods\": {{{method}"), 1);
    r.define_class("local/acct", text.as_bytes()).unwrap_or_else(|e| panic!("define acct: {e:?}"));
    let mut lines = Vec::new();
    for (k, (name, flag)) in [("a1", true), ("a2", false)].iter().enumerate() {
        let f = |m: &str| format!("local/acct/{m}");
        lines.push(support::cell(&f("opened"), &[("account", "string", name)], "number", "1", "CC0-1.0"));
        lines.push(support::cell(
            &f("flag"),
            &[("account", "string", name)],
            "boolean",
            if *flag { "true" } else { "false" },
            "CC0-1.0",
        ));
        for i in 0..40 {
            let v = (i as i64 % 7 + 1) * (k as i64 + 1);
            let day = support::day_n(i);
            lines.push(support::cell(
                &f("moves"),
                &[("account", "string", name), ("day", "date", &day)],
                "number",
                &v.to_string(),
                "CC0-1.0",
            ));
        }
    }
    clock.set(support::T_PUB);
    let tmp = TempDir::new(&format!("{label}-rows"));
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap_or_else(|e| panic!("rows: {e:?}"));
    drop(r);
    support::Home { dir, path, tmp }
}

/// The report of `warm` names the figures that stopped, with the text, and the rest goes on.
#[test]
fn warms_report_names_the_figure_that_stopped_with_its_text() {
    let h = warm_home("lst-warm");
    let file = format!(
        r#"{{"form": "warm-up/1", "days": {{"d": {{"every": "day", "back": "3 days"}}}}, "figures": [{{"name": "stp", "method": "{}/stoppy", "objects": ["a1", "a2"], "dates": "d"}}]}}"#,
        support::ACCT
    );
    let (code, out, _err) = h.warm(&file, "2026-01-30", &[]);
    assert_eq!(code, 1, "{out}");
    let end = support::end_line(&out);
    let failures = support::array(end.get("failures"));
    assert_eq!(failures.len(), 3, "a2 on each of three days: {out}");
    for f in &failures {
        assert_eq!(support::text_of(f.get("entry")), "stp");
        assert!(support::text_of(f.get("reason")).contains(TEXT_WARM), "the reason says the text: {out}");
        let cell = support::text_of(f.get("cell"));
        assert!(cell.contains("stoppy") && cell.contains("a2"), "the full call of the cell that stopped: {out}");
    }
    assert_eq!(support::num(&end, "made"), 3, "a1 on each of three days: {out}");
}

// ---- publish --to-folder -----------------------------------------------------------------------------------------------

/// A computed function one of whose cells stops: that cell is not in the folder, the others are, the warning names the cell
/// and has the two lines, and the exit code is that of an ordinary fault (a function whose every cell divides by zero): a warning, and 0 today.
#[test]
fn publish_to_folder_leaves_out_the_cell_that_stops_and_names_it() {
    let n = "example.org/n";
    let sig = r#"{"args": {"x": {"type": "string", "valid": false}}, "order": ["x"], "returns": {"type": "number", "unit": "1"}}"#;
    let x = |v: &str| format!(r#"{{"x": {{"type": "string", "value": "{v}"}}}}"#);
    let formula = |name: &str, source: &str| {
        format!(
            r#"{{"bound": "{}", "formula": {}, "signature": {sig}, "source": {}}}"#,
            files_host::BOUND,
            files_host::q(name),
            files_host::q(source)
        )
    };
    let tx = files_host::first_tx(&files_host::day(0));
    let data = vec![
        files_host::function_line(n, sig),
        files_host::cell_line(n, &x("u"), &files_host::number("10"), &tx, &tx),
        files_host::cell_line(n, &x("v"), &files_host::number("20"), &tx, &tx),
    ];
    let go = |label: &str, source: &str| {
        let dir = TempDir::new(label);
        let home = publisher_home(dir.path());
        let key = dir.path().join("example.org.key");
        files_host::write_fixed_key(&key);
        let folder = dir.path().join("site");
        let mut lines = data.clone();
        lines.push(formula("example.org/g", source));
        let file = files_host::write_lines(dir.path(), "lines.jsonl", &lines);
        let (code, _out, err) = files_host::publish_to_folder(&home, &folder, Some(&key), &[&file]);
        (dir, folder, code, err)
    };
    let stopping = format!(r#"if example.org/n(x: x) < 15 then example.org/n(x: x) * 2 else stop("{TEXT_FOLDER}")"#);
    let (_d, folder, code, err) = go("lst-folder", &stopping);
    let (_d2, _f2, ordinary, _) =
        go("lst-folder-div", "example.org/n(x: x) / (example.org/n(x: x) - example.org/n(x: x))");
    assert_eq!(code, ordinary, "the exit code is that of an ordinary fault (a warning, and 0 today): {err}");
    let cells: Vec<String> = files_host::snapshot(&folder)
        .into_iter()
        .filter(|(p, _)| p.starts_with("receipts/"))
        .filter_map(|(_, b)| json::parse(&b).ok())
        .filter(|r| r.get("cell").and_then(|c| c.get("fn")).and_then(Value::as_str) == Some("g"))
        .map(|r| s(r.get("cell").unwrap().get("args").unwrap().get("x").unwrap(), "value"))
        .collect();
    assert_eq!(cells, ["u"], "the cell that stops is not in the folder, the other is");
    let jcs_args = r#"example.org/g({"x":{"type":"string","value":"v"}})"#;
    assert!(err.contains(jcs_args), "the warning names the cell as name(JCS of the args): {err}");
    assert_lines("", &err, TEXT_FOLDER, Some(r#"example.org/g(x: "v")"#));
}

// ---- kept tests --------------------------------------------------------------------------------------------------------

/// A function's kept tests take `E_FORMULA_STOP` without a text and with one; both are kept and described.
#[test]
fn the_kept_tests_of_a_function_take_a_stop_with_and_without_a_text() {
    let (_d, home) = home("lst-tests");
    let srv = server(&home);
    let call = r#"local/gate2(id: \"b\")"#;
    let plain = format!(r#"[{{"call":"{call}","expect":{{"fault":"E_FORMULA_STOP"}}}}]"#);
    let with = format!(r#"[{{"call":"{call}","expect":{{"fault":"E_FORMULA_STOP","text":{}}}}}]"#, tools::q(TEXT));
    let v = tools::define_formula(&srv, "local/gate2", GATE_SRC, SIG_ID, Some(&plain));
    assert!(!is_error(&v), "{}", jcs(&v));
    assert_eq!(structured(&v).get("tests").and_then(Value::as_number_text), Some("1"), "{}", jcs(structured(&v)));
    let d = tool(&srv, "describe", r#"{"id":"local/gate2"}"#);
    assert!(everything(&d).contains("E_FORMULA_STOP"), "{}", everything(&d));
    let v = tools::define_formula(&srv, "local/gate3", GATE_SRC, SIG_ID, Some(&with.replace("gate2", "gate3")));
    assert!(!is_error(&v), "{}", jcs(&v));
    assert_eq!(structured(&v).get("tests").and_then(Value::as_number_text), Some("1"), "{}", jcs(structured(&v)));
    let d = tool(&srv, "describe", r#"{"id":"local/gate3"}"#);
    assert!(everything(&d).contains("E_FORMULA_STOP") && everything(&d).contains(TEXT), "{}", everything(&d));
}

// ---- recheck -----------------------------------------------------------------------------------------------------------

/// A home where a figure stops, and where a kept figure would stop now, has no difference: a stop is a fault on both sides.
#[test]
fn recheck_of_a_home_where_a_figure_stops_says_no_difference() {
    let (_d, home) = home("lst-recheck");
    for call in [r#"local/above(id: "a")"#, r#"local/safe(id: "a")"#, r#"local/above(id: "b")"#] {
        let _ = run(&home, &["get", call]);
    }
    put_row(&home, "a", "40", T_LATER);
    let (code, out, err) = run(&home, &["recheck", "--all", "--json"]);
    assert_eq!(code, 0, "{out}\n{err}");
    let v = first_json(&out);
    match v.get("differences") {
        Some(Value::Array(d)) => assert!(d.is_empty(), "{out}"),
        other => panic!("no differences list: {other:?}"),
    }
}

// ---- a stop another mesh answered --------------------------------------------------------------------------------------

/// The test mesh has a worked-out `ecb/refuse(date)` that stops on a holiday; a local formula that reads it has stopped too,
/// with the mesh's text and the mesh's cell.
#[test]
fn a_stop_another_mesh_answered_and_a_local_formula_read_stays_a_stop() {
    let up = upstream();
    let text = "The calendar says no: ask holiday";
    let line = format!(
        r#"{{"formula": "mesh-test.datumesh.com/ecb/refuse", "bound": "2026-09-01T00:00:00.000000Z", "signature": {{"args": {{"date": {{"type": "date", "valid": true}}}}, "order": ["date"], "returns": {{"type": "number", "unit": "1"}}}}, "source": "if mesh-test.datumesh.com/ecb/holiday(calendar: \"TARGET\", date: date) then stop(\"{text}\") else 1"}}"#
    );
    up.publish_lines(&[json::parse(line.as_bytes()).unwrap()]);
    let dir = TempDir::new("lst-foreign");
    let r = resolver(&dir, &up);
    let sig_date = r#"{"args": {"date": {"type": "date", "valid": true}}, "order": ["date"], "returns": {"type": "number", "unit": "1"}}"#;
    r.define_formula("local/after", "mesh-test.datumesh.com/ecb/refuse(date: date) + 1", &sig(sig_date)).unwrap();
    let stopped = r.get("local/after(date: 2026-12-25)").unwrap();
    assert_eq!(stopped.status, 404, "{}", String::from_utf8_lossy(&stopped.body));
    assert_stop_member(&envelope(&stopped.body), text, Some("mesh-test.datumesh.com/ecb/refuse(date: 2026-12-25)"));
    let good = r.get("local/after(date: 2026-12-24)").unwrap();
    assert_eq!(good.status, 200, "{}", String::from_utf8_lossy(&good.body));
    assert_eq!(s(envelope(&good.body).get("receipt").unwrap(), "value"), "2");
}

// ---- where `stop` may not stand ----------------------------------------------------------------------------------------

/// `stop` as an operand is `E_FORMULA_PLACEMENT`, with its sentence, at define; nothing is defined.
#[test]
fn a_stop_as_an_operand_is_refused_at_define_with_its_sentence() {
    let (_d, home) = home("lst-placement");
    let (code, out, err) =
        run(&home, &["define", "local/bad", "--formula", r#"stop("No") + 1"#, "--signature", SIG_ID]);
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("E_FORMULA_PLACEMENT"), "{err}");
    assert!(err.contains("stop"), "the sentence names the word: {err}");
    let (code, _, _) = run(&home, &["get", r#"local/bad(id: "a")"#]);
    assert_ne!(code, 0, "nothing was defined");
}
