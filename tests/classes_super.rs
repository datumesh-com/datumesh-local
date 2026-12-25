//! `super.m()` on a local home (spec-0.8.x 16.3): a method of a local subclass that reads its parent's
//! method by the function hash (`P/m@<fn_hash>(...)`, the engine's pinned read) evaluates here, offline,
//! as any read of a held cell does, and every such read is shown to the licence gate.
//!
//! Failing today: the resolver's reads (`Through` in `src/fetch.rs`) do not take the engine's pinned
//! read, so the engine's default refusal answers, `E_EVAL_UNAVAILABLE`.

mod common;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::Source;

const BOUND_BASE: &str = "2099-03-01T00:00:00.000000Z";
const BOUND_SUB: &str = "2099-03-01T00:00:01.000000Z";
const CELL_AT: &str = "2099-03-02T16:00:00.000000Z";
/// The clock once everything is published: after `ASOF`.
const LATER: &str = "2099-04-01T00:00:00.000000Z";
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
    // A clock later than `ASOF`: a computed receipt is never signed for an instant after the clock (E_TIME_ORDER).
    let clock = ManualClock::new(BOUND_BASE);
    let r = resolver_at(&dir, &up, &clock);
    r.publish(&write(&dir, "base.jsonl", &base_lines("CC0-1.0"))).unwrap_or_else(|e| panic!("base: {e:?}"));
    let parent = r.store().resolve_class_binding("local.invalid/base", END).unwrap().expect("bound").class_hash;
    let lines = [
        sub_line("local/sub", &parent, &[("b", "super.b() + 1000")]),
        sub_line("local/sub2", &parent, &[("a", "super.a() + 1")]),
    ];
    r.publish(&write(&dir, "subs.jsonl", &lines)).unwrap_or_else(|e| panic!("subclasses: {e:?}"));
    clock.set(LATER);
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
    // The restricted cell is held first (by a prefetch), and the rest is offline,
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

// ---------------------------------------------------------------------------------------------
// A local subclass of a foreign class, called through its object form, without `super`. The request parser (`Env` in
// `src/classes.rs`) must answer the class hooks of formula's `CallEnv` (`class_name_of`, `class_descriptor_of`, `chain`):
// without them the parse of an object call on a subclass fails, and the read falls back to the raw path, with no fetch,
// no licence reason and no offline reason.

const RATE_SIG: &str = r#"{"args": {"base": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote", "date"], "returns": {"type": "number", "unit": {"of": {"arg": "quote"}, "per": {"arg": "base"}}}}"#;

/// A home on a clock after `ASOF`, holding the foreign class `PAIR_CLASS` (one read of its EUR/GBP cell) and the local
/// subclass `local/xsub` of it, whose own methods are `methods` (JSON members).
fn subclass_home(what: &str, up: &Upstream, methods: &str, cells: &[String]) -> (TempDir, datumesh_local::Resolver) {
    let dir = TempDir::new(what);
    let clock = ManualClock::new(BOUND_BASE);
    let r = resolver_at(&dir, up, &clock);
    let held = r.get(&format!("{PAIR_CLASS}(EUR, GBP).rate({DAY})?asof={ASOF}")).unwrap();
    assert_eq!(held.status, 200, "{}", String::from_utf8_lossy(&held.body));
    let parent =
        r.store().resolve_class_binding(PAIR_CLASS, END).unwrap().expect("the parent class is held").class_hash;
    let line = format!(
        r#"{{"class": "local/xsub", "bound": "{BOUND_SUB}", "descriptor": {{"keys": {{}}, "methods": {{{methods}}}, "order": [], "parent": "{parent}", "steward": {}}}}}"#,
        steward()
    );
    let mut lines = vec![line];
    lines.extend(cells.iter().cloned());
    r.publish(&write(&dir, "x.jsonl", &lines))
        .unwrap_or_else(|e| panic!("a local subclass of a foreign parent: {e:?}"));
    clock.set(LATER);
    (dir, r)
}

/// An inherited stored method, through the object form of the subclass, over a cell that is not held: online it is fetched
/// (source `Fetched`) and answers; offline the refusal is the plain read's of the defining class's cell.
#[test]
fn an_inherited_stored_method_of_a_local_subclass_is_fetched_or_refused_as_a_plain_read() {
    let up = upstream_classes();
    let (_dir, r) = subclass_home("sub-inherited", &up, "", &[]);
    let object = format!("local/xsub(EUR, USD).rate({DAY})?asof={ASOF}");
    let plain = format!(r#"{PAIR_CLASS}/rate(base: "EUR", quote: "USD", date: {DAY})?asof={ASOF}"#);
    r.set_offline(true);
    let want = r.get(&plain).unwrap();
    assert_eq!(want.status, 502, "{}", String::from_utf8_lossy(&want.body));
    let got = r.get(&object).unwrap();
    assert_eq!(got.status, 502, "{}", String::from_utf8_lossy(&got.body));
    assert_eq!(
        s(&envelope(&got.body), "error"),
        datumesh_local::FOREIGN_UNAVAILABLE,
        "{}",
        String::from_utf8_lossy(&got.body)
    );
    r.set_offline(false);
    let got = r.get(&object).unwrap();
    assert_eq!(got.status, 200, "{}", String::from_utf8_lossy(&got.body));
    assert_eq!(got.source, Source::Fetched);
    assert_eq!(s(&receipt(&got.body), "value"), "1.2");
    assert_eq!(s(receipt(&got.body).get("cell").unwrap(), "ns"), PAIR_CLASS, "the defining class's cell");
}

/// A subclass's own formula method over a restricted foreign cell: the object form is refused `unlicensed` (403) as the
/// function form is, and the function form of the method, `local/xsub/m(base: ..)`, gives the same answer.
#[test]
fn a_local_subclasss_own_method_is_refused_by_the_licence_gate_in_both_forms() {
    let up = upstream_classes();
    up.publish_lines(&[json::parse(
        format!(
            r#"{{"cell": {{"fn": "{PAIR_CLASS}/rate", "args": {{"base": {{"type": "string", "value": "EUR"}}, "date": {{"type": "date", "value": "{DAY}"}}, "quote": {{"type": "string", "value": "NOK"}}}}}}, "value": {{"type": "number", "value": "11.5"}}, "tx": "{TV}", "asof": "{TV}", "licence": "{RESTRICTED}", "summary": "A restricted test cell."}}"#
        )
        .as_bytes(),
    )
    .unwrap()]);
    let m = format!(
        r#""m": {{"formula": "{PAIR_CLASS}/rate(base: base, quote: quote, date: date)", "signature": {RATE_SIG}}}"#
    );
    let (_dir, r) = subclass_home("sub-gate", &up, &m, &[]);
    r.prefetch(&format!(r#"{PAIR_CLASS}/rate(base: "EUR", quote: "NOK", date: {DAY})"#), None, false).unwrap();
    r.set_offline(true);
    let function_form = r.get(&format!(r#"local/xsub/m(base: "EUR", quote: "NOK", date: {DAY})?asof={ASOF}"#)).unwrap();
    assert_eq!(function_form.status, 403, "{}", String::from_utf8_lossy(&function_form.body));
    assert_eq!(s(&envelope(&function_form.body), "outcome"), "unlicensed");
    let object = r.get(&format!("local/xsub(EUR, NOK).m({DAY})?asof={ASOF}")).unwrap();
    assert_eq!(object.status, 403, "{}", String::from_utf8_lossy(&object.body));
    assert_eq!(s(&envelope(&object.body), "outcome"), "unlicensed", "{}", String::from_utf8_lossy(&object.body));
    assert_eq!(object.detail, function_form.detail);
}

/// A chain `x(..).link().rate(..)`: `link` is the subclass's own stored method returning the key of a pair, held here; the
/// last cell, the foreign pair's `rate`, is not held. Online it is fetched and answers; offline it is the 502 refusal.
#[test]
fn a_chain_over_a_local_subclass_fetches_its_last_cell_or_refuses_offline() {
    let up = upstream_classes();
    let link_sig = r#"{"args": {"base": {"type": "string", "valid": false}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote"], "returns": {"classes": ["mesh-test.datumesh.com/ecb/fx_pair"], "type": "string"}}"#;
    let key = format!(r#"{PAIR_CLASS}(base:\"EUR\",quote:\"USD\")"#);
    let cell = format!(
        r#"{{"cell": {{"fn": "local/xsub/link", "args": {{"base": {{"type": "string", "value": "EUR"}}, "quote": {{"type": "string", "value": "USD"}}}}}}, "value": {{"type": "string", "value": "{key}"}}, "tx": "{CELL_AT}", "asof": "{CELL_AT}", "licence": "CC0-1.0", "summary": "A link."}}"#
    );
    let (_dir, r) = subclass_home("sub-chain", &up, &format!(r#""link": {{"stored": {link_sig}}}"#), &[cell]);
    let chain = format!("local/xsub(EUR, USD).link().rate({DAY})?asof={ASOF}");
    r.set_offline(true);
    let got = r.get(&chain).unwrap();
    assert_eq!(got.status, 502, "{}", String::from_utf8_lossy(&got.body));
    assert_eq!(
        s(&envelope(&got.body), "error"),
        datumesh_local::FOREIGN_UNAVAILABLE,
        "{}",
        String::from_utf8_lossy(&got.body)
    );
    r.set_offline(false);
    let got = r.get(&chain).unwrap();
    assert_eq!(got.status, 200, "{}", String::from_utf8_lossy(&got.body));
    assert_eq!(got.source, Source::Fetched);
    assert_eq!(s(&receipt(&got.body), "value"), "1.2");
}

// ---------------------------------------------------------------------------------------------
// Chains whose link is a foreign cell: `fx_link(EUR, USD).link().rate(DAY)`. `fx_link` is a class the test upstream gets here
// (keys base and quote, one stored method `link` returning a key of `PAIR_CLASS`).

const LINK_CLASS: &str = "mesh-test.datumesh.com/ecb/fx_link";
/// A clock after every binding and cell of the test mesh's classes world.
const MESH_CLOCK: &str = "2026-06-01T00:00:00.000000Z";

/// The test upstream with `fx_link` and one link cell: EUR/USD holds a key of `PAIR_CLASS`. (A link of another class cannot be
/// published: publish checks a value against its function's declared classes, SPEC 8.1; see `upstream_with_a_wrong_link`.)
fn upstream_with_links() -> Upstream {
    let up = upstream_classes();
    let key = r#"{"key_normalisation": "none", "type": "string"}"#;
    let link_sig = r#"{"args": {"base": {"type": "string", "valid": false}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote"], "returns": {"classes": ["mesh-test.datumesh.com/ecb/fx_pair"], "type": "string"}}"#;
    let class = format!(
        r#"{{"class": "{LINK_CLASS}", "bound": "{CLASSES_AT}", "descriptor": {{"keys": {{"base": {key}, "quote": {key}}}, "methods": {{"link": {{"stored": {link_sig}}}}}, "order": ["base", "quote"], "steward": {{"namespace": "{HOST}", "process": "https://{HOST}/classes/change"}}}}}}"#
    );
    let cell = |quote: &str, value: &str| {
        format!(
            r#"{{"cell": {{"fn": "{LINK_CLASS}/link", "args": {{"base": {{"type": "string", "value": "EUR"}}, "quote": {{"type": "string", "value": "{quote}"}}}}}}, "value": {{"type": "string", "value": {}}}, "tx": "{TV}", "asof": "{TV}", "licence": "CC0-1.0", "summary": "A link."}}"#,
            String::from_utf8(Value::String(value.into()).to_jcs()).unwrap()
        )
    };
    let lines = [class, cell("USD", &format!(r#"{PAIR_CLASS}(base:"EUR",quote:"USD")"#))];
    up.publish_lines(&lines.iter().map(|l| json::parse(l.as_bytes()).unwrap()).collect::<Vec<_>>());
    up
}

/// [`upstream_with_links`], and the link EUR/GBP holding a key of the verse class, which `link` does not declare, put into the
/// store directly and signed by the mesh's key: a value recorded before the rule, which publish would now refuse.
fn upstream_with_a_wrong_link() -> Upstream {
    use datumesh_core::{Arg, Cell, ReceiptBuilder, Scalar, Type};
    let up = upstream_with_links();
    let ns = format!("{HOST}/ecb/fx_link");
    let hash = up.store.resolve_binding(LINK_CLASS_LINK, END).unwrap().unwrap().fn_hash;
    let args = [("base", "EUR"), ("quote", "GBP")]
        .iter()
        .map(|(k, v)| (k.to_string(), Arg::Value(Scalar::from_lexical(Type::String, v).unwrap())))
        .collect();
    let cell = Cell { ns: ns.clone(), fn_name: "link".into(), fn_hash: hash, args };
    let value = format!(r#"{VERSE_CLASS}(book:"1",chapter:1,corpus:"quran",verse:2)"#);
    let r = ReceiptBuilder::new()
        .cell(cell.clone())
        .value(Scalar::from_lexical(Type::String, &value).unwrap())
        .valid(Default::default())
        .asof(TV)
        .tx(TV)
        .issued(TV)
        .publisher(&format!("{HOST}/ecb"))
        .signer_host(HOST)
        .licence("CC0-1.0")
        .summary("A link.")
        .sign(&upstream_key())
        .unwrap();
    let h = up.store.put_receipt(&receipt_bytes(&r)).unwrap();
    up.store.put_version(&cell.id(), TV, &h).unwrap();
    up
}

const LINK_CLASS_LINK: &str = "mesh-test.datumesh.com/ecb/fx_link/link";

fn chain_home(what: &str, up: &Upstream) -> (TempDir, datumesh_local::Resolver) {
    let dir = TempDir::new(what);
    let r = resolver_at(&dir, up, &ManualClock::new(MESH_CLOCK));
    (dir, r)
}

/// A chain that names no asof keeps what it fetches: online it answers 200, and offline, again, the same call answers 200
/// from what is held (the link's cell too).
#[test]
fn a_chain_without_an_asof_keeps_the_foreign_link_it_fetched() {
    let up = upstream_with_links();
    let (_dir, r) = chain_home("chain-no-asof", &up);
    let chain = format!("{LINK_CLASS}(EUR, USD).link().rate({DAY})");
    let first = r.get(&chain).unwrap();
    assert_eq!(first.status, 200, "{}", String::from_utf8_lossy(&first.body));
    assert_eq!(s(&receipt(&first.body), "value"), "1.2");
    r.set_offline(true);
    let again = r.get(&chain).unwrap();
    assert_eq!(again.status, 200, "offline, from what is held: {}", String::from_utf8_lossy(&again.body));
    assert_eq!(s(&receipt(&again.body), "value"), "1.2");
}

/// A link fetched from another host that holds a key outside the classes the method declares is refused when fetched: the
/// fetch checks every version's value against its function (`check_return_value`, datumesh-http `foreign.rs`) and answers
/// `E_KEY_ENCODING`, with no value, before anything is written; offline afterwards nothing of it is held. (The formula fault
/// `E_FORMULA_DISPATCH_KEY` is for such a link already in this machine's own store; no test of that here, the class and its
/// method would have to be bound locally first.) The code is read from the library, not run.
#[test]
fn a_key_outside_the_declared_classes_is_refused_when_fetched() {
    let up = upstream_with_a_wrong_link();
    let (_dir, r) = chain_home("chain-outside", &up);
    let call = format!("{LINK_CLASS}(EUR, GBP).link().rate({DAY})");
    let text = |reply: &Result<datumesh_local::Reply, datumesh_local::Error>| match reply {
        Ok(rep) => String::from_utf8_lossy(&rep.body).into_owned(),
        Err(e) => e.to_string(),
    };
    let got = r.get(&call);
    assert!(got.as_ref().map(|rep| rep.status != 200).unwrap_or(true), "served: {}", text(&got));
    assert!(text(&got).contains("E_KEY_ENCODING"), "{}", text(&got));
    assert!(!text(&got).contains("\"value\""), "no value: {}", text(&got));
    // Nothing was kept: offline, the same call is still not answered.
    r.set_offline(true);
    let again = r.get(&call);
    assert!(again.as_ref().map(|rep| rep.status != 200).unwrap_or(true), "kept: {}", text(&again));
}
