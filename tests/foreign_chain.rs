//! Another mesh's classes in local (written 25 Dec, tests unreleased, source not compiled when written).
//! (2) a chain G <- P <- S on another mesh: G has the methods (`net` stored, `total` = net * 2), P (parent G) adds `p1`, S
//!     (parent P) overrides `p1` and adds `s1`. S's answer names G only (P writes nothing S inherits), so P is known by its
//!     hash alone: reading `S(row: "R1").s1()` first answers E_INPUT_UNAVAILABLE, the detail naming S and saying to describe the
//!     parent class first; after `describe P` the same read gives the figure (S/p1 = net + 100 = 101, s1 = 102).
//! (3) a method read by its cell URI first (`cell://<host>/shop/fc/total?row=R1`), then `shop/fc(row: "R1").total()` and the
//!     describe of the class in the same home: all answer (on the released 0.7.1 the second is E_NAME_UNBOUND for good).

mod common;

use common::*;
use datumesh_core::json::{self, Value};

fn sig_row() -> String {
    r#"{"args": {"row": {"type": "string", "valid": false}}, "order": ["row"], "returns": {"type": "number", "unit": "1"}}"#.to_string()
}

fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

fn class_line(name: &str, parent: Option<&str>, methods: &str) -> Value {
    let steward = format!(r#"{{"namespace": "{HOST}", "process": "https://{HOST}/classes/change"}}"#);
    let keys = if parent.is_some() { "{}" } else { r#"{"row": {"key_normalisation": "none", "type": "string"}}"# };
    let order = if parent.is_some() { "[]" } else { r#"["row"]"# };
    let p = parent.map(|h| format!(r#""parent": "{h}","#)).unwrap_or_default();
    json::parse(
        format!(
            r#"{{"bound": "{CLASSES_AT}", "class": "{name}", "descriptor": {{"keys": {keys}, "methods": {{{methods}}}, "order": {order}, {p} "steward": {steward}}}}}"#
        )
        .as_bytes(),
    )
    .unwrap()
}

fn net_cell(fc: &str, row: &str, v: &str) -> Value {
    json::parse(
        format!(
            r#"{{"cell": {{"fn": "{fc}/net", "args": {{"row": {{"type": "string", "value": "{row}"}}}}}}, "value": {{"type": "number", "value": "{v}"}}, "tx": "{CLASSES_AT}", "asof": "{CLASSES_AT}", "licence": "CC0-1.0", "summary": "A figure."}}"#
        )
        .as_bytes(),
    )
    .unwrap()
}

fn formula(src: &str) -> String {
    format!(r#"{{"formula": {}, "signature": {}}}"#, q(src), sig_row())
}

fn home(up: &Upstream, label: &str) -> (TempDir, datumesh_local::Resolver) {
    let dir = TempDir::new(label);
    let clock = ManualClock::new("2026-12-01T00:00:00.000000Z");
    let r = resolver_at(&dir, up, &clock);
    (dir, r)
}

fn class_hash(up: &Upstream, name: &str) -> String {
    up.store.resolve_class_binding(name, END).unwrap().unwrap().class_hash
}

// (2) -------------------------------------------------------------------------------------------------------------------------

#[test]
fn a_parent_known_by_its_hash_alone_is_described_first() {
    let up = upstream();
    let (g, p, s) = (format!("{HOST}/shop/g"), format!("{HOST}/shop/p"), format!("{HOST}/shop/s"));
    up.publish_lines(&[
        class_line(&g, None, &format!(r#""net": {{"stored": {}}}, "total": {}"#, sig_row(), formula("this.net() * 2"))),
        net_cell(&g, "R1", "1"),
    ]);
    up.publish_lines(&[class_line(&p, Some(&class_hash(&up, &g)), &format!(r#""p1": {{"stored": {}}}"#, sig_row()))]);
    // S overrides p1 (as a formula of the same signature) and adds s1
    up.publish_lines(&[class_line(
        &s,
        Some(&class_hash(&up, &p)),
        &format!(r#""p1": {}, "s1": {}"#, formula("this.net() + 100"), formula("this.p1() + 1")),
    )]);
    let (_dir, r) = home(&up, "foreign-chain");
    let call = format!(r#"{s}(row: "R1").s1()?asof={ASOF}"#);
    let first = r.get(&call).unwrap_or_else(|e| panic!("{e:?}"));
    let text = String::from_utf8_lossy(&first.body).into_owned();
    assert_ne!(first.status, 200, "{text}");
    assert!(text.contains("E_INPUT_UNAVAILABLE"), "{text}");
    // the advice is in the reply's `detail`, not in the envelope's body
    let detail = format!("{:?}", first.detail);
    assert!(
        detail.contains("shop/s") && detail.contains("describe"),
        "names the class and says to describe the parent first: {detail}"
    );
    // describe the parent class, then the same read gives the figure
    let d = r.describe(&p).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(d.status, 200, "{}", String::from_utf8_lossy(&d.body));
    let again = r.get(&call).unwrap();
    assert_eq!(again.status, 200, "{}", String::from_utf8_lossy(&again.body));
    assert_eq!(s_of(&again.body), "102");
}

fn s_of(body: &[u8]) -> String {
    json::parse(body)
        .unwrap()
        .get("receipt")
        .and_then(|r| r.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(body)))
        .to_string()
}

// (3) -------------------------------------------------------------------------------------------------------------------------

/// A method read by its cell URI first, then by the object form and by describe of the class, in the same home: all answer.
#[test]
fn a_cell_uri_read_first_does_not_make_the_object_form_unbound() {
    let up = upstream();
    let fc = format!("{HOST}/shop/fc");
    up.publish_lines(&[
        class_line(
            &fc,
            None,
            &format!(r#""net": {{"stored": {}}}, "total": {}"#, sig_row(), formula("this.net() * 2")),
        ),
        net_cell(&fc, "R1", "1"),
    ]);
    let (_dir, r) = home(&up, "foreign-cell-first");
    let by_uri = r.get(&format!("cell://{fc}/total?row=R1&asof={ASOF}")).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(by_uri.status, 200, "{}", String::from_utf8_lossy(&by_uri.body));
    assert_eq!(s_of(&by_uri.body), "2");
    let object = r.get(&format!(r#"{fc}(row: "R1").total()?asof={ASOF}"#)).unwrap();
    assert_eq!(object.status, 200, "the object form after the cell URI: {}", String::from_utf8_lossy(&object.body));
    assert_eq!(s_of(&object.body), "2");
    let d = r.describe(&fc).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(d.status, 200, "{}", String::from_utf8_lossy(&d.body));
}

/// What a home says of when the class began (written 25 Dec, tests unreleased; needs the store change that lets `bind_class`
/// accept a method already bound from the same `tx`, so it fails until the coordinator pins it). After the class is held, the
/// binding of `shop/fc` and of `shop/fc/total` both begin at the class's own `since` (the host's binding of the class); the
/// object form `?asof=<since>` finds the class, and one microsecond before it is E_NAME_UNBOUND. A home that asked by the call
/// form first and one that asked by the cell URI first answer alike. NOT WRITTEN: "an exported bundle names `shop/fc/total` once
/// among its bindings": I do not know the export call for another host's names.
#[test]
fn the_class_and_its_method_begin_at_the_classs_own_since_in_both_orders() {
    let up = upstream();
    let fc = format!("{HOST}/shop/fc");
    up.publish_lines(&[
        class_line(
            &fc,
            None,
            &format!(r#""net": {{"stored": {}}}, "total": {}"#, sig_row(), formula("this.net() * 2")),
        ),
        net_cell(&fc, "R1", "1"),
    ]);
    let since = up.store.resolve_class_binding(&fc, END).unwrap().expect("the host's binding").tx;
    assert_eq!(since, CLASSES_AT);
    let before = "2026-02-01T23:59:59.999999Z";
    let begin = |r: &datumesh_local::Resolver| -> (String, String) {
        let c = r.store().resolve_class_binding(&fc, END).unwrap().expect("the class is held").tx;
        let m = r.store().resolve_binding(&format!("{fc}/total"), END).unwrap().expect("the method is bound").tx;
        (c, m)
    };
    // home A: the cell URI first
    let (_da, a) = home(&up, "foreign-since-a");
    assert_eq!(a.get(&format!("cell://{fc}/total?row=R1&asof={ASOF}")).unwrap().status, 200);
    // the cell URI alone holds the method and not its class: the class is held once the call form is asked
    assert_eq!(a.get(&format!(r#"{fc}(row: "R1").total()?asof={ASOF}"#)).unwrap().status, 200);
    // home B: the call form first
    let (_db, b) = home(&up, "foreign-since-b");
    assert_eq!(b.get(&format!(r#"{fc}(row: "R1").total()?asof={ASOF}"#)).unwrap().status, 200);
    for (name, r) in [("cell URI first", &a), ("call form first", &b)] {
        let (c, m) = begin(r);
        assert_eq!(
            (c.as_str(), m.as_str()),
            (since.as_str(), since.as_str()),
            "{name}: both begin at the class's own since"
        );
        let at = r.get(&format!(r#"{fc}(row: "R1").total()?asof={since}"#)).unwrap();
        assert_eq!(at.status, 200, "{name}: at the since the class is found: {}", String::from_utf8_lossy(&at.body));
        let early = r.get(&format!(r#"{fc}(row: "R1").total()?asof={before}"#)).unwrap();
        assert_ne!(early.status, 200, "{name}");
        assert!(
            String::from_utf8_lossy(&early.body).contains("E_NAME_UNBOUND"),
            "{name}: {}",
            String::from_utf8_lossy(&early.body)
        );
    }
    assert_eq!(begin(&a), begin(&b), "the two homes answer alike");
}
