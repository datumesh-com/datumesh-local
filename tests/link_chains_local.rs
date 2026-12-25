//! Links in a row through local's `define` and `publish` (SPEC 16.3 "Links in a row", provisional; the accounting
//! pack's question 1). In a body, as in a request, `this.to_b().to_c().word()` follows recorded links to any depth.
//!
//! What the released CLI (0.7.1, a throwaway home, `--offline`) does today, from the question: a class given to
//! `publish` as one line with its methods inside, with a formula method that follows two links:
//! `E_FORMULA_UNRESOLVED: local.invalid/c is not bound`, though `c` is bound (published in the same file, before).
//! The cause is on local's side: the environment for the body holds the classes the source names (`a`, `b`), not the
//! ones a link's return leads to (`c`). The library's own side is `link_chains.rs` in `datumesh-formula`.
//!
//! So the tests with two or more links fail today for that reason; the control with one link, the request form and the
//! unknown-class tests pass (the last for the wrong reason, as noted there).
//!
//! The world: classes `a` to `e`, key `k` (no normalisation), each with a stored `word`, and stored links `a.to_b`,
//! `b.to_c`, `c.to_d`, `d.to_e`; `b2` is another class with `to_c`, and `a.to_any` returns a key of `b` or `b2`.
//! The formula methods are given to `a` by each test. `word` is `wb` at `b("b1")`, `wc` at `c("c1")`, `wd` at
//! `d("d1")`, `we` at `e("e1")`, and `wc2` at `c("c2")`.
//!
//! Names are provisional.

mod common;

use common::*;
use datumesh_core::json::{self, Value};

const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;
const WORD: &str = r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": "string"}"#;
const NO_ARGS_S: &str = r#"{"args": {}, "order": [], "returns": "string"}"#;
const KEY: &str = r#"{"key_normalisation": "none", "type": "string"}"#;

fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

fn link_sig(classes: &[&str]) -> String {
    let c: Vec<String> = classes.iter().map(|c| q(&format!("local.invalid/{c}"))).collect();
    format!(
        r#"{{"args": {{"k": {{"type": "string", "valid": false}}}}, "order": ["k"], "returns": {{"classes": [{}], "type": "string"}}}}"#,
        c.join(", ")
    )
}

/// A class line of `publish`: `name` (short), its stored links `(method, classes)` and its formula methods
/// `(method, source)`; always a stored `word`.
fn class_line(name: &str, links: &[(&str, &[&str])], formulas: &[(&str, &str)]) -> String {
    let mut ms = vec![format!(r#""word": {{"stored": {WORD}}}"#)];
    for (m, to) in links {
        ms.push(format!(r#""{m}": {{"stored": {}}}"#, link_sig(to)));
    }
    for (m, src) in formulas {
        ms.push(format!(r#""{m}": {{"formula": {}, "signature": {WORD}}}"#, q(src)));
    }
    format!(
        r#"{{"class": "local/{name}", "descriptor": {{"keys": {{"k": {KEY}}}, "methods": {{{}}}, "order": ["k"], "steward": {STEWARD}}}}}"#,
        ms.join(", ")
    )
}

fn cell_line(function: &str, k: &str, value: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "{function}", "args": {{"k": {{"type": "string", "value": "{k}"}}}}}}, "value": {{"type": "string", "value": {}}}, "licence": "CC0-1.0", "summary": "A cell."}}"#,
        q(value)
    )
}

fn obj(class: &str, k: &str) -> String {
    format!(r#"local.invalid/{class}(k:"{k}")"#)
}

/// The classes and the cells, with `a`'s formula methods as given.
fn world_lines(a_formulas: &[(&str, &str)]) -> Vec<String> {
    let mut lines = vec![
        class_line("e", &[], &[]),
        class_line("d", &[("to_e", &["e"])], &[]),
        class_line("c", &[("to_d", &["d"])], &[]),
        class_line("b", &[("to_c", &["c"])], &[]),
        class_line("b2", &[("to_c", &["c"])], &[]),
        class_line("a", &[("to_b", &["b"]), ("to_any", &["b", "b2"])], a_formulas),
    ];
    for (f, k, v) in [
        ("local/a/to_b", "a1", obj("b", "b1")),
        ("local/a/to_any", "a1", obj("b", "b1")),
        ("local/a/to_any", "a2", obj("b2", "x2")),
        ("local/b/to_c", "b1", obj("c", "c1")),
        ("local/b2/to_c", "x2", obj("c", "c2")),
        ("local/c/to_d", "c1", obj("d", "d1")),
        ("local/d/to_e", "d1", obj("e", "e1")),
        ("local/b/word", "b1", "wb".to_string()),
        ("local/c/word", "c1", "wc".to_string()),
        ("local/c/word", "c2", "wc2".to_string()),
        ("local/d/word", "d1", "wd".to_string()),
        ("local/e/word", "e1", "we".to_string()),
    ] {
        lines.push(cell_line(f, k, &v));
    }
    lines
}

fn home() -> TempDir {
    let dir = TempDir::new("link-chains");
    common::in_dir_050(dir.path()).unwrap();
    dir
}

fn run(dir: &TempDir, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), dir.path().to_string_lossy().into_owned(), "--offline".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn publish(dir: &TempDir, lines: &[String]) -> (i32, String, String) {
    let p = dir.path().join("world.jsonl");
    std::fs::write(&p, format!("{}\n", lines.join("\n"))).unwrap();
    run(dir, &["publish", &p.to_string_lossy()])
}

fn got(dir: &TempDir, request: &str) -> String {
    let (code, out, err) = run(dir, &["get", request]);
    assert_eq!(code, 0, "get {request}: {err}{out}");
    let env = json::parse(out.trim_end().as_bytes()).unwrap();
    assert_eq!(env.get("outcome").and_then(Value::as_str), Some("ok"), "{out}");
    env.get("receipt")
        .and_then(|r| r.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{out}"))
        .to_string()
}

/// The world published with `a`'s formula methods, which must succeed; the home.
fn published(a_formulas: &[(&str, &str)]) -> TempDir {
    let dir = home();
    let (code, out, err) = publish(&dir, &world_lines(a_formulas));
    assert_eq!(code, 0, "publish: {err}{out}");
    dir
}

// ---------------------------------------------------------------------------------------------------------------------

/// Control: one link in a body works today.
#[test]
fn one_link_in_a_formula_method() {
    let dir = published(&[("c1", "this.to_b().word()")]);
    assert_eq!(got(&dir, r#"local/a("a1").c1()"#), "wb");
}

/// The request form answers today, to any depth: this is the behaviour the body is asked to share.
#[test]
fn the_request_follows_the_links_today() {
    let dir = published(&[]);
    assert_eq!(got(&dir, r#"local/a("a1").to_b().to_c().word()"#), "wc");
    assert_eq!(got(&dir, r#"local/a("a1").to_b().to_c().to_d().to_e().word()"#), "we");
}

#[test]
fn two_links_in_a_formula_method_given_to_publish() {
    let dir = published(&[("c2", "this.to_b().to_c().word()")]);
    assert_eq!(got(&dir, r#"local/a("a1").c2()"#), "wc");
}

#[test]
fn three_links_in_a_formula_method_given_to_publish() {
    let dir = published(&[("c3", "this.to_b().to_c().to_d().word()")]);
    assert_eq!(got(&dir, r#"local/a("a1").c3()"#), "wd");
}

#[test]
fn four_links_in_a_formula_method_given_to_publish() {
    let dir = published(&[("c4", "this.to_b().to_c().to_d().to_e().word()")]);
    assert_eq!(got(&dir, r#"local/a("a1").c4()"#), "we");
}

#[test]
fn all_the_chains_in_one_class_line() {
    let dir = published(&[
        ("c1", "this.to_b().word()"),
        ("c2", "this.to_b().to_c().word()"),
        ("c3", "this.to_b().to_c().to_d().word()"),
        ("c4", "this.to_b().to_c().to_d().to_e().word()"),
    ]);
    for (m, want) in [("c1", "wb"), ("c2", "wc"), ("c3", "wd"), ("c4", "we")] {
        assert_eq!(got(&dir, &format!(r#"local/a("a1").{m}()"#)), want, "{m}");
    }
}

#[test]
fn a_link_with_several_classes_in_a_row() {
    let dir = published(&[("cany", "this.to_any().to_c().word()")]);
    assert_eq!(got(&dir, r#"local/a("a1").cany()"#), "wc");
    assert_eq!(got(&dir, r#"local/a("a2").cany()"#), "wc2");
}

/// `define local/x --formula ...` over classes bound in the home: the object form of the chain, and with the key as the
/// function's own argument.
#[test]
fn define_a_formula_that_follows_two_links() {
    let dir = published(&[]);
    let (code, _, err) = run(
        &dir,
        &["define", "local/x", "--formula", r#"local/a("a1").to_b().to_c().word()"#, "--signature", NO_ARGS_S],
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(got(&dir, "local/x()"), "wc");
    let (code, _, err) =
        run(&dir, &["define", "local/y", "--formula", "local/a(k).to_b().to_c().to_d().word()", "--signature", WORD]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(got(&dir, r#"local/y(k: "a1")"#), "wd");
}

/// A class in the middle that is not bound: an error that names it, not a silent success and not an internal text.
/// (`b.to_c` returns a key of `c`, which this home has never been given.) This passes today for the wrong reason: the
/// error is the same one that a bound class gets.
#[test]
fn a_class_in_the_middle_that_is_not_known_is_a_clear_error() {
    let dir = home();
    let lines = vec![
        class_line("b", &[("to_c", &["c"])], &[]),
        class_line("a", &[("to_b", &["b"])], &[("c2", "this.to_b().to_c().word()")]),
    ];
    let (code, out, err) = publish(&dir, &lines);
    let text = format!("{err}{out}");
    assert_ne!(code, 0, "an unknown class in the chain is not accepted: {text}");
    assert!(text.contains("local.invalid/c"), "the error names the class: {text}");
    assert!(!text.contains("E_CANON_HEX"), "{text}");
    // A formula defined alone says the same, with the code of an unbound name.
    let (code, _, err) = run(
        &dir,
        &["define", "local/z", "--formula", r#"local/a("a1").to_b().to_c().word()"#, "--signature", NO_ARGS_S],
    );
    assert_ne!(code, 0);
    assert!(err.contains("E_FORMULA_UNRESOLVED") || err.contains("local.invalid/c"), "{err}");
}
