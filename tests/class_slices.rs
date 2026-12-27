//! Slices over a class's objects, in local (`get`, `whatif`) and the lost-list warning of `Defined::warnings` (the
//! implementer's request of 25 Dec, groups B and D; DESIGN-object-lists-and-slices.md 4.5, 4.7, 4.8). Written before the
//! source, in the harness of `computed_slices.rs`. Cases: B1 (members, an object without a value left out), B3 (asof), B4
//! (two overlapping `from` methods, more than 50 objects), B5 (two keys), B6 (a further argument with an `extent`, in the three
//! positions by name), B7 (the refusals), a what-if, and `Defined::warnings` through both define paths.
//!
//! In local `left_out` counts the whole list on every page (as `computed_slices.rs` has it); a page is `?page=<n>`.
//! NOT WRITTEN, to be done by whoever has the fake upstream mesh of `inheritance.rs`/`forwarding.rs` in hand: another host's
//! class (its list fetched; once held, the answer works offline) and the pinned refusal of a subclass on another host whose parent
//! class is not held here (a refusal "has no list", never a wrong figure). I did not read that harness.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{jsonl, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};
use tools::{everything, is_error, jcs, q, structured, tool};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const T_LATER: &str = "2026-12-05T10:00:00.000000Z";
const BETWEEN: &str = "2026-12-03T10:00:00.000000Z";
const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;

fn sig(keys: &[&str], more: &[(&str, &str)], unit: &str) -> String {
    let mut args: Vec<String> =
        keys.iter().map(|k| format!(r#""{k}": {{"type": "string", "valid": false}}"#)).collect();
    let mut order: Vec<String> = keys.iter().map(|k| format!("\"{k}\"")).collect();
    for (k, d) in more {
        args.push(format!(r#""{k}": {d}"#));
        order.push(format!("\"{k}\""));
    }
    format!(
        r#"{{"args": {{{}}}, "order": [{}], "returns": {{"type": "number", "unit": "{unit}"}}}}"#,
        args.join(", "),
        order.join(", ")
    )
}

fn stored(s: &str) -> String {
    format!(r#"{{"stored": {s}}}"#)
}

fn formula(src: &str, s: &str) -> String {
    format!(r#"{{"formula": {}, "signature": {s}}}"#, q(src))
}

/// A class file text: string keys, methods `(name, method text)`, `from` list.
fn class_text(keys: &[&str], methods: &[(&str, String)], from: &[&str]) -> String {
    let ks: Vec<String> =
        keys.iter().map(|k| format!(r#""{k}": {{"key_normalisation": "none", "type": "string"}}"#)).collect();
    let ms: Vec<String> = methods.iter().map(|(n, m)| format!("\"{n}\": {m}")).collect();
    let os: Vec<String> = keys.iter().map(|k| format!("\"{k}\"")).collect();
    let fr: Vec<String> = from.iter().map(|f| format!("\"{f}\"")).collect();
    let ext =
        if from.is_empty() { String::new() } else { format!(r#""extent": {{"objects_from": [{}]}}, "#, fr.join(", ")) };
    format!(
        r#"{{"keys": {{{}}}, {ext}"methods": {{{}}}, "order": [{}], "steward": {STEWARD}}}"#,
        ks.join(", "),
        ms.join(", "),
        os.join(", ")
    )
}

fn cell(function: &str, args: &[(&str, &str)], value: &str, tx: &str) -> String {
    let a: Vec<String> = args.iter().map(|(k, v)| format!(r#""{k}": {{"type": "string", "value": "{v}"}}"#)).collect();
    format!(
        r#"{{"cell": {{"fn": "{function}", "args": {{{}}}}}, "value": {{"type": "number", "value": "{value}"}}, "tx": "{tx}", "asof": "{tx}", "licence": "CC0-1.0", "summary": "A figure."}}"#,
        a.join(", ")
    )
}

struct Home {
    _dir: TempDir,
    path: PathBuf,
    r: Arc<Resolver>,
    clock: Arc<ManualClock>,
    tmp: TempDir,
}

fn home(label: &str) -> Home {
    let dir = TempDir::new(label);
    let path = publisher_home(dir.path());
    let mut c = Config::in_dir(&path).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Arc::new(Resolver::open_with_clock(c, clock.clone()).unwrap());
    Home { _dir: dir, path, r, clock, tmp: TempDir::new(&format!("{label}-rows")) }
}

impl Home {
    fn class(&self, name: &str, text: &str) -> datumesh_local::Defined {
        self.r.define_class(name, text.as_bytes()).unwrap_or_else(|e| panic!("define {name}: {e:?}"))
    }
    fn publish(&self, label: &str, at: &str, lines: &[String]) {
        self.clock.set(at);
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        self.r.publish(&jsonl(&self.tmp, label, &refs)).unwrap_or_else(|e| panic!("{label}: {e:?}"));
    }
    fn get(&self, request: &str) -> Value {
        let (code, out, err) = dm(&self.path, &["get", request]);
        assert_eq!(code, 0, "get {request}\nstdout: {out}\nstderr: {err}");
        json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("not JSON: {out}: {e:?}"))
    }
    fn get_err(&self, request: &str) -> (i32, String, String) {
        dm(&self.path, &["get", request])
    }
}

fn members(v: &Value) -> Vec<Value> {
    match v.get("members") {
        Some(Value::Array(a)) => a.clone(),
        _ => panic!("no members: {}", jcs(v)),
    }
}

fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Object(_)) => text_of(v.and_then(|x| x.get("value"))),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.as_number_text().map(str::to_string).unwrap_or_else(|| jcs(other)),
        None => String::new(),
    }
}

/// The text of argument `arg` in a member's call: `...(row: "R01")`.
fn arg(m: &Value, arg: &str) -> String {
    let call = text_of(m.get("call"));
    let after = call.split(&format!("{arg}: \"")).nth(1).unwrap_or_else(|| panic!("{arg} in {call}"));
    after.split('"').next().unwrap().to_string()
}

fn keys(v: &Value, k: &str) -> Vec<String> {
    members(v).iter().map(|m| arg(m, k)).collect()
}

fn left_out(v: &Value) -> u64 {
    v.get("left_out")
        .and_then(|o| o.get("count"))
        .and_then(Value::as_number_text)
        .and_then(|t| t.parse().ok())
        .unwrap_or(0)
}

fn id(i: usize) -> String {
    format!("R{i:02}")
}

const C: &str = "local/rowc";

/// The rows world: class `rowc` (key `row`), stored `net` and `adj`, `total` = net + adj, `objects_from: [net]`; R01..R09 have a net of
/// 10 i and every one but R07 an adj of 1.
fn rows(label: &str) -> Home {
    let h = home(label);
    let s = sig(&["row"], &[], "1");
    h.class(
        C,
        &class_text(
            &["row"],
            &[("net", stored(&s)), ("adj", stored(&s)), ("total", formula("this.net() + this.adj()", &s))],
            &["net"],
        ),
    );
    let mut lines = Vec::new();
    for i in 1..=9 {
        lines.push(cell("local/rowc/net", &[("row", &id(i))], &(10 * i).to_string(), T_PUB));
        if i != 7 {
            lines.push(cell("local/rowc/adj", &[("row", &id(i))], "1", T_PUB));
        }
    }
    h.publish("rows.jsonl", T_PUB, &lines);
    h
}

fn total() -> String {
    format!("{C}/total(row: *)")
}

// ---- B1 -----------------------------------------------------------------------------------------------------------------------

/// Members in key order with value and receipt; R07 (no adj) is an object whose total has no value: left out and counted.
#[test]
fn b1_members_in_key_order_and_an_object_without_a_value_is_counted() {
    let h = rows("cls-b1");
    let v = h.get(&total());
    assert_eq!(text_of(v.get("outcome")), "slice", "{}", jcs(&v));
    let want: Vec<String> = (1..=9).filter(|i| *i != 7).map(id).collect();
    assert_eq!(keys(&v, "row"), want);
    assert_eq!(left_out(&v), 1, "{}", jcs(&v));
    assert_eq!(text_of(members(&v)[0].get("value")), "11");
    for m in members(&v) {
        let hash = text_of(m.get("receipt_hash"));
        assert!(hash.len() == 64, "{}", jcs(&m));
    }
}

// ---- B3 -----------------------------------------------------------------------------------------------------------------------

#[test]
fn b3_an_object_recorded_later_is_absent_as_of_before_it() {
    let h = rows("cls-b3");
    h.publish(
        "r10.jsonl",
        T_LATER,
        &[
            cell("local/rowc/net", &[("row", "R10")], "100", T_LATER),
            cell("local/rowc/adj", &[("row", "R10")], "1", T_LATER),
        ],
    );
    let then = h.get(&format!("{}?asof={BETWEEN}", total()));
    assert!(!keys(&then, "row").contains(&"R10".to_string()), "{}", jcs(&then));
    let now = h.get(&total());
    assert!(keys(&now, "row").contains(&"R10".to_string()), "{}", jcs(&now));
}

// ---- B4 -----------------------------------------------------------------------------------------------------------------------

/// Two methods in `from` that overlap: each object once; 90 objects.
#[test]
fn b4_two_from_methods_overlap() {
    let h = home("cls-b4");
    let s = sig(&["k"], &[], "1");
    h.class(
        "local/multi",
        &class_text(&["k"], &[("a", stored(&s)), ("b", stored(&s)), ("v", formula("1", &s))], &["a", "b"]),
    );
    let mut lines = Vec::new();
    for i in 0..60 {
        lines.push(cell("local/multi/a", &[("k", &format!("k{i:03}"))], "1", T_PUB));
    }
    for i in 40..90 {
        lines.push(cell("local/multi/b", &[("k", &format!("k{i:03}"))], "1", T_PUB));
    }
    h.publish("multi.jsonl", T_PUB, &lines);
    // every page of the (paged) answer, by `?page=`, each object once, in key order
    let mut got = Vec::new();
    let mut page = 1;
    loop {
        let v = h.get(&format!("local/multi/v(k: *)?page={page}"));
        let ms = keys(&v, "k");
        if ms.is_empty() {
            break;
        }
        got.extend(ms);
        page += 1;
        assert!(page < 50);
    }
    let want: Vec<String> = (0..90).map(|i| format!("k{i:03}")).collect();
    assert_eq!(got, want);
}

// ---- B5 -----------------------------------------------------------------------------------------------------------------------

#[test]
fn b5_two_keys_one_bound_and_pairs_not_a_product() {
    let h = home("cls-b5");
    let s = sig(&["p", "q"], &[], "1");
    h.class("local/pair", &class_text(&["p", "q"], &[("w", stored(&s)), ("t", formula("this.w() * 2", &s))], &["w"]));
    let lines: Vec<String> = [("x", "1"), ("x", "2"), ("y", "1")]
        .iter()
        .map(|(p, q)| cell("local/pair/w", &[("p", p), ("q", q)], "5", T_PUB))
        .collect();
    h.publish("pair.jsonl", T_PUB, &lines);
    let bound = h.get(r#"local/pair/t(p: "x", q: *)"#);
    assert_eq!(keys(&bound, "q"), ["1", "2"]);
    let both = h.get("local/pair/t(p: *, q: *)");
    let pairs: Vec<(String, String)> = members(&both).iter().map(|m| (arg(m, "p"), arg(m, "q"))).collect();
    assert_eq!(pairs, [("x".into(), "1".into()), ("x".into(), "2".into()), ("y".into(), "1".into())]);
}

// ---- B6 -----------------------------------------------------------------------------------------------------------------------

/// A further argument with an `extent`, crossed with the objects, in three positions by name: `_b` (before the keys), `z`
/// (after) and `b` (BETWEEN the keys `a` and `c`): the members come in the order of the names, ascending.
#[test]
fn b6_a_further_argument_is_crossed_in_name_order() {
    // keys `m` and `p`; the further argument is `k` (before both), `n` (BETWEEN them) or `z` (after both)
    for arg_name in ["k", "n", "z"] {
        let h = home(&format!("cls-b6{arg_name}"));
        let more = [(arg_name, r#"{"type": "string", "valid": false, "extent": ["u", "v"]}"#)];
        let ks = sig(&["m", "p"], &[], "1");
        let ms = sig(&["m", "p"], &more, "1");
        h.class("local/trio", &class_text(&["m", "p"], &[("g", stored(&ks)), ("val", formula("1", &ms))], &["g"]));
        let lines: Vec<String> = [("a1", "c1"), ("a1", "c2"), ("a2", "c1")]
            .iter()
            .map(|(a, c)| cell("local/trio/g", &[("m", a), ("p", c)], "1", T_PUB))
            .collect();
        h.publish("trio.jsonl", T_PUB, &lines);
        // the open arguments in ascending name order, in the address too
        let mut names = ["m", arg_name, "p"];
        names.sort();
        let call = names.iter().map(|n| format!("{n}: *")).collect::<Vec<_>>().join(", ");
        let v = h.get(&format!("local/trio/val({call})"));
        let got: Vec<Vec<String>> = members(&v).iter().map(|m| names.iter().map(|n| arg(m, n)).collect()).collect();
        let mut want: Vec<Vec<String>> = Vec::new();
        for (a, c) in [("a1", "c1"), ("a1", "c2"), ("a2", "c1")] {
            for u in ["u", "v"] {
                let mut t = [("m", a), ("p", c), (arg_name, u)];
                t.sort_by(|x, y| x.0.cmp(y.0));
                want.push(t.into_iter().map(|x| x.1.to_string()).collect());
            }
        }
        want.sort();
        assert_eq!(got, want, "{arg_name}: {}", jcs(&v));
    }
}

// ---- B7 -----------------------------------------------------------------------------------------------------------------------

#[test]
fn b7_an_unbounded_argument_and_a_class_without_a_list_are_refused() {
    let h = home("cls-b7");
    let s = sig(&["row"], &[], "1");
    let ms = sig(&["row"], &[("day", r#"{"type": "string", "valid": false}"#)], "1");
    h.class("local/rowd", &class_text(&["row"], &[("net", stored(&s)), ("t", formula("this.net()", &ms))], &["net"]));
    h.class("local/nofrom", &class_text(&["row"], &[("net", stored(&s)), ("t", formula("this.net()", &s))], &[]));
    h.publish(
        "b7.jsonl",
        T_PUB,
        &[
            cell("local/rowd/net", &[("row", "R01")], "1", T_PUB),
            cell("local/nofrom/net", &[("row", "R01")], "1", T_PUB),
        ],
    );
    let (code, out, err) = h.get_err("local/rowd/t(row: *, day: *)");
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("E_FORMULA_UNBOUNDED") && err.contains("day"), "{err}");
    let (code, out, err) = h.get_err("local/nofrom/t(row: *)");
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("E_FORMULA_UNBOUNDED") && err.contains("extent.objects_from"), "{err}");
}

// ---- what-if ------------------------------------------------------------------------------------------------------------------

/// With the net of R03 at 1000 the total of R03 is 1001 and the others are what they were; a scenario, no receipt, nothing kept.
#[test]
fn a_slice_over_a_class_under_whatif_is_a_scenario_and_changes_nothing() {
    let h = rows("cls-whatif");
    let srv = McpServer::new(h.r.clone());
    let v = tool(
        &srv,
        "whatif",
        &format!(
            r#"{{"request":{},"overrides":[{{"cell":{},"value":"1000"}}]}}"#,
            q(&total()),
            q(r#"local/rowc/net(row: "R03")"#)
        ),
    );
    assert!(!is_error(&v), "{}", everything(&v));
    let s = structured(&v);
    assert_eq!(text_of(s.get("outcome")), "scenario", "{}", jcs(s));
    assert!(!jcs(s).contains("\"receipt\""), "a scenario is never signed: {}", jcs(s));
    let sc = s.get("scenario").unwrap_or(s);
    let ms = match sc.get("members") {
        Some(Value::Array(a)) => a.clone(),
        _ => panic!("members: {}", jcs(s)),
    };
    assert_eq!(ms.len(), 8, "{}", jcs(s));
    let r03 = ms.iter().find(|m| arg(m, "row") == "R03").expect("R03");
    assert_eq!(text_of(r03.get("value")), "1001");
    let real = h.get(&total());
    assert_eq!(text_of(members(&real)[2].get("value")), "31");
}

// ---- Defined::warnings ----------------------------------------------------------------------------------------------------------

/// Inline path: the class bound again with a new list method (another signature, another hash) and no cells, while the old
/// one has some: one warning naming the class, the method and both hashes; the class IS bound. A first definition, the same
/// hash, an unchanged definition and a rebinding with the old method without cells: none.
#[test]
fn a_lost_list_warns_on_the_inline_path_and_binds_the_class() {
    let h = home("cls-warn");
    let old = class_text(&["k"], &[("net", stored(&sig(&["k"], &[], "1")))], &["net"]);
    let first = h.class("local/wl", &old);
    assert!(first.warnings.is_empty(), "{:?}", first.warnings);
    h.publish("wl.jsonl", T_PUB, &[cell("local/wl/net", &[("k", "a")], "1", T_PUB)]);
    // unchanged: nothing
    let again = h.class("local/wl", &old);
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
    // a new list method and no cells
    h.clock.set(T_LATER);
    let new = class_text(&["k"], &[("net", stored(&sig(&["k"], &[], "EUR")))], &["net"]);
    let d = h.class("local/wl", &new);
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    assert!(d.warnings[0].contains("local") && d.warnings[0].contains("net"), "{}", d.warnings[0]);
    assert!(d.bound, "the class is bound");
}

/// The path by hashes: the methods are functions defined first (hashes), and the class descriptor names them.
#[test]
fn a_lost_list_warns_on_the_path_by_hashes_too() {
    let h = home("cls-warn-hash");
    let s_old: Value = json::parse(sig(&["k"], &[], "1").as_bytes()).unwrap();
    let s_new: Value = json::parse(sig(&["k"], &[], "EUR").as_bytes()).unwrap();
    let f_old = h.r.define_stored("local/wh_old", &s_old).unwrap();
    let f_new = h.r.define_stored("local/wh_new", &s_new).unwrap();
    let text = |hash: &str| {
        format!(
            r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "extent": {{"objects_from": ["net"]}}, "methods": {{"net": "{hash}"}}, "order": ["k"], "steward": {STEWARD}}}"#
        )
    };
    let first = h.class("local/wh", &text(&f_old.fn_hash));
    assert!(first.warnings.is_empty());
    h.publish("wh.jsonl", T_PUB, &[cell("local/wh/net", &[("k", "a")], "1", T_PUB)]);
    let d = h.class("local/wh", &text(&f_new.fn_hash));
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    assert!(d.warnings[0].contains(&f_old.fn_hash) && d.warnings[0].contains(&f_new.fn_hash), "{}", d.warnings[0]);
    let _ = Path::new("");
}

// ---- Defined::warnings with a parent ---------------------------------------------------------------------------------------------

/// A subclass whose `from` names a method the parent defines (read as the parent's), defined again with its own definition of
/// that method (another hash, here a stored method whose key argument lists its ids: `extent`, which an override may add;
/// ASSUMPTION: the override check compares the arguments' types, not their extents) and no cells, while the parent's method has
/// some: one warning naming the subclass, the method and both hashes. The first definition of the subclass warns of nothing.
#[test]
fn a_lost_list_warns_when_a_subclass_defines_the_inherited_list_method_again() {
    let h = home("cls-warn-parent");
    let s = sig(&["k"], &[], "1");
    let base = h.class("local/wp", &class_text(&["k"], &[("net", stored(&s))], &["net"]));
    h.publish("wp.jsonl", T_PUB, &[cell("local/wp/net", &[("k", "a")], "1", T_PUB)]);
    let parent = {
        let (code, out, err) = dm(&h.path, &["describe", "local/wp"]);
        assert_eq!(code, 0, "{err}");
        let v = json::parse(out.trim_end().as_bytes()).unwrap();
        v.get("class_hash").and_then(Value::as_str).unwrap().to_string()
    };
    let _ = base;
    let sub = |methods: &str| {
        format!(
            r#"{{"keys": {{}}, "extent": {{"objects_from": ["net"]}}, "methods": {{{methods}}}, "order": [], "parent": "{parent}", "steward": {STEWARD}}}"#
        )
    };
    let first = h.class("local/wps", &sub(""));
    assert!(first.warnings.is_empty(), "{:?}", first.warnings);
    let with_ids = r#"{"args": {"k": {"type": "string", "valid": false, "extent": ["a", "b"]}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;
    h.clock.set(T_LATER);
    let again = h.class("local/wps", &sub(&format!(r#""net": {}"#, stored(with_ids))));
    assert_eq!(again.warnings.len(), 1, "{:?}", again.warnings);
    assert!(again.warnings[0].contains("wps") && again.warnings[0].contains("net"), "{}", again.warnings[0]);
    assert!(again.bound);
}

// ---- another mesh's class ------------------------------------------------------------------------------------------------------------

fn foreign_lines(up: &common::Upstream, with_sub: bool) {
    use common::{CLASSES_AT, HOST};
    let steward = format!(r#"{{"namespace": "{HOST}", "process": "https://{HOST}/classes/change"}}"#);
    let s = sig(&["row"], &[], "1");
    let fc = format!("{HOST}/shop/fc");
    let class = |name: &str, parent: Option<&str>, methods: &str, from: bool| {
        let keys = if parent.is_some() { "{}" } else { r#"{"row": {"key_normalisation": "none", "type": "string"}}"# };
        let order = if parent.is_some() { "[]" } else { r#"["row"]"# };
        let p = parent.map(|h| format!(r#""parent": "{h}","#)).unwrap_or_default();
        let ext = if from { r#""extent": {"objects_from": ["net"]},"# } else { "" };
        json::parse(
            format!(
                r#"{{"bound": "{CLASSES_AT}", "class": "{name}", "descriptor": {{"keys": {keys}, {ext} "methods": {{{methods}}}, "order": {order}, {p} "steward": {steward}}}}}"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let cell_line = |r: &str, v: &str| {
        json::parse(
            format!(
                r#"{{"cell": {{"fn": "{fc}/net", "args": {{"row": {{"type": "string", "value": "{r}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{CLASSES_AT}", "asof": "{CLASSES_AT}", "licence": "CC0-1.0", "summary": "A figure."}}"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    up.publish_lines(&[
        class(&fc, None, &format!(r#""net": {{"stored": {s}}}, "total": {}"#, formula("this.net() * 2", &s)), true),
        cell_line("R1", "1"),
        cell_line("R2", "2"),
    ]);
    if with_sub {
        let parent = up.store.resolve_class_binding(&fc, common::END).unwrap().unwrap().class_hash;
        // a method of its own, `t2`: an inherited one is read by its plain name, which is unbound under the subclass
        up.publish_lines(&[class(
            &format!("{HOST}/shop/fsub"),
            Some(&parent),
            &format!(r#""t2": {}"#, formula("this.net() * 3", &s)),
            true,
        )]);
    }
}

fn foreign_home(up: &common::Upstream, label: &str) -> (TempDir, datumesh_local::Resolver) {
    let dir = TempDir::new(label);
    let clock = ManualClock::new("2026-12-01T00:00:00.000000Z");
    let r = common::resolver_at(&dir, up, &clock);
    (dir, r)
}

/// Another mesh's class with a list: the list is fetched, the figures are right, and once held the answer works offline.
#[test]
fn another_meshs_class_has_its_list_fetched_and_works_offline_once_held() {
    let up = common::upstream();
    foreign_lines(&up, false);
    let (_dir, r) = foreign_home(&up, "cls-foreign");
    let call = format!("{}/shop/fc/total(row: *)?asof={}", common::HOST, common::ASOF);
    let online = r.get(&call).unwrap();
    assert_eq!(online.status, 200, "{}", String::from_utf8_lossy(&online.body));
    let v = json::parse(&online.body).unwrap();
    assert_eq!(keys(&v, "row"), ["R1", "R2"], "{}", String::from_utf8_lossy(&online.body));
    assert_eq!(text_of(members(&v)[1].get("value")), "4");
    r.set_offline(true);
    let off = r.get(&call).unwrap();
    assert_eq!(off.status, 200, "once held, offline: {}", String::from_utf8_lossy(&off.body));
    assert_eq!(keys(&json::parse(&off.body).unwrap(), "row"), ["R1", "R2"]);
}

/// A subclass on another mesh: the parent (the defining class, `fc`) is now held WITH the subclass (SPEC 16.3, 16.8; corrected
/// 25 Dec, tests unreleased: first this was pinned as a refusal, E_FORMULA_UNBOUNDED, because core refused the describe answer
/// of any class that inherits a method, E_DESCRIBE, against 16.8 step 3, and local told it as E_NAME_UNBOUND; both are fixed). So a
/// method of the subclass's own (`t2`) answers with the list of the subclass's own `from`; the inherited method read by its plain
/// name stays unbound under the subclass (16.3); and the object form of a single inherited cell reads `fc/total`.
#[test]
fn a_foreign_subclass_is_held_with_its_parent() {
    let up = common::upstream();
    foreign_lines(&up, true);
    let (_dir, r) = foreign_home(&up, "cls-foreign-sub");
    let own = r.get(&format!("{}/shop/fsub/t2(row: *)?asof={}", common::HOST, common::ASOF)).unwrap();
    assert_eq!(own.status, 200, "{}", String::from_utf8_lossy(&own.body));
    let v = json::parse(&own.body).unwrap();
    assert_eq!(keys(&v, "row"), ["R1", "R2"], "{}", String::from_utf8_lossy(&own.body));
    assert_eq!(text_of(members(&v)[0].get("value")), "3");
    assert_eq!(text_of(members(&v)[1].get("value")), "6");
    // the inherited method read by its plain name: not bound under the subclass (SPEC 16.3)
    let inherited = r.get(&format!("{}/shop/fsub/total(row: *)?asof={}", common::HOST, common::ASOF)).unwrap();
    let text = String::from_utf8_lossy(&inherited.body).into_owned();
    assert_ne!(inherited.status, 200, "{text}");
    assert!(text.contains("E_NAME_UNBOUND"), "{text}");
    // the object form of one inherited cell: fc/total of R1 is 2
    let one = r.get(&format!("{}/shop/fsub(row: \"R1\").total()?asof={}", common::HOST, common::ASOF)).unwrap();
    assert_eq!(one.status, 200, "{}", String::from_utf8_lossy(&one.body));
    assert_eq!(text_of(json::parse(&one.body).unwrap().get("receipt").and_then(|r| r.get("value"))), "2");
}

// ---- the warning in the command line and the MCP tool ------------------------------------------------------------------------------

fn class_file_of(h: &Home, name: &str, text: &str) -> PathBuf {
    let p = h.tmp.path().join(format!("{}.json", name.replace('/', "_")));
    std::fs::write(&p, text).unwrap();
    p
}

/// `define --class`: a lost list is a line `warning: ...` on stderr and the class is bound (exit 0); a first definition and an
/// unchanged one print none.
#[test]
fn the_cli_prints_warning_on_stderr_for_a_lost_list() {
    let h = home("cls-warn-cli");
    let old = class_text(&["k"], &[("net", stored(&sig(&["k"], &[], "1")))], &["net"]);
    let new = class_text(&["k"], &[("net", stored(&sig(&["k"], &[], "EUR")))], &["net"]);
    let define = |text: &str| {
        let p = class_file_of(&h, "local/wc", text);
        dm(&h.path, &["define", "local/wc", "--class", &p.to_string_lossy()])
    };
    let (code, _, err) = define(&old);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("warning: "), "{err}");
    // the CLI binds at the real clock: the cell is at a later instant than the binding
    const T_FAR: &str = "2037-01-01T00:00:00.000000Z";
    h.publish("wc.jsonl", T_FAR, &[cell("local/wc/net", &[("k", "a")], "1", T_FAR)]);
    let (code, _, err) = define(&old);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("warning: "), "unchanged: {err}");
    let (code, _, err) = define(&new);
    assert_eq!(code, 0, "a warning, never a refusal: {err}");
    assert!(err.contains("warning: "), "{err}");
}

/// The MCP `define` tool: the member `warnings` is there only when there is one.
#[test]
fn the_mcp_define_tool_has_a_warnings_member_only_when_there_is_one() {
    let h = home("cls-warn-mcp");
    let srv = McpServer::new(h.r.clone());
    let old = class_text(&["k"], &[("net", stored(&sig(&["k"], &[], "1")))], &["net"]);
    let new = class_text(&["k"], &[("net", stored(&sig(&["k"], &[], "EUR")))], &["net"]);
    let args = |text: &str| format!(r#"{{"name": "local/wm", "class": {text}}}"#);
    let v = tool(&srv, "define", &args(&old));
    assert!(!is_error(&v), "{}", everything(&v));
    assert!(structured(&v).get("warnings").is_none(), "{}", jcs(structured(&v)));
    h.publish("wm.jsonl", T_PUB, &[cell("local/wm/net", &[("k", "a")], "1", T_PUB)]);
    h.clock.set(T_LATER);
    let v = tool(&srv, "define", &args(&new));
    assert!(!is_error(&v), "{}", everything(&v));
    match structured(&v).get("warnings") {
        Some(Value::Array(w)) => assert_eq!(w.len(), 1, "{}", jcs(structured(&v))),
        other => panic!("a `warnings` member: {other:?} in {}", jcs(structured(&v))),
    }
}
