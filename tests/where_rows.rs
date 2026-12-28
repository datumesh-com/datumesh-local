//! The rows whose value is this, `where(read, value)`, in the program (SPEC 15.13; provisional; BRIEF-where.md). Written from the
//! specification and the brief before the source, NOT compiled or run here. Through the command and the MCP tools in process, on a
//! publisher's home (offline, `local/`), as `stop_word.rs` does; the home and its figures are `support/where_rows.rs`.
//!
//! 1. `get`, `calc` and `whatif`, before and after a row moves, beside the same figure by `filter`; `explain`; `recheck`;
//! 2. the MCP tools of one server that lives while rows are published through it and past it;
//! 3. `export`, and `import` into another home: the list by value travels, a second import brings the move, and a formula of the
//!    other machine over the imported rows;
//! 4. `publish --to-folder` in three runs over one folder, with `check-folder`: a row that comes to the day of ONE other row is in
//!    no list of the folder and shares no key with it;
//! 5. `warm` before and after a move;
//! 6. the rows of another mesh, held in part, held whole, and after a correction there.
//!
//! Open in the contract and chosen here: the words "rows whose value is" are looked for anywhere in the answer of MCP's `explain`;
//! a formula over the rows of an imported host answers as its `filter` does, whatever that is, and when it has a value the right one.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "warm_support/mod.rs"]
mod support;
#[path = "support/tools.rs"]
mod tools;
#[path = "support/where_rows.rs"]
mod where_rows;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use common::{envelope, jsonl, receipt, resolver, s, upstream, ManualClock, TempDir, FX_SLICE, LAPTOP, USD};
use datumesh_core::json::{self, Value};
use datumesh_core::{Manifest, Receipt};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use tools::{everything, is_error, jcs, structured, tool};
use where_rows::{amount, call, date, held, open, parse, withdrawn, Home, DAYS};

const FIGURES: [&str; 5] = ["above", "total", "n", "total_all", "n_all"];

/// The value of a member of a slice's answer, `{"call", "value": {"type", "value"}, "receipt_hash", ...}`.
fn member_value(m: &Value) -> String {
    match m.get("value") {
        Some(Value::String(v)) => v.clone(),
        Some(typed) => s(typed, "value"),
        None => panic!("no value: {}", jcs(m)),
    }
}

/// The four days of each figure, twice, by a resolver opened for it (a thread of each one opened sleeps on for minutes, so it is
/// one and not one a question); `total` by the command, and `n` and `total` by the page of its days: `n` and `total` as given.
fn says(h: &Home, n: [i64; 4], total: [i64; 4], what: &str) {
    let r = open(&h.path);
    for f in FIGURES {
        for turn in ["first", "again"] {
            for (i, day) in DAYS.iter().enumerate() {
                let want = match f {
                    "above" => total[i] + 1,
                    "total" | "total_all" => total[i],
                    _ => n[i],
                };
                assert_eq!(held(&r, f, day), Some(want.to_string()), "{what}: {f} of {day}, {turn}");
            }
        }
    }
    for (day, want) in DAYS.iter().zip(total) {
        assert_eq!(h.get("total", day), Some(want.to_string()), "{what}: total of {day} by the command");
    }
    for (f, want) in [("n", n), ("total", total)] {
        let page = parse(h.ok(&["get", &format!("local/{f}(d: *)")]).lines().next().unwrap());
        let Some(Value::Array(members)) = page.get("members") else { panic!("no members: {}", jcs(&page)) };
        let got: Vec<String> = members.iter().map(member_value).collect();
        assert_eq!(got, want.map(|v| v.to_string()), "{what}: the page of {f}");
    }
}

fn calc(h: &Home, formula: &str) -> String {
    let out = h.ok(&["calc", formula]);
    s(&parse(out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"))), "value")
}

// ---- 1. the command ----------------------------------------------------------------------------------------------------

#[test]
fn get_and_calc_follow_the_rows_as_they_move() {
    let h = Home::three_rows("lwh-get");
    let calcs = |n: &str, total: &str, what: &str| {
        let list = format!("where(local.invalid/date(id: *), {})", DAYS[1]);
        assert_eq!(calc(&h, &format!("count({list})")), n, "{what}");
        assert_eq!(calc(&h, &format!("sum(for_each(local.invalid/amount(id: *), {list}))")), total, "{what}");
        assert_eq!(calc(&h, &format!("local.invalid/total(d: {}) + 0", DAYS[1])), total, "{what}");
    };
    says(&h, [2, 1, 0, 0], [15, 7, 0, 0], "three rows");
    calcs("1", "7", "three rows");
    h.publish(&[date("a", DAYS[1])]);
    says(&h, [1, 2, 0, 0], [5, 17, 0, 0], "a came to the second day");
    calcs("2", "17", "a came to the second day");
    h.publish(&[date("b", DAYS[2])]);
    says(&h, [0, 2, 1, 0], [0, 17, 5, 0], "b came to a day with no row");
    // Twice before anyone asks, then back.
    h.publish(&[date("a", DAYS[3])]);
    h.publish(&[date("a", DAYS[1]), amount("c", 8)]);
    says(&h, [0, 2, 1, 0], [0, 18, 5, 0], "a went away and came back, and c has another amount");
    calcs("2", "18", "a went away and came back");
    h.publish(&[withdrawn("date", "c")]);
    says(&h, [0, 1, 1, 0], [0, 10, 5, 0], "c is withdrawn");
    calcs("1", "10", "c is withdrawn");
    // A listed row without an amount: no sum, by `where` and by `filter`; then with one.
    h.publish(&[date("e", DAYS[2])]);
    for f in ["above", "total", "total_all"] {
        assert_eq!(h.get(f, DAYS[2]), None, "{f}: never a smaller sum");
    }
    assert_eq!(h.get("n", DAYS[2]), Some("2".into()));
    h.publish(&[amount("e", 100)]);
    says(&h, [0, 1, 2, 0], [0, 10, 105, 0], "e has its amount");
}

#[test]
fn whatif_moves_the_rows_of_a_scenario_alone() {
    let h = Home::three_rows("lwh-whatif");
    says(&h, [2, 1, 0, 0], [15, 7, 0, 0], "before");
    let set = format!(r#"local.invalid/date(id: "a")={}"#, DAYS[1]);
    let set2 = r#"local.invalid/amount(id: "a")=100"#;
    for (f, day, want) in [("n", DAYS[0], 1), ("n", DAYS[1], 2), ("total", DAYS[0], 5), ("above", DAYS[1], 108)] {
        let out = h.ok(&["whatif", &call(f, day, None), "--set", &set, "--set", set2, "--json"]);
        assert_eq!(s(&parse(out.lines().next().unwrap()), "value"), want.to_string(), "{f} of {day}: {out}");
        // By `filter`, the same.
        if f != "above" {
            let out = h.ok(&["whatif", &call(&format!("{f}_all"), day, None), "--set", &set, "--set", set2, "--json"]);
            assert_eq!(s(&parse(out.lines().next().unwrap()), "value"), want.to_string(), "{f}_all of {day}: {out}");
        }
    }
    says(&h, [2, 1, 0, 0], [15, 7, 0, 0], "a scenario is never a fact");
}

#[test]
fn recheck_finds_no_difference_after_moves_nobody_asked_about() {
    let h = Home::three_rows("lwh-recheck");
    says(&h, [2, 1, 0, 0], [15, 7, 0, 0], "before");
    h.publish(&[date("a", DAYS[1]), date("b", DAYS[2])]);
    h.publish(&[withdrawn("date", "c"), amount("a", 11)]);
    let out = h.ok(&["recheck", "--all", "--json"]);
    let v = parse(out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}")));
    let Some(Value::Array(d)) = v.get("differences") else { panic!("no differences list: {out}") };
    assert!(d.is_empty(), "{out}");
    says(&h, [0, 1, 1, 0], [0, 11, 5, 0], "after the check");
}

// ---- 2. the agents' tools ----------------------------------------------------------------------------------------------

fn ask(srv: &McpServer, f: &str, day: &str) -> String {
    let v = tool(srv, "get", &format!(r#"{{"request":{}}}"#, tools::q(&call(f, day, None))));
    assert!(!is_error(&v), "{}", jcs(&v));
    let env = structured(&v).get("envelope").unwrap_or_else(|| panic!("the envelope: {}", jcs(structured(&v))));
    s(env.get("receipt").unwrap(), "value")
}

#[test]
fn the_tools_of_a_server_that_lives_while_rows_move() {
    let h = Home::three_rows("lwh-mcp");
    let srv = McpServer::new(Arc::new(open(&h.path)));
    // The tool `define` takes the word.
    let body = format!("count(where(local.invalid/date(id: *), {}))", DAYS[2]);
    let sig = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "count"}}"#;
    let v = tools::define_formula(&srv, "local/third", &body, sig, None);
    assert!(!is_error(&v), "{}", jcs(&v));
    let d = tool(&srv, "describe", r#"{"id":"local/third"}"#);
    let said = structured(&d).get("describe").unwrap_or_else(|| panic!("{}", everything(&d)));
    assert_eq!([s(said, "fn"), s(said, "kind")], ["local.invalid/third", "function"], "{}", jcs(said));
    assert_eq!(said.get("returns").map(|r| s(r, "unit")).as_deref(), Some("count"), "{}", jcs(said));

    let all = |n: [&str; 3], total: [&str; 3], what: &str| {
        for (i, day) in DAYS.iter().take(3).enumerate() {
            for (f, want) in [("total", total[i]), ("n", n[i]), ("total_all", total[i])] {
                assert_eq!(ask(&srv, f, day), want, "{what}: {f} of {day}");
            }
            let formula =
                format!("sum(for_each(local.invalid/amount(id: *), where(local.invalid/date(id: *), {day})))");
            let v = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, tools::q(&formula)));
            assert!(!is_error(&v), "{}", jcs(&v));
            assert_eq!(s(structured(&v), "value"), total[i], "{what}: calc of {day}");
        }
        let v = tool(&srv, "get", r#"{"request":"local.invalid/third()"}"#);
        let env = structured(&v).get("envelope").unwrap();
        assert_eq!(s(env.get("receipt").unwrap(), "value"), n[2], "{what}: the figure defined here");
    };
    all(["2", "1", "0"], ["15", "7", "0"], "three rows");
    // Through the server.
    let v = tool(&srv, "publish", &format!(r#"{{"lines":[{}]}}"#, date("a", DAYS[1])));
    assert!(!is_error(&v), "{}", jcs(&v));
    all(["1", "2", "0"], ["5", "17", "0"], "a moved through the tool");
    // Past it, by another process's command.
    h.publish(&[date("b", DAYS[2]), amount("c", 8)]);
    all(["0", "2", "1"], ["0", "18", "5"], "b moved past the server");
    // A scenario with a row added to the list.
    let add = format!(
        r#"{{"request":{},"overrides":[{{"slice":"local.invalid/date(id: *)","add":[{{"cell":"local.invalid/date(id: \"z\")","value":"{}"}}],"remove":["local.invalid/date(id: \"b\")"]}}]}}"#,
        tools::q(&call("n", DAYS[2], None)),
        DAYS[2]
    );
    let v = tool(&srv, "whatif", &add);
    assert!(!is_error(&v), "{}", jcs(&v));
    assert_eq!(s(structured(&v), "value"), "1", "z came and b left: {}", jcs(structured(&v)));
}

#[test]
fn explain_says_that_the_list_is_the_rows_whose_value_is_the_day() {
    let h = Home::three_rows("lwh-explain");
    let srv = McpServer::new(Arc::new(open(&h.path)));
    assert_eq!(ask(&srv, "total", DAYS[0]), "15");
    let request = tools::q(&call("total", DAYS[0], None));
    let v = tool(&srv, "explain", &format!(r#"{{"request":{request},"depth":2}}"#));
    assert!(!is_error(&v), "{}", jcs(&v));
    let all = everything(&v);
    assert!(all.contains("rows whose value is"), "{all}");
    assert!(all.contains(DAYS[0]), "{all}");
    // The command: the two lists with how many cells each has, and which of them is by value.
    let v = parse(h.ok(&["explain", &call("total", DAYS[0], None)]).lines().next().unwrap());
    let Some(Value::Array(inputs)) = v.get("inputs") else { panic!("no inputs: {}", jcs(&v)) };
    assert_eq!(inputs.len(), 2, "{}", jcs(&v));
    for i in inputs {
        assert_eq!(i.get("members").and_then(Value::as_number_text), Some("2"), "{}", jcs(i));
    }
    let by_value: Vec<&Value> = inputs.iter().filter_map(|i| i.get("slice")?.get("value")).collect();
    assert_eq!(by_value.len(), 1, "one of the two is by value: {}", jcs(&v));
    assert_eq!(s(by_value[0], "value"), DAYS[0]);
}

// ---- 3. export and import -----------------------------------------------------------------------------------------------

const T0: &str = "2026-11-15T10:00:00.000000Z";
const T1: &str = "2026-12-01T10:00:00.000000Z";
const T2: &str = "2026-12-05T10:00:00.000000Z";
const T3: &str = "2026-12-06T10:00:00.000000Z";

fn values(r: &Resolver, name: &str) -> Vec<String> {
    DAYS.iter()
        .take(3)
        .map(|d| {
            let a = r.get(&format!("{name}(d: {d})")).unwrap();
            let v = envelope(&a.body);
            match v.get("outcome").and_then(Value::as_str) {
                Some("ok") => s(v.get("receipt").unwrap(), "value"),
                _ => format!("{} {}{}", s(&v, "outcome"), s(&v, "error"), s(&v, "fault")).trim().to_string(),
            }
        })
        .collect()
}

#[test]
fn a_bundle_carries_the_rows_by_value_into_another_home() {
    let (dir, rows) = (TempDir::new("lwh-export"), TempDir::new("lwh-export-rows"));
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    c.host = LAPTOP.to_string();
    let clock = ManualClock::new(T0);
    let a = Resolver::open_with_clock(c, clock.clone()).unwrap();
    a.define_stored("laptop.invalid/date", &parse(where_rows::SIG_DATE)).unwrap();
    a.define_stored("laptop.invalid/amount", &parse(where_rows::SIG_AMOUNT)).unwrap();
    for (f, body, unit) in where_rows::figures(LAPTOP) {
        a.define_formula(&format!("{LAPTOP}/{f}"), &body, &parse(&where_rows::day_sig(unit)))
            .unwrap_or_else(|e| panic!("{f}: {e:?}"));
    }
    // Each line says its `tx`: a cell published without one is not in the index, and `export` leaves it out without a word
    // (released, 0.7.2 too, and nothing of `where`), so the other home would have no row at all.
    let publish = |name: &str, tx: &str, lines: &[String]| {
        let timed = format!(r#"{{"tx": "{tx}", "asof": "{tx}", "cell""#);
        let lines: Vec<String> = lines
            .iter()
            .map(|l| l.replace("\"local/", "\"laptop.invalid/").replacen(r#"{"cell""#, &timed, 1))
            .collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        a.publish(&jsonl(&rows, name, &refs)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    };
    clock.set(T1);
    let (one, two) = (DAYS[0], DAYS[1]);
    publish(
        "1.jsonl",
        T1,
        &[date("a", one), date("b", one), date("c", two), amount("a", 10), amount("b", 5), amount("c", 7)],
    );
    let total = format!("{LAPTOP}/total");
    // `where` and `filter` in one assertion: which of them is wrong is seen at once.
    let both = |r: &Resolver, [total, n]: [[&str; 3]; 2], what: &str| {
        let got = ["total", "total_all", "n", "n_all"].map(|f| values(r, &format!("{LAPTOP}/{f}")));
        assert_eq!(got, [total, total, n, n], "{what}: total and n, each by `where` and by `filter`");
    };
    both(&a, [["15", "7", "0"], ["2", "1", "0"]], "at home");
    let rc = Receipt::from_value(&receipt(&a.get(&format!("{total}(d: {one})")).unwrap().body)).unwrap();
    let first = a.export().unwrap();
    // A move and its new figures, in a second bundle.
    clock.set(T2);
    publish("2.jsonl", T2, &[date("a", two)]);
    both(&a, [["5", "17", "0"], ["1", "2", "0"]], "at home");
    let second = a.export().unwrap();

    // The first bundle has the list by value, and the read at its keys: two members each.
    let bundle = json::parse(&first).unwrap();
    let Some(Value::Array(texts)) = bundle.get("manifests") else { panic!("no manifests in the bundle") };
    let manifests: Vec<Manifest> =
        texts.iter().map(|t| Manifest::from_json(t.as_str().unwrap().as_bytes()).unwrap()).collect();
    assert_eq!(rc.inputs().len(), 2);
    for e in rc.inputs() {
        let m = manifests.iter().find(|m| &m.entry() == e).unwrap_or_else(|| panic!("the manifest of {e} is there"));
        assert_eq!(m.members().len(), 2, "{e}");
    }
    assert!(manifests.iter().any(|m| m.slice().value_part().is_some_and(|(_, v)| v.lexical() == one)));

    let other = TempDir::new("lwh-import");
    let mut c = Config::in_dir(other.path()).unwrap();
    c.offline = true;
    let b = Resolver::open_with_clock(c, ManualClock::new(T3)).unwrap();
    let key = a.key_id().to_string();
    let im = b.import(&first, std::slice::from_ref(&key)).unwrap();
    assert!(im.failed.is_empty(), "{:?}", im.failed);
    assert_eq!(im.versions, 6, "the rows came with it");
    for e in rc.inputs() {
        assert!(b.store().manifest(e).is_some(), "{e} is held after the import");
    }
    let bytes = b.store().receipt(rc.hash()).expect("the figure is held").into_owned();
    let ok = b.verify(&bytes);
    assert_eq!(ok.get("ok"), Some(&Value::Bool(true)), "{}", jcs(&ok));
    // A formula of this machine over the rows of the other.
    for (f, body, unit) in where_rows::figures(LAPTOP).into_iter().take(4) {
        b.define_formula(&format!("local/{f}"), &body, &parse(&where_rows::day_sig(unit)))
            .unwrap_or_else(|e| panic!("{f}: {e:?}"));
    }
    let over_there = |want: [[&str; 3]; 2], what: &str| {
        for (f, want) in [("n", want[0]), ("total", want[1])] {
            let (by_value, by_filter) = (values(&b, &format!("local/{f}")), values(&b, &format!("local/{f}_all")));
            assert_eq!(by_value, by_filter, "{what}: {f}: `where` and `filter` answer alike");
            for (got, want) in by_value.iter().zip(want) {
                assert!(got == want || got.contains("E_"), "{what}: {f}: {got} is neither {want} nor refused");
            }
        }
    };
    both(&b, [["15", "7", "0"], ["2", "1", "0"]], "imported");
    over_there([["2", "1", "0"], ["15", "7", "0"]], "the first import");
    let im = b.import(&second, std::slice::from_ref(&key)).unwrap();
    assert!(im.failed.is_empty(), "{:?}", im.failed);
    both(&b, [["5", "17", "0"], ["1", "2", "0"]], "a moved there");
    over_there([["1", "2", "0"], ["5", "17", "0"]], "the second import");
}

// ---- 4. publish --to-folder and check-folder ----------------------------------------------------------------------------

const PEERS_SIG: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "count"}}"#;
const NONE_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "count"}}"#;

fn formula_line(name: &str, source: &str, sig: &str) -> String {
    format!(
        r#"{{"bound": "{}", "formula": {}, "signature": {sig}, "source": {}}}"#,
        files_host::BOUND,
        files_host::q(name),
        files_host::q(source)
    )
}

/// The figure `example.org/<f>` as the folder has it now, by the value of its argument: that of the receipt with the latest asof.
fn figures_of(folder: &Path, f: &str) -> BTreeMap<String, String> {
    let mut latest: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (_, bytes) in files_host::snapshot(folder).into_iter().filter(|(p, _)| p.starts_with("receipts/")) {
        let r = json::parse(&bytes).unwrap();
        let cell = r.get("cell").unwrap();
        if s(cell, "fn") != f {
            continue;
        }
        let args = cell.get("args").unwrap().as_object().unwrap();
        let key: String = args.iter().map(|(_, v)| s(v, "value")).collect();
        let at = s(&r, "asof");
        if latest.get(&key).is_none_or(|(t, _)| *t < at) {
            latest.insert(key, (at, s(&r, "value")));
        }
    }
    latest.into_iter().map(|(k, (_, v))| (k, v)).collect()
}

#[test]
fn a_folder_published_in_three_runs_follows_the_rows() {
    let dir = TempDir::new("lwh-folder");
    let home = files_host::publisher_home(dir.path());
    let key = dir.path().join("example.org.key");
    files_host::write_fixed_key(&key);
    let folder = dir.path().join("site");
    let row = |f: &str, id: &str, value: &str, run: usize| {
        let tx = files_host::first_tx(&files_host::day(run));
        let args = format!(r#"{{"id": {{"type": "string", "value": "{id}"}}}}"#);
        files_host::cell_line(&format!("example.org/{f}"), &args, value, &tx, &tx)
    };
    let dated =
        |id: &str, day: &str, run: usize| row("date", id, &format!(r#"{{"type": "date", "value": "{day}"}}"#), run);
    let list = "where(example.org/date(id: *), example.org/date(id: id))";
    let mut lines = vec![
        files_host::function_line("example.org/date", where_rows::SIG_DATE),
        files_host::function_line("example.org/amount", where_rows::SIG_AMOUNT),
        formula_line("example.org/peers", &format!("count({list})"), PEERS_SIG),
        formula_line(
            "example.org/worth",
            &format!("sum(for_each(example.org/amount(id: *), {list}))"),
            where_rows::SIG_AMOUNT,
        ),
        formula_line("example.org/third", &format!("count(where(example.org/date(id: *), {}))", DAYS[2]), NONE_SIG),
    ];
    for (id, day, v) in [("a", DAYS[0], "10"), ("b", DAYS[0], "5"), ("c", DAYS[1], "7")] {
        lines.push(dated(id, day, 0));
        lines.push(row("amount", id, &files_host::number(v), 0));
    }
    let run = |k: usize, lines: &[String], peers: [&str; 3], worth: [&str; 3], third: &str, what: &str| {
        let file = files_host::write_lines(dir.path(), &format!("run{k}.jsonl"), lines);
        let (code, out, err) = files_host::publish_to_folder(&home, &folder, Some(&key), &[&file]);
        assert_eq!(code, 0, "{what}\nstdout: {out}\nstderr: {err}");
        for (f, want) in [("peers", peers), ("worth", worth)] {
            let got: Vec<String> = figures_of(&folder, f).into_values().collect();
            assert_eq!(got, want, "{what}: {f} of a, b and c");
        }
        let got: Vec<String> = figures_of(&folder, "third").into_values().collect();
        assert_eq!(got, [third], "{what}: the rows of the third day");
        let (code, _, err) = files_host::dm(&home, &["check-folder", &folder.to_string_lossy()]);
        assert_eq!(code, 0, "{what}: check-folder: {err}");
    };
    run(1, &lines, ["2", "2", "1"], ["15", "15", "7"], "0", "the first run");
    // a comes to the day of c alone: the list of that day has c in it and nothing of a.
    run(2, &[dated("a", DAYS[1], 1)], ["2", "1", "2"], ["17", "5", "17"], "0", "a came to the day of c");
    // b comes to a day whose list is empty.
    run(3, &[dated("b", DAYS[2], 2)], ["2", "1", "2"], ["17", "5", "17"], "1", "b came to the third day");

    // A reader over HTTP gets the figure of now.
    let server = files_host::StaticServer::start(&folder);
    let reader = files_host::reader_home(dir.path(), "reader", &server.origin());
    let (code, out, err) = files_host::dm(&reader, &["get", r#"example.org/worth(id: "c")"#]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(s(files_host::envelope(&out).get("receipt").unwrap(), "value"), "17");

    // A list that says another day than its rows is not taken.
    let (path, text) = files_host::snapshot(&folder)
        .into_iter()
        .filter(|(p, _)| p.starts_with("manifest/"))
        .map(|(p, b)| (p, String::from_utf8(b).unwrap()))
        .find(|(_, t)| Manifest::from_json(t.as_bytes()).unwrap().slice().value_part().is_some() && t.contains(DAYS[1]))
        .expect("the folder has the manifest of the rows of the second day");
    std::fs::write(folder.join(&path), text.replace(DAYS[1], DAYS[3])).unwrap();
    let (code, _, err) = files_host::dm(&home, &["check-folder", &folder.to_string_lossy()]);
    assert_ne!(code, 0, "check-folder takes a manifest that was changed: {err}");
}

// ---- 5. warm ------------------------------------------------------------------------------------------------------------

#[test]
fn warm_makes_the_figures_of_the_days_that_a_row_left_and_came_to() {
    let w = Home::three_rows("lwh-warm");
    let class = {
        let acct = r#"{"args": {"book": {"type": "string", "valid": false}}, "order": ["book"], "returns": {"type": "number", "unit": "1"}}"#;
        let day = r#"{"args": {"book": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false, "view": true}}, "order": ["book", "day"], "returns": {"type": "number", "unit": "1"}}"#;
        let src = "sum(for_each(local.invalid/amount(id: *), where(local.invalid/date(id: *), day)))";
        format!(
            r#"{{"keys": {{"book": {{"key_normalisation": "none", "type": "string"}}}}, "extent": {{"objects_from": ["opened"]}}, "methods": {{"opened": {{"stored": {acct}}}, "total": {{"formula": {}, "signature": {day}}}}}, "order": ["book"], "steward": {}}}"#,
            support::q(src),
            support::STEWARD
        )
    };
    open(&w.path).define_class("local/book", class.as_bytes()).unwrap_or_else(|e| panic!("define book: {e:?}"));
    w.publish(&[r#"{"cell": {"fn": "local/book/opened", "args": {"book": {"type": "string", "value": "main"}}}, "value": {"type": "number", "value": "1"}, "licence": "CC0-1.0", "summary": "Synthetic test data."}"#
        .to_string()]);
    let h =
        support::Home { dir: TempDir::new("lwh-warm-own"), path: w.path.clone(), tmp: TempDir::new("lwh-warm-tmp") };
    let file = r#"{"form": "warm-up/1", "days": {"d": {"every": "day", "back": "3 days"}}, "figures": [{"name": "t", "method": "local.invalid/book/total", "objects": ["main"], "dates": "d"}]}"#;
    let run = |want: [&str; 3], made: i64, what: &str| {
        let (code, out, err) = h.warm(file, DAYS[2], &[]);
        assert_eq!(code, 0, "{what}: {out}\n{err}");
        let end = support::end_line(&out);
        assert_eq!((support::num(&end, "asked"), support::num(&end, "failed")), (3, 0), "{what}: {out}");
        assert_eq!(support::num(&end, "made"), made, "{what}: {out}");
        for (day, want) in DAYS.iter().zip(want) {
            let got = h.get_value(&format!(r#"local.invalid/book/total(book: "main", day: {day})"#));
            assert_eq!(got.as_deref(), Some(want), "{what}: {day}");
        }
    };
    run(["15", "7", "0"], 3, "a cold run");
    run(["15", "7", "0"], 0, "nothing changed");
    w.publish(&[date("a", DAYS[1])]);
    run(["5", "17", "0"], 2, "a moved: the day it left and the day it came to");
    w.publish(&[date("a", DAYS[2])]);
    run(["5", "7", "10"], 2, "a came to the day with no row");
}

// ---- 6. another mesh's rows ----------------------------------------------------------------------------------------------

/// `rate(v)` of the dates of the EUR/USD rate how many have the rate v, by `where` and by `filter`.
fn define_rates(r: &Resolver) {
    let read = r#"mesh-test.datumesh.com/ecb/fx_rate(base: "EUR", quote: "USD", date: *)"#;
    let sig = parse(NONE_SIG);
    for (f, v) in [("old", "1.1617"), ("new", "1.1777")] {
        r.define_formula(&format!("local/{f}"), &format!("count(where({read}, {v}))"), &sig).unwrap();
        r.define_formula(&format!("local/{f}_all"), &format!("count(filter({read}, x -> x = {v}))"), &sig).unwrap();
    }
}

fn count_of(r: &Resolver, f: &str) -> i64 {
    let a = r.get(&format!("local/{f}()")).unwrap();
    assert_eq!(a.status, 200, "{f}: {}", String::from_utf8_lossy(&a.body));
    s(&receipt(&a.body), "value").parse().unwrap()
}

#[test]
fn the_rows_of_another_mesh_held_in_part_held_whole_and_after_a_correction_there() {
    let up = upstream();
    // One cell of the list is held, and nothing says that the list is not whole.
    let part = TempDir::new("lwh-part");
    let r = resolver(&part, &up);
    define_rates(&r);
    assert_eq!(r.get(USD).unwrap().status, 200);
    // The whole list is held.
    let whole = TempDir::new("lwh-whole");
    let r2 = resolver(&whole, &up);
    define_rates(&r2);
    r2.prefetch(FX_SLICE, None, false).unwrap();
    let old = count_of(&r2, "old_all");
    assert!(old >= 1, "the test's data has the rate at least once");
    for (r, which) in [(&r2, "held whole"), (&r, "held in part")] {
        for (f, want) in [("old", old), ("new", 0), ("old_all", old), ("new_all", 0)] {
            assert_eq!(count_of(r, f), want, "{which}: {f}");
        }
    }
    // A correction there, and a refresh here.
    let t = "2026-11-03T09:00:00.000000Z";
    let line = format!(
        r#"{{"cell": {{"fn": "mesh-test.datumesh.com/ecb/fx_rate", "args": {{"base": {{"type": "string", "value": "EUR"}}, "date": {{"type": "date", "value": "2026-10-30"}}, "quote": {{"type": "string", "value": "USD"}}}}}}, "value": {{"type": "number", "value": "1.1777"}}, "tx": "{t}", "asof": "{t}", "licence": "CC-BY-4.0", "summary": "A correction."}}"#
    );
    up.publish_lines(&[parse(&line)]);
    for (r, which) in [(&r2, "held whole"), (&r, "held in part")] {
        let f = r.refresh().unwrap();
        assert!(f.failed.is_empty(), "{which}: {:?}", f.failed);
        for (f, want) in [("new", 1), ("old", old - 1), ("new_all", 1), ("old_all", old - 1)] {
            assert_eq!(count_of(r, f), want, "{which}, after the correction: {f}");
        }
    }
}
