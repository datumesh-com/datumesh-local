//! The coordinator's review of the warm-up source (build, 25 Dec; written from the message, before the source):
//! 1. `objects: "all"` is the class's own list (`extent.objects_from`, 16.1): (a) a class whose `objects_from` names two stored methods, an object
//!    in only one of them: both are listed; (b) a class with no list: the first stored method with exactly its keys is taken, and
//!    the note "names no list of its objects (extent.objects_from); took the objects of its stored method X" is on stderr and under
//!    "notes" in the last JSON line, in `--dry-run` and in a run (OPEN: `notes` is a top-level member of that line; "first" is the
//!    first by name).
//! 2. Key values are written by the key's declared type: (a) a class with a date key, a number key and a boolean key (bare
//!    literals in the call): the figures are made; (b) a string key holding another object's key encoding is written as a quoted
//!    string.
//! 3. Nothing is silent: errors (exit 2, the member named): a `month_of_year` that is not a number from 1 to 12, a non-string in
//!    `after`, in `view` (OPEN: not a member in the brief: an unknown-member error names it too) or in a period rule's `args`;
//!    notes (exit 0): an entry that expands to no question ("entry X: nothing to ask: ..."), a `keys` name that no entry's class
//!    has ("keys: K is a key of no entry's class").

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "warm_support/mod.rs"]
mod support;

use support::*;

const D: &str = "2026-01-05";

fn q2(s: &str) -> String {
    q(s)
}

/// Define `classes` (name, descriptor text) and publish `lines` in an existing home (reopened, then closed).
fn add(h: &Home, classes: &[(&str, String)], lines: &[String]) {
    let mut c = datumesh_local::Config::in_dir(&h.path).unwrap();
    c.offline = true;
    let clock = common::ManualClock::new("2026-11-16T10:00:00.000000Z");
    let r = datumesh_local::Resolver::open_with_clock(c, clock.clone()).unwrap();
    for (n, t) in classes {
        r.define_class(n, t.as_bytes()).unwrap_or_else(|e| panic!("define {n}: {e:?}"));
    }
    clock.set("2026-12-02T10:00:00.000000Z");
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&common::jsonl(&h.tmp, "more.jsonl", &refs)).unwrap_or_else(|e| panic!("{e:?}"));
}

fn at(s: &str) -> String {
    s.replace(T_PUB, "2026-12-02T10:00:00.000000Z")
}

fn sig(args: &[(&str, &str)], returns: &str) -> String {
    let a: Vec<String> = args.iter().map(|(k, d)| format!(r#""{k}": {d}"#)).collect();
    let o: Vec<String> = args.iter().map(|(k, _)| format!("\"{k}\"")).collect();
    format!(r#"{{"args": {{{}}}, "order": [{}], "returns": {returns}}}"#, a.join(", "), o.join(", "))
}

const NUM: &str = r#"{"type": "number", "unit": "1"}"#;
const KS: &str = r#"{"type": "string", "valid": false}"#;
const DAYV: &str = r#"{"type": "date", "valid": false, "view": true}"#;

fn class(keys: &str, order: &str, extent: &str, methods: &[(&str, String)]) -> String {
    let ms: Vec<String> = methods.iter().map(|(n, m)| format!("\"{n}\": {m}")).collect();
    format!(
        r#"{{"keys": {{{keys}}}, {extent}"methods": {{{}}}, "order": [{order}], "steward": {STEWARD}}}"#,
        ms.join(", ")
    )
}

fn stored(s: String) -> String {
    format!(r#"{{"stored": {s}}}"#)
}

fn formula(src: &str, s: String) -> String {
    format!(r#"{{"formula": {}, "signature": {s}}}"#, q2(src))
}

fn list_file(method: &str, extra: &str) -> String {
    format!(
        r#"{{"form": "warm-up/1", {extra}"days": {{"d": {{"every": "day", "back": "1 day"}}}}, "figures": [{{"name": "e", "method": "{method}", "objects": "all", "dates": "d"}}]}}"#
    )
}

fn notes(v: &datumesh_core::json::Value) -> Vec<String> {
    strings(v.get("notes"))
}

// 1 --------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_1a_a_class_with_from_naming_two_stored_methods_lists_the_objects_of_both() {
    let h = home("warm-o1a", &[], 0);
    let k = r#""k": {"key_normalisation": "none", "type": "string"}"#;
    let cls = class(
        k,
        r#""k""#,
        r#""extent": {"objects_from": ["a", "b"]}, "#,
        &[
            ("a", stored(sig(&[("k", KS)], NUM))),
            ("b", stored(sig(&[("k", KS)], NUM))),
            ("c", formula("1", sig(&[("k", KS), ("day", DAYV)], NUM))),
        ],
    );
    let lines: Vec<String> = [("a", "k1"), ("a", "k2"), ("b", "k2"), ("b", "k3")]
        .iter()
        .map(|(m, key)| at(&cell(&format!("local/two/{m}"), &[("k", "string", key)], "number", "1", "CC0-1.0")))
        .collect();
    add(&h, &[("local/two", cls)], &lines);
    let (code, list, err) = h.list(&list_file("local.invalid/two/c", ""), "2026-01-05", &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        strings(entry(&entries(&list), "e").get("objects")),
        ["k1", "k2", "k3"],
        "an object in one list only is listed"
    );
    assert!(notes(&list).is_empty(), "the class names its list: no note: {}", String::from_utf8_lossy(&list.to_jcs()));
}

const NO_LIST: &str = "names no list of its objects (extent.objects_from); took the objects of its stored method";

#[test]
fn case_1b_a_class_with_no_list_takes_its_first_stored_method_and_says_so() {
    let h = home("warm-o1b", &[], 0);
    let k = r#""k": {"key_normalisation": "none", "type": "string"}"#;
    let cls = class(
        k,
        r#""k""#,
        "",
        &[
            ("s1", stored(sig(&[("k", KS)], NUM))),
            ("s2", stored(sig(&[("k", KS)], NUM))),
            ("c", formula("1", sig(&[("k", KS), ("day", DAYV)], NUM))),
        ],
    );
    let lines: Vec<String> = [("s1", "k1"), ("s1", "k2"), ("s2", "k9")]
        .iter()
        .map(|(m, key)| at(&cell(&format!("local/nolist/{m}"), &[("k", "string", key)], "number", "1", "CC0-1.0")))
        .collect();
    add(&h, &[("local/nolist", cls)], &lines);
    let f = list_file("local.invalid/nolist/c", "");
    let (code, list, err) = h.list(&f, "2026-01-05", &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(strings(entry(&entries(&list), "e").get("objects")), ["k1", "k2"], "the first stored method: s1");
    assert!(err.contains(NO_LIST) && err.contains("s1"), "the note on stderr: {err}");
    assert!(
        notes(&list).iter().any(|n| n.contains(NO_LIST) && n.contains("s1")),
        "under notes: {}",
        String::from_utf8_lossy(&list.to_jcs())
    );
    // the same in a run
    let (code, out, err) = h.warm(&f, "2026-01-05", &[]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains(NO_LIST), "{err}");
    assert!(notes(&end_line(&out)).iter().any(|n| n.contains(NO_LIST)), "{out}");
}

// 2 --------------------------------------------------------------------------------------------------------------------------

/// A date key, a number key and a boolean key: an object's key is written as a bare literal in the call; the figure is made.
#[test]
fn case_2a_keys_of_a_date_a_number_and_a_boolean_are_written_by_their_type() {
    let h = home("warm-o2a", &[], 0);
    let keys = r#""d": {"type": "date"}, "n": {"type": "number", "unit": "1"}, "f": {"type": "boolean"}"#;
    let kd = r#"{"type": "date", "valid": false}"#;
    let kn = r#"{"type": "number", "unit": "1", "valid": false}"#;
    let kf = r#"{"type": "boolean", "valid": false}"#;
    let cls = class(
        keys,
        r#""d", "n", "f""#,
        r#""extent": {"objects_from": ["here"]}, "#,
        &[
            ("here", stored(sig(&[("d", kd), ("n", kn), ("f", kf)], NUM))),
            ("c", formula("1", sig(&[("d", kd), ("n", kn), ("f", kf), ("day", DAYV)], NUM))),
        ],
    );
    let line = at(&cell(
        "local/typed/here",
        &[("d", "date", "2026-01-05"), ("n", "number", "3"), ("f", "boolean", "true")],
        "number",
        "1",
        "CC0-1.0",
    ));
    add(&h, &[("local/typed", cls)], &[line]);
    let (code, out, err) = h.warm(&list_file("local.invalid/typed/c", ""), D, &[]);
    assert_eq!(code, 0, "{err}{out}");
    let end = end_line(&out);
    assert_eq!((num(&end, "asked"), num(&end, "made"), num(&end, "failed")), (1, 1, 0), "{out}");
    assert!(
        h.get_value("local.invalid/typed(2026-01-05, 3, true).c(2026-01-05)").is_some(),
        "the kept figure, asked with bare literals"
    );
}

/// A string key that holds another object's key encoding is written as a quoted string, as the canonical form has it.
#[test]
fn case_2b_a_key_holding_another_objects_encoding_is_written_as_a_quoted_string() {
    let h = home("warm-o2b", &[("a1", "x", true, 5)], 3);
    let kref = format!(r#"{{"type": "string", "classes": ["{ACCT}"], "valid": false}}"#);
    let cls = class(
        &format!(r#""who": {{"class": "{ACCT}"}}"#),
        r#""who""#,
        r#""extent": {"objects_from": ["here"]}, "#,
        &[
            ("here", stored(sig(&[("who", &kref)], NUM))),
            ("c", formula("1", sig(&[("who", &kref), ("day", DAYV)], NUM))),
        ],
    );
    let enc = format!(r#"{ACCT}(account:"a1")"#);
    let line = at(&cell("local/holder/here", &[("who", "string", &enc)], "number", "1", "CC0-1.0"));
    add(&h, &[("local/holder", cls)], &[line]);
    let (code, out, err) = h.warm(&list_file("local.invalid/holder/c", ""), D, &[]);
    assert_eq!(code, 0, "{err}{out}");
    let end = end_line(&out);
    assert_eq!((num(&end, "made"), num(&end, "failed")), (1, 0), "{out}");
}

// 3 --------------------------------------------------------------------------------------------------------------------------

fn bad(h: &Home, f: &str, member: &str) {
    let (code, _, err) = h.warm(f, D, &["--dry-run"]);
    assert_eq!(code, 2, "{member}: {err}");
    assert!(err.contains(member), "the member {member} is named: {err}");
}

#[test]
fn case_3_a_member_of_the_wrong_kind_is_an_error_naming_it() {
    let h = home("warm-o3", &[("a1", "x", true, 5)], 3);
    let ok = |days: &str, entry_extra: &str| {
        format!(
            r#"{{"form": "warm-up/1", "days": {{{days}}}, "figures": [{{"name": "e", "method": "{ACCT}/balance", "objects": ["a1"], "dates": "d"{entry_extra}}}]}}"#
        )
    };
    let every = r#""d": {"every": "day", "back": "1 day"}"#;
    // month_of_year: not a number from 1 to 12
    bad(&h, &ok(r#""d": {"day_of_month": 5, "month_of_year": [13], "back": "1 year"}"#, ""), "month_of_year");
    bad(&h, &ok(r#""d": {"day_of_month": 5, "month_of_year": ["3"], "back": "1 year"}"#, ""), "month_of_year");
    bad(&h, &ok(r#""d": {"day_of_month": 5, "month_of_year": [0], "back": "1 year"}"#, ""), "month_of_year");
    // a non-string in `after`, in `view`, in a period rule's `args`
    bad(&h, &ok(every, r#", "after": [5]"#), "after");
    bad(&h, &ok(every, r#", "view": [5]"#), "view");
    let periods = |a: &str| {
        format!(
            r#"{{"form": "warm-up/1", "periods": {{"p": {{"every_months": 3, "from_month": 2, "back": "1 year", "args": {a}}}}}, "figures": [{{"name": "e", "method": "{ACCT}/span", "objects": ["a1"], "args": {{"x": {{"periods": "p"}}}}}}]}}"#
        )
    };
    bad(&h, &periods(r#"["from", 5]"#), "args");
}

#[test]
fn case_3_an_entry_with_nothing_to_ask_and_a_keys_name_of_no_class_are_notes_not_errors() {
    let h = home("warm-o3n", &[("a1", "x", true, 5)], 3);
    // objects: [] (no objects) and a day rule with no day in the range
    let f = format!(
        r#"{{"form": "warm-up/1", "keys": {{"zzz": "1"}}, "days": {{"d": {{"every": "day", "back": "1 day"}}, "none": {{"day_of_month": 5, "month_of_year": [3], "back": "1 month"}}}},
        "figures": [{{"name": "noobj", "method": "{ACCT}/balance", "objects": [], "dates": "d"}},
                    {{"name": "noday", "method": "{ACCT}/balance", "objects": ["a1"], "dates": "none"}}]}}"#
    );
    let (code, out, err) = h.warm(&f, D, &[]);
    assert_eq!(code, 0, "notes, not errors: {err}");
    assert!(err.contains("entry noobj: nothing to ask:") && err.contains("entry noday: nothing to ask:"), "{err}");
    assert!(err.contains("keys: zzz is a key of no entry's class"), "{err}");
    let ns = notes(&end_line(&out));
    assert!(ns.iter().any(|n| n.starts_with("entry noobj: nothing to ask:")), "{out}");
    assert!(ns.iter().any(|n| n.starts_with("entry noday: nothing to ask:")), "{out}");
    assert!(ns.iter().any(|n| n == "keys: zzz is a key of no entry's class"), "{out}");
    assert_eq!(num(&end_line(&out), "asked"), 0, "{out}");
}
