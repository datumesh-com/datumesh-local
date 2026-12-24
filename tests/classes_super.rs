//! `super.m()` on a local home (spec-0.8.x 16.3): a method of a local subclass that reads its parent's
//! method by the function hash (`P/m@<fn_hash>(...)`, the engine's pinned read) evaluates here, offline,
//! as any read of a held cell does, and every such read is shown to the licence gate.
//!
//! Failing today: the resolver's reads (`Through` in `src/fetch.rs`) do not take the engine's pinned
//! read, so the engine's default refusal answers, `E_EVAL_UNAVAILABLE`.

mod common;

use common::*;
use datumesh_core::json::{self, Value};

const BOUND_BASE: &str = "2099-03-01T00:00:00.000000Z";
const BOUND_SUB: &str = "2099-03-01T00:00:01.000000Z";
const CELL_AT: &str = "2099-03-02T16:00:00.000000Z";
const ASOF: &str = "2099-03-03T00:00:00.000000Z";

fn sig() -> &'static str {
    r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#
}

fn steward() -> &'static str {
    r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#
}

fn write(dir: &TempDir, name: &str, lines: &[String]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    path
}

fn formula(src: &str) -> String {
    format!(
        r#"{{"formula": {}, "signature": {}}}"#,
        String::from_utf8(Value::String(src.into()).to_jcs()).unwrap(),
        sig()
    )
}

/// The class `local/base` (key `k`): stored `b`, and `a` = `this.b() * 2`; the cell `b(k: "A")` is 10 under `licence`.
fn base_lines(licence: &str) -> Vec<String> {
    vec![
        format!(
            r#"{{"class": "local/base", "bound": "{BOUND_BASE}", "descriptor": {{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {{"stored": {}}}, "a": {}}}, "order": ["k"], "steward": {}}}}}"#,
            sig(),
            formula("this.b() * 2"),
            steward()
        ),
        format!(
            r#"{{"cell": {{"fn": "local/base/b", "args": {{"k": {{"type": "string", "value": "A"}}}}}}, "value": {{"type": "number", "value": "10"}}, "tx": "{CELL_AT}", "asof": "{CELL_AT}", "licence": "{licence}", "summary": "A base value."}}"#
        ),
    ]
}

/// A subclass line: no key of its own, the parent's hash, the given methods `(name, source)`.
fn sub_line(name: &str, parent: &str, methods: &[(&str, &str)]) -> String {
    let m: Vec<String> = methods.iter().map(|(n, src)| format!(r#""{n}": {}"#, formula(src))).collect();
    format!(
        r#"{{"class": "{name}", "bound": "{BOUND_SUB}", "descriptor": {{"keys": {{}}, "methods": {{{}}}, "order": [], "parent": "{parent}", "steward": {}}}}}"#,
        m.join(", "),
        steward()
    )
}

/// A home with `local/base`, then `local/sub` (`b` = `super.b() + 1000`) and `local/sub2` (`a` = `super.a() + 1`).
fn world(what: &str) -> (TempDir, datumesh_local::Resolver, Upstream) {
    let up = upstream();
    let dir = TempDir::new(what);
    let r = resolver(&dir, &up);
    r.publish(&write(&dir, "base.jsonl", &base_lines("CC0-1.0"))).unwrap_or_else(|e| panic!("base: {e:?}"));
    let parent = r.store().resolve_class_binding("local.invalid/base", END).unwrap().expect("bound").class_hash;
    let lines = [
        sub_line("local/sub", &parent, &[("b", "super.b() + 1000")]),
        sub_line("local/sub2", &parent, &[("a", "super.a() + 1")]),
    ];
    r.publish(&write(&dir, "subs.jsonl", &lines)).unwrap_or_else(|e| panic!("subclasses: {e:?}"));
    (dir, r, up)
}

fn get(r: &datumesh_local::Resolver, call: &str) -> datumesh_local::Reply {
    r.get(&format!("{call}?asof={ASOF}")).unwrap()
}

fn inputs(rc: &Value) -> Vec<String> {
    match rc.get("inputs") {
        Some(Value::Array(i)) => i.iter().map(|h| h.as_str().unwrap().to_string()).collect(),
        other => panic!("inputs: {other:?}"),
    }
}

/// On an offline home: the subclass's `b` = `super.b() + 1000` is 1010 and its `a` = `super.a() + 1` is 21. The
/// receipt's inputs hold the parent's cell receipt, and `explain` shows it.
#[test]
fn super_reads_the_parents_method_on_an_offline_home() {
    let (_dir, r, _up) = world("super-offline");
    r.set_offline(true);
    let parent_b = get(&r, "local/base(A).b()");
    assert_eq!(parent_b.status, 200, "{}", String::from_utf8_lossy(&parent_b.body));
    let b = get(&r, "local/sub(A).b()");
    assert_eq!(b.status, 200, "{}", String::from_utf8_lossy(&b.body));
    let rc = receipt(&b.body);
    assert_eq!(s(&rc, "value"), "1010");
    let want = parent_b.receipt().unwrap().hash().to_string();
    assert_eq!(inputs(&rc), vec![want.clone()], "the input is the parent's cell receipt");
    let e = r.explain(&format!("local/sub(A).b()?asof={ASOF}"), Some(2)).unwrap();
    assert_eq!(e.status, 200, "{}", String::from_utf8_lossy(&e.body));
    assert!(
        String::from_utf8_lossy(&e.body).contains(&want),
        "explain shows the parent's receipt: {}",
        String::from_utf8_lossy(&e.body)
    );
    // `super.a()` reads the parent's computed method.
    let a = get(&r, "local/sub2(A).a()");
    assert_eq!(a.status, 200, "{}", String::from_utf8_lossy(&a.body));
    assert_eq!(s(&receipt(&a.body), "value"), "21");
    let parent_a = get(&r, "local/base(A).a()");
    assert_eq!(s(&receipt(&parent_a.body), "value"), "20");
    assert_eq!(inputs(&receipt(&a.body)), vec![parent_a.receipt().unwrap().hash().to_string()]);
}

/// The licence gate sees a pinned read as it sees a plain one. The parent's cell is the foreign mesh's, under a restricted
/// licence it does not declare for the subclass's functions (a local cell cannot be restricted: L5): through a plain read
/// (`local/plainr`) the answer is `unlicensed` (403, as `inheritance.rs` has it), and through `super` (`again`) it must be the same.
#[test]
fn a_pinned_read_is_shown_to_the_licence_gate() {
    let up = upstream_classes();
    up.publish_lines(&[json::parse(
        format!(
            r#"{{"cell": {{"fn": "{PAIR_CLASS}/rate", "args": {{"base": {{"type": "string", "value": "EUR"}}, "date": {{"type": "date", "value": "{DAY}"}}, "quote": {{"type": "string", "value": "NOK"}}}}}}, "value": {{"type": "number", "value": "11.5"}}, "tx": "{TV}", "asof": "{TV}", "licence": "{RESTRICTED}", "summary": "A restricted test cell."}}"#
        )
        .as_bytes(),
    )
    .unwrap()]);
    let dir = TempDir::new("super-gate");
    let r = resolver(&dir, &up);
    // Holds the parent class.
    let held = r.get(&format!("{PAIR_CLASS}(EUR, GBP).rate({DAY})?asof={ASOF}")).unwrap();
    assert_eq!(held.status, 200, "{}", String::from_utf8_lossy(&held.body));
    let parent =
        r.store().resolve_class_binding(PAIR_CLASS, END).unwrap().expect("the parent class is held").class_hash;
    let rate_sig = r#"{"args": {"base": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote", "date"], "returns": {"type": "number", "unit": {"of": {"arg": "quote"}, "per": {"arg": "base"}}}}"#;
    let line = format!(
        r#"{{"class": "local/gpair", "bound": "{BOUND_SUB}", "descriptor": {{"keys": {{}}, "methods": {{"again": {{"formula": "super.rate(date: date)", "signature": {rate_sig}}}}}, "order": [], "parent": "{parent}", "steward": {}}}}}"#,
        steward()
    );
    let plain_fn = format!(
        r#"{{"formula": "local/plainr", "bound": "{BOUND_SUB}", "source": "{PAIR_CLASS}/rate(base: base, quote: quote, date: date)", "signature": {rate_sig}}}"#
    );
    r.publish(&write(&dir, "gpair.jsonl", &[line, plain_fn]))
        .unwrap_or_else(|e| panic!("a local subclass of a foreign parent: {e:?}"));
    // The restricted cell is held first (a read that names an asof stores nothing, so a prefetch), and the rest is offline,
    // as `inheritance.rs` has it.
    r.prefetch(&format!(r#"{PAIR_CLASS}/rate(base: "EUR", quote: "NOK", date: {DAY})"#), None, false).unwrap();
    r.set_offline(true);
    let plain = r.get(&format!(r#"local/plainr(base: "EUR", quote: "NOK", date: {DAY})?asof={ASOF}"#)).unwrap();
    assert_eq!(
        plain.status,
        403,
        "the control, a plain read: {} {:?}",
        String::from_utf8_lossy(&plain.body),
        plain.detail
    );
    assert_eq!(s(&envelope(&plain.body), "outcome"), "unlicensed");
    let sup = r.get(&format!("local/gpair(EUR, NOK).again({DAY})?asof={ASOF}")).unwrap();
    assert_eq!(sup.status, 403, "{}", String::from_utf8_lossy(&sup.body));
    assert_eq!(s(&envelope(&sup.body), "outcome"), "unlicensed", "{}", String::from_utf8_lossy(&sup.body));
}

/// A local subclass over a parent class that another mesh holds, using `super` on the parent's stored method whose cell is
/// not held. Online the cell is fetched and the subclass answers; offline the refusal is the plain read's (the foreign cell
/// is unavailable), not `E_EVAL_UNAVAILABLE`.
#[test]
fn super_over_a_foreign_parent_fetches_online_and_refuses_as_a_plain_read_offline() {
    let up = upstream_classes();
    let dir = TempDir::new("super-foreign");
    let r = resolver(&dir, &up);
    // Holds the parent class (and the cell EUR/GBP), but not the cell EUR/USD.
    let held = r.get(&format!("{PAIR_CLASS}(EUR, GBP).rate({DAY})?asof={ASOF}")).unwrap();
    assert_eq!(held.status, 200, "{}", String::from_utf8_lossy(&held.body));
    let parent =
        r.store().resolve_class_binding(PAIR_CLASS, END).unwrap().expect("the parent class is held").class_hash;
    let rate_sig = r#"{"args": {"base": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote", "date"], "returns": {"type": "number", "unit": {"of": {"arg": "quote"}, "per": {"arg": "base"}}}}"#;
    let line = format!(
        r#"{{"class": "local/xpair", "bound": "{BOUND_SUB}", "descriptor": {{"keys": {{}}, "methods": {{"again": {{"formula": "super.rate(date: date)", "signature": {rate_sig}}}}}, "order": [], "parent": "{parent}", "steward": {}}}}}"#,
        steward()
    );
    r.publish(&write(&dir, "xpair.jsonl", &[line]))
        .unwrap_or_else(|e| panic!("a local subclass of a foreign parent: {e:?}"));
    let again = format!("local/xpair(EUR, USD).again({DAY})?asof={ASOF}");
    let plain = format!(r#"{PAIR_CLASS}/rate(base: "EUR", quote: "USD", date: {DAY})?asof={ASOF}"#);
    // Offline: what the plain read of the same cell says.
    r.set_offline(true);
    let want = r.get(&plain).unwrap();
    assert_ne!(want.status, 200, "the cell is not held: {}", String::from_utf8_lossy(&want.body));
    let got = r.get(&again).unwrap();
    assert_eq!(got.status, want.status, "{}", String::from_utf8_lossy(&got.body));
    assert_eq!(
        s(&envelope(&got.body), "error"),
        s(&envelope(&want.body), "error"),
        "{}",
        String::from_utf8_lossy(&got.body)
    );
    assert!(
        !String::from_utf8_lossy(&got.body).contains("E_EVAL_UNAVAILABLE"),
        "{}",
        String::from_utf8_lossy(&got.body)
    );
    // Online: fetched, and answered with the parent's value.
    r.set_offline(false);
    let got = r.get(&again).unwrap();
    assert_eq!(got.status, 200, "{}", String::from_utf8_lossy(&got.body));
    assert_eq!(s(&receipt(&got.body), "value"), "1.2", "{}", String::from_utf8_lossy(&got.body));
}
