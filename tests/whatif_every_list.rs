//! datumesh-local: a what-if reaches every list its cells belong to (row 15 of 28 December 2026; BRIEF-row-15-what-if.md,
//! DESIGN-what-if-every-list.md; provisional; SPEC 5.9). Written from the brief before the source, not compiled or run here. The
//! engine's own cases and the random test are in datumesh-engine `tests/whatif_every_list*.rs`.
//!
//! 1. The command and the agents' tool over `takings(day, id)`: `all()` and `between(from, to)` see a row given by `--set`, one
//!    added under a list and one removed. The answer names the cells that are new: in its JSON `not_recorded`, and `not_recorded_total`
//!    beside exactly ten when there are more; in words one line, `Not recorded: <call>`, up to three calls, then
//!    `and N more`. Neither when there is none.
//! 2. What contradicts itself is refused, with a sentence that names the cell.
//! 3. A question that is itself a list over a class's objects, and a total over them: an object that comes, one that goes.
//! 4. Another mesh's cells: a list not fetched yet, of which a row is removed; a cell given a value that is not held here.
//!
//! The command takes `--set` alone; the tool takes `{cell, value}` and `{slice, add, remove}`, and no member sets. In the place of
//! `whatif_lists_missed.rs`, which held the old rule. An older mesh's answer is in `whatif_older_mesh.rs`.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/prod_mesh.rs"]
mod prod_mesh;
#[path = "support/tools.rs"]
mod tools;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{jsonl, s, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};
use prod_mesh::{agent_refusal, bank_value_on_or_before, cli, fresh_home, ProdMesh};
use tools::{everything, is_error, items, jcs, q, structured, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const TAKINGS_SIG: &str = r#"{"args": {"day": {"type": "date", "valid": false}, "id": {"type": "string", "valid": false}}, "order": ["day", "id"], "returns": {"type": "number", "unit": "1"}}"#;
const NONE_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
const RANGE_SIG: &str = r#"{"args": {"from": {"type": "date", "valid": false}, "to": {"type": "date", "valid": false}}, "order": ["from", "to"], "returns": {"type": "number", "unit": "1"}}"#;
const ROW_SIG: &str = r#"{"args": {"row": {"type": "string", "valid": false}}, "order": ["row"], "returns": {"type": "number", "unit": "1"}}"#;

const ALL: &str = "local/all()";
const YEAR: &str = "local/between(from: 2026-01-01, to: 2026-12-31)";
const LATE: &str = "local/between(from: 2026-03-01, to: 2026-12-31)";
const OPEN_LIST: &str = "local/takings(day: *, id: *)";
const SAID: &str = "Not recorded:";

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

/// A cell of `takings` as this machine writes it, the canonical call: `local.invalid/...`.
fn takings(day: &str, id: &str) -> String {
    format!(r#"local.invalid/takings(day: {day}, id: "{id}")"#)
}

fn r1() -> String {
    takings("2026-01-11", "r1")
}

fn r2() -> String {
    takings("2026-02-15", "r2")
}

/// A row to publish of `function`, its arguments as JSON.
fn row(function: &str, args: &str, value: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "{function}", "args": {args}}}, "value": {{"type": "number", "value": "{value}"}}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

/// The homes of the first three parts: offline, on a clock of their own while they are made.
struct Home {
    _dir: TempDir,
    path: PathBuf,
}

fn home(label: &str, define: impl FnOnce(&Resolver), rows: &[String]) -> Home {
    let dir = TempDir::new(label);
    let path = publisher_home(dir.path());
    let mut c = Config::in_dir(&path).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    define(&r);
    clock.set(T_PUB);
    let tmp = TempDir::new(&format!("{label}-rows"));
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    r.publish(&jsonl(&tmp, "rows.jsonl", &refs)).unwrap();
    Home { _dir: dir, path }
}

/// `takings`: one row of 100 on 11 January.
fn shop(label: &str) -> Home {
    let define = |r: &Resolver| {
        r.define_stored("local/takings", &sig(TAKINGS_SIG)).unwrap();
        r.define_formula("local/all", "sum(local.invalid/takings(day: *, id: *))", &sig(NONE_SIG)).unwrap();
        r.define_formula("local/between", "sum(local.invalid/takings(day: [from .. to], id: *))", &sig(RANGE_SIG))
            .unwrap();
    };
    let args = r#"{"day": {"type": "date", "value": "2026-01-11"}, "id": {"type": "string", "value": "r1"}}"#;
    home(label, define, &[row("local/takings", args, "100")])
}

impl Home {
    fn server(&self) -> McpServer {
        McpServer::new(Arc::new(Resolver::open(Config::in_dir(&self.path).unwrap()).unwrap()))
    }

    /// `datumesh --offline whatif <requests> --set ...`.
    fn whatif(&self, requests: &[&str], sets: &[String], more: &[&str]) -> (i32, String, String) {
        let mut args = vec!["--offline", "whatif"];
        args.extend_from_slice(requests);
        args.extend(sets.iter().flat_map(|s| ["--set", s.as_str()]));
        args.extend_from_slice(more);
        dm(&self.path, &args)
    }

    fn whatif_json(&self, request: &str, sets: &[String]) -> Value {
        let (code, out, err) = self.whatif(&[request], sets, &["--json"]);
        assert_eq!(code, 0, "{request}: {out}\n{err}");
        json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("not JSON: {out}: {e:?}"))
    }
}

/// The tool, with the overrides as JSON texts.
fn ask(srv: &McpServer, request: &str, overrides: &[String]) -> Value {
    let request = if request.starts_with('[') { request.to_string() } else { q(request) };
    tool(srv, "whatif", &format!(r#"{{"request":{request},"overrides":[{}]}}"#, overrides.join(",")))
}

fn given(cell: &str, v: &str) -> String {
    format!(r#"{{"cell":{},"value":{}}}"#, q(cell), q(v))
}

fn listed(list: &str, add: &[(String, &str)], remove: &[String]) -> String {
    let add: Vec<String> = add.iter().map(|(c, v)| given(c, v)).collect();
    let remove: Vec<String> = remove.iter().map(|c| q(c)).collect();
    format!(r#"{{"slice":{},"add":[{}],"remove":[{}]}}"#, q(list), add.join(","), remove.join(","))
}

/// The value the tool gives, which must be a scenario.
fn told(v: &Value) -> String {
    assert!(!is_error(v), "{}", everything(v));
    assert_eq!(s(structured(v), "outcome"), "scenario", "{}", jcs(structured(v)));
    s(structured(v), "value")
}

/// The member `not_recorded` of a scenario, empty when it is absent.
fn not_recorded(sc: &Value) -> Vec<String> {
    match sc.get("not_recorded") {
        None => Vec::new(),
        Some(Value::Array(a)) => {
            assert!(!a.is_empty(), "absent when there is none: {}", jcs(sc));
            a.iter().map(|c| c.as_str().unwrap().to_string()).collect()
        }
        Some(other) => panic!("{}", jcs(other)),
    }
}

/// The one line that names them.
fn line(text: &str) -> &str {
    let lines: Vec<&str> = text.lines().filter(|l| l.contains(SAID)).collect();
    assert_eq!(lines.len(), 1, "one line: {text}");
    lines[0].trim()
}

// ---- 1. every list, and the cells that are new -------------------------------------------------------------------------------------

/// `--set` of a row that is not recorded: it joins its lists, and the command names it, in words and in JSON.
#[test]
fn the_command_gives_a_row_that_is_not_recorded_to_every_list_and_names_it() {
    let h = shop("wel-set");
    let set = [format!("{}=40", r2())];
    for (request, want) in [(ALL, "140"), (YEAR, "140"), (LATE, "0"), (r2().as_str(), "40")] {
        let (code, out, err) = h.whatif(&[request], &set, &[]);
        assert_eq!(code, 0, "{out}\n{err}");
        assert!(out.lines().next().unwrap().contains(&format!(" = {want} as of ")), "{request}: {want}: {out}");
        assert_eq!(line(&out), format!("{SAID} {}", r2()), "{request}");
        assert!(!format!("{out}{err}").contains("does not change"), "the sentence of the old rule: {out}{err}");
        let v = h.whatif_json(request, &set);
        assert_eq!(s(&v, "value"), want, "{request}: {}", jcs(&v));
        assert_eq!(not_recorded(&v), [r2()], "{request}");
        assert!(v.get("not_recorded_total").is_none() && v.get("lists_missed").is_none(), "{}", jcs(&v));
    }
    // Nothing is new: no line and no member.
    let set = [format!("{}=7", r1())];
    let (code, out, err) = h.whatif(&[YEAR], &set, &[]);
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains(SAID), "{out}");
    let v = h.whatif_json(YEAR, &set);
    assert_eq!((s(&v, "value"), not_recorded(&v)), ("7".into(), vec![]));
    // Two questions: each is answered, each says it.
    let (code, out, _) = h.whatif(&[ALL, YEAR], &[format!("{}=40", r2())], &[]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.lines().filter(|l| l.contains(" = 140 as of ")).count(), 2, "{out}");
    assert!(out.contains(&format!("{SAID} {}", r2())), "{out}");
    // Never a fact.
    let (_, out, _) = dm(&h.path, &["--offline", "get", ALL]);
    assert!(out.contains(r#""value":"100""#), "{out}");
}

/// The tool: a row under one list is in the others, a removed one in none, and it has no value read alone.
#[test]
fn the_tool_takes_a_row_in_and_out_of_every_list() {
    let h = shop("wel-tool");
    let srv = h.server();
    for change in [given(&r2(), "40"), listed(OPEN_LIST, &[(r2(), "40")], &[])] {
        for (request, want) in [(ALL, "140"), (YEAR, "140"), (LATE, "0")] {
            let v = ask(&srv, request, std::slice::from_ref(&change));
            assert_eq!(told(&v), want, "{request}: {change}");
            assert_eq!(not_recorded(structured(&v)), [r2()], "{request}: {change}");
            assert_eq!(line(&items(&v)[0]), format!("{SAID} {}", r2()), "{request}: {change}");
        }
    }
    let gone = [listed(OPEN_LIST, &[], &[r1()])];
    for request in [ALL, YEAR] {
        let v = ask(&srv, request, &gone);
        assert_eq!(told(&v), "0", "{request}");
        assert!(!everything(&v).contains(SAID) && not_recorded(structured(&v)).is_empty(), "{}", everything(&v));
    }
    let v = ask(&srv, &r1(), &gone);
    assert!(is_error(&v), "a removed cell has no value: {}", everything(&v));
    // A list of questions under one change.
    let v = ask(&srv, &format!("[{},{},{}]", q(ALL), q(YEAR), q(LATE)), &[given(&r2(), "40")]);
    assert!(!is_error(&v), "{}", everything(&v));
    let answers = tools::arr(structured(&v), "answers");
    for (a, want) in answers.iter().zip(["140", "140", "0"]) {
        let sc = a.get("scenario").unwrap_or_else(|| panic!("a scenario: {}", jcs(a)));
        assert_eq!(s(sc, "value"), want, "{}", jcs(a));
        // Beside the scenario or in it.
        let named = [a, sc].map(not_recorded).concat();
        assert_eq!(named, [r2()], "{}", jcs(a));
    }
}

/// Up to three are named in words, then how many more; in JSON exactly ten, and how many there are.
#[test]
fn many_new_cells_are_named_as_far_as_it_helps() {
    let h = shop("wel-many");
    let srv = h.server();
    for n in [3, 4, 10, 12] {
        // From the last to the first: the order written, not the order of their names.
        let cells: Vec<String> = (1..=n).rev().map(|k| takings("2026-05-01", &format!("n{k:02}"))).collect();
        let v = ask(&srv, YEAR, &cells.iter().map(|c| given(c, "1")).collect::<Vec<_>>());
        assert_eq!(told(&v), (100 + n).to_string());
        assert_eq!(not_recorded(structured(&v)), cells[..cells.len().min(10)], "{n}");
        let total = structured(&v).get("not_recorded_total").and_then(Value::as_number_text).map(str::to_string);
        assert_eq!(total, (n > 10).then(|| n.to_string()), "{n}: {}", jcs(structured(&v)));
        let text = items(&v)[0].clone();
        let said = line(&text);
        for (k, c) in cells.iter().enumerate() {
            assert_eq!(said.contains(c.as_str()), k < 3, "{n}: {c}: {said}");
        }
        assert_eq!(said.contains(" more"), n > 3, "{n}: {said}");
        if n > 3 {
            assert!(said.contains(&format!("and {} more", n - 3)), "{n}: {said}");
        }
        let sets: Vec<String> = cells.iter().map(|c| format!("{c}=1")).collect();
        let (code, out, err) = h.whatif(&[YEAR], &sets, &[]);
        assert_eq!(code, 0, "{err}");
        assert_eq!(line(&out), said, "{n}: the command says what the tool says");
    }
}

// ---- 2. contradictions ---------------------------------------------------------------------------------------------------------------

#[test]
fn a_what_if_that_contradicts_itself_is_refused_and_names_the_cell() {
    let h = shop("wel-contra");
    let srv = h.server();
    let cases = [
        ("two values", vec![given(&r2(), "1"), given(&r2(), "2")], "E_CANON_ARG_DUPLICATE", r2()),
        ("one value given twice", vec![given(&r2(), "1"), given(&r2(), "1")], "E_CANON_ARG_DUPLICATE", r2()),
        (
            "a value and another added",
            vec![given(&r2(), "1"), listed(OPEN_LIST, &[(r2(), "2")], &[])],
            "E_CANON_ARG_DUPLICATE",
            r2(),
        ),
        ("a value, and removed", vec![listed(OPEN_LIST, &[], &[r1()]), given(&r1(), "1")], "E_SLICE_MEMBER", r1()),
    ];
    // The cell may be told by its short name; its arguments are what tells it from another.
    let named = |text: &str, cell: &str| text.contains(cell.split_once('/').unwrap().1);
    for (what, change, code, cell) in &cases {
        for request in [q(ALL), format!("[{},{}]", q(ALL), q(YEAR))] {
            let v = ask(&srv, &if request.starts_with('[') { request } else { ALL.to_string() }, change);
            assert!(is_error(&v), "{what}: refused whole: {}", everything(&v));
            assert!(everything(&v).contains(code), "{what}: {code}: {}", everything(&v));
            assert!(named(&items(&v).join("\n"), cell), "{what}: it names {cell}: {}", everything(&v));
        }
    }
    let (code, out, err) = h.whatif(&[ALL], &[format!("{}=1", r2()), format!("{}=2", r2())], &[]);
    let said = format!("{out}\n{err}");
    assert!(code != 0 && said.contains("E_CANON_ARG_DUPLICATE") && named(&said, &r2()), "{code}: {said}");
    // No contradiction, and refused as ever: a cell removed that is not recorded.
    let v = ask(&srv, ALL, &[listed(OPEN_LIST, &[], &[r2()])]);
    assert!(is_error(&v) && everything(&v).contains("E_SLICE_MEMBER"), "{}", everything(&v));
    // The same value as a value and under a list counts once.
    let v = ask(&srv, ALL, &[given(&r2(), "40"), listed(OPEN_LIST, &[(r2(), "40")], &[])]);
    assert_eq!((told(&v), not_recorded(structured(&v))), ("140".into(), vec![r2()]), "{}", everything(&v));
}

/// A member of an override that the tool does not know is refused by its name, and never passed over: `members`, which the
/// protocol has and the tool has not, would otherwise change nothing without a word.
#[test]
fn a_member_of_an_override_that_the_tool_does_not_know_is_refused_by_name() {
    let h = shop("wel-unknown");
    let srv = h.server();
    let cell = given(&r2(), "40");
    for (member, change) in [
        ("members", format!(r#"{{"slice":{},"members":[{cell}]}}"#, q(OPEN_LIST))),
        ("members", format!(r#"{{"slice":{},"add":[{cell}],"remove":[],"members":[]}}"#, q(OPEN_LIST))),
        ("removes", format!(r#"{{"slice":{},"add":[],"removes":[{}]}}"#, q(OPEN_LIST), q(&r1()))),
        ("unit", format!(r#"{{"cell":{},"unit":"EUR","value":"40"}}"#, q(&r2()))),
    ] {
        let v = ask(&srv, ALL, std::slice::from_ref(&change));
        let said = agent_refusal(&v);
        assert!(said.contains(member), "{change}: the refusal names it: {said}");
    }
}

// ---- 3. a class's objects ----------------------------------------------------------------------------------------------------------------

/// Class `rowc`: `net` recorded, `t` = net + 1, its objects from `net`: R01 = 10 and R02 = 20. `over()` is the total of `t`.
fn class_home(label: &str) -> Home {
    let class = format!(
        r#"{{"keys": {{"row": {{"key_normalisation": "none", "type": "string"}}}}, "extent": {{"objects_from": ["net"]}}, "methods": {{"net": {{"stored": {ROW_SIG}}}, "t": {{"formula": "this.net() + 1", "signature": {ROW_SIG}}}}}, "order": ["row"], "steward": {{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}}}}"#
    );
    let define = |r: &Resolver| {
        r.define_class("local/rowc", class.as_bytes()).unwrap_or_else(|e| panic!("the class: {e:?}"));
        r.define_formula("local/over", "sum(local.invalid/rowc/t(row: *))", &sig(NONE_SIG))
            .unwrap_or_else(|e| panic!("the total: {e:?}"));
    };
    let net =
        |id: &str, v: &str| row("local/rowc/net", &format!(r#"{{"row": {{"type": "string", "value": "{id}"}}}}"#), v);
    home(label, define, &[net("R01", "10"), net("R02", "20")])
}

/// The rows and the values of a list, as `row=value`.
fn listing(sc: &Value) -> Vec<String> {
    let of = |m: &Value| {
        let call = s(m, "call");
        let id = call.split('"').nth(1).unwrap_or_else(|| panic!("a row in {call}")).to_string();
        format!("{id}={}", s(m, "value"))
    };
    tools::arr(sc, "members").iter().map(of).collect()
}

#[test]
fn a_question_that_is_a_list_over_a_class_counts_the_objects_that_come_and_go() {
    const LIST: &str = "local/rowc/t(row: *)";
    const NETS: &str = "local/rowc/net(row: *)";
    const OVER: &str = "local/over()";
    let h = class_home("wel-class");
    let srv = h.server();
    let net = |id: &str| format!(r#"local.invalid/rowc/net(row: "{id}")"#);
    let cases = [
        ("a value alone", given(&net("R03"), "30"), vec!["R01=11", "R02=21", "R03=31"], "63", vec![net("R03")]),
        (
            "added under the list",
            listed(NETS, &[(net("R03"), "30")], &[]),
            vec!["R01=11", "R02=21", "R03=31"],
            "63",
            vec![net("R03")],
        ),
        ("removed", listed(NETS, &[], &[net("R01")]), vec!["R02=21"], "21", vec![]),
        (
            "one for another",
            listed(NETS, &[(net("R00"), "5")], &[net("R02")]),
            vec!["R00=6", "R01=11"],
            "17",
            vec![net("R00")],
        ),
    ];
    for (what, change, want, total, new) in &cases {
        let v = ask(&srv, LIST, std::slice::from_ref(change));
        assert!(!is_error(&v), "{what}: {}", everything(&v));
        let sc = structured(&v).get("scenario").unwrap_or(structured(&v));
        assert_eq!(listing(sc), *want, "{what}: {}", jcs(sc));
        assert!(sc.get("left_out").is_none(), "{what}: no object is left out: {}", jcs(sc));
        assert_eq!(not_recorded(sc), *new, "{what}: {}", jcs(sc));
        assert_eq!(told(&ask(&srv, OVER, std::slice::from_ref(change))), *total, "{what}: the total over the class");
        // Both in one call.
        let v = ask(&srv, &format!("[{},{}]", q(OVER), q(LIST)), std::slice::from_ref(change));
        let answers = tools::arr(structured(&v), "answers");
        let sc = |i: usize| answers[i].get("scenario").unwrap_or_else(|| panic!("{what}: {}", jcs(&answers[i])));
        assert_eq!(
            (s(sc(0), "value"), listing(sc(1))),
            (total.to_string(), want.iter().map(|m| m.to_string()).collect())
        );
    }
    let (_, out, _) = dm(&h.path, &["--offline", "get", LIST]);
    let real = json::parse(out.trim_end().as_bytes()).unwrap();
    assert_eq!(tools::arr(&real, "members").len(), 2, "the books are what they were: {out}");
}

// ---- 4. another mesh's cells ----------------------------------------------------------------------------------------------------------------

const BANK: &str = "datumesh.com/relay/bankofengland.co.uk/bank_rate";
const RATE_SIG: &str = r#"{"args": {"to": {"type": "date", "valid": true}}, "order": ["to"], "returns": {"type": "number", "unit": "percent"}}"#;

fn bank_home(prod: &ProdMesh) -> TempDir {
    let dir = fresh_home(&[("datumesh.com", &prod.origin)]);
    for (name, body) in [
        ("local/last_rate", format!("last_before({BANK}(date: *), to)")),
        ("local/twice_rate", format!("{BANK}(date: to) * 2")),
    ] {
        let (code, out, err) = cli(&dir, &["define", name, "--formula", &body, "--signature", RATE_SIG]);
        assert_eq!(code, 0, "{name}: {out}\n{err}\n{:?}", prod.unknown());
    }
    dir
}

fn server(home: &Path) -> McpServer {
    McpServer::new(Arc::new(Resolver::open(Config::in_dir(home).unwrap()).unwrap()))
}

/// A row removed from a list of which nothing is held here yet: the list is fetched, and the row is gone from it.
#[test]
fn a_row_is_removed_from_a_list_that_is_not_fetched_yet() {
    let (was, then) = (bank_value_on_or_before("2026-11-05"), bank_value_on_or_before("2026-11-04"));
    assert_ne!(was, then, "setup: the rate moved on the 5th");
    let prod = ProdMesh::start(true);
    let dir = bank_home(&prod);
    let change = listed(&format!("{BANK}(date: *)"), &[], &[format!("{BANK}(date: 2026-11-05)")]);
    let v = ask(&server(dir.path()), "local/last_rate(to: 2026-11-05)", &[change]);
    assert_eq!(told(&v), then, "{}\n{:?}", everything(&v), prod.unknown());
    assert!(prod.posts().is_empty(), "worked out here: {:?}", prod.posts());
    let (code, out, err) = cli(&dir, &["get", "local/last_rate(to: 2026-11-05)"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains(&format!(r#""value":"{was}""#)), "the books: {out}");
}

/// A cell of another mesh that is not held here and is given a value: its own mesh is not needed for it. Another day's is held,
/// so that the function is known here.
#[test]
fn a_cell_of_another_mesh_given_a_value_is_not_asked_for() {
    let prod = ProdMesh::start(true);
    let dir = bank_home(&prod);
    let (code, _, err) = cli(&dir, &["get", "local/twice_rate(to: 2026-11-20)"]);
    assert_eq!(code, 0, "{err}\n{:?}", prod.unknown());
    let set = format!("{BANK}(date: 2026-11-19)=9");
    let args = ["--offline", "whatif", "local/twice_rate(to: 2026-11-19)", "--set", &set, "--json"];
    let (code, out, err) = cli(&dir, &args);
    assert_eq!(code, 0, "{out}\n{err}");
    let v = json::parse(out.trim_end().as_bytes()).unwrap();
    assert_eq!(s(&v, "value"), "18", "{out}");
    // It is not held here, and nobody can say here that it is not recorded there.
    assert_eq!(not_recorded(&v), Vec::<String>::new(), "{out}");
}
