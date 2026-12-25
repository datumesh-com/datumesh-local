//! `local/` inside a key (the accounting pack's question 4). Class `p` has one key, a link to class `c`.
//! `local/p(local.invalid/c("c1")).v()` answers today, and `local/p(local/c("c1")).v()` is `E_PARSE_URI`: a person must
//! type the long name inside and may use the short one outside. The ask: `local/` read the same way at any depth, in
//! the call forms of every surface (a cell read, a slice read, `describe`, `whatif`, and the MCP tools that take the
//! same text), and **the canonical address unchanged**: the receipt's cell, its arguments and its id are those of the
//! long form, with `local.invalid/` inside the key encoding, never the short name.
//!
//! The world: class `c` (key `k`); class `p` (key `c`, a link to `c`; methods `v(c)` and `vd(c, day)`); class `q`
//! (key `p`, a link to `p`; method `w(p)`), so that a request can nest two deep. Values: `p(c("c1")).v()` is 11,
//! `.vd(2026-01-01)` 21 and `.vd(2026-01-02)` 22, `q(p(c("c1"))).w()` 31.
//!
//! What the released CLI does today: every request below that has `local/` inside a key is `E_PARSE_URI`, so those tests
//! fail for that reason; the ones that spell the long name inside pass, and the tests of the error's text fail for it.
//! The words of `describe`'s and `whatif`'s output are not fixed beyond what the tests read (`kind`, `value`).
//!
//! Names are provisional.

mod common;
#[path = "support/tools.rs"]
mod tools;

use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_local::mcp::McpServer;
use tools::{is_error, structured, tool};

const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;
const KEY: &str = r#"{"key_normalisation": "none", "type": "string"}"#;
const C: &str = "local.invalid/c";
const P: &str = "local.invalid/p";

fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

fn link_arg(class: &str) -> String {
    format!(r#"{{"classes": ["{class}"], "type": "string", "valid": false}}"#)
}

fn num_sig(args: &[(&str, String)]) -> String {
    let a: Vec<String> = args.iter().map(|(n, d)| format!("\"{n}\": {d}")).collect();
    let o: Vec<String> = args.iter().map(|(n, _)| format!("\"{n}\"")).collect();
    format!(
        r#"{{"args": {{{}}}, "order": [{}], "returns": {{"type": "number", "unit": "1"}}}}"#,
        a.join(", "),
        o.join(", ")
    )
}

fn class_line(name: &str, key: &str, key_decl: &str, methods: &[(&str, String)]) -> String {
    let ms: Vec<String> = methods.iter().map(|(m, s)| format!(r#""{m}": {{"stored": {s}}}"#)).collect();
    format!(
        r#"{{"class": "local/{name}", "descriptor": {{"keys": {{"{key}": {key_decl}}}, "methods": {{{}}}, "order": ["{key}"], "steward": {STEWARD}}}}}"#,
        ms.join(", ")
    )
}

fn cell(function: &str, args: &[(&str, &str, &str)], value: &str) -> String {
    let a: Vec<String> =
        args.iter().map(|(k, t, v)| format!(r#""{k}": {{"type": "{t}", "value": {}}}"#, q(v))).collect();
    format!(
        r#"{{"cell": {{"fn": "{function}", "args": {{{}}}}}, "value": {{"type": "number", "value": "{value}"}}, "licence": "CC0-1.0", "summary": "A cell."}}"#,
        a.join(", ")
    )
}

/// The key encoding of `p(c("c1"))` as the resolver writes it (read from its own `resolved.call`): the key that is
/// a link is written bare, with the quotes of the inner encoding doubled.
fn p_of_c1() -> String {
    format!(r#"{P}(c:{C}(k:""c1""))"#)
}

fn world() -> Vec<String> {
    let c1 = format!(r#"{C}(k:"c1")"#);
    vec![
        class_line("c", "k", KEY, &[]),
        class_line(
            "p",
            "c",
            &format!(r#"{{"class": "{C}"}}"#),
            &[
                ("v", num_sig(&[("c", link_arg(C))])),
                ("vd", num_sig(&[("c", link_arg(C)), ("day", r#"{"type": "date", "valid": true}"#.to_string())])),
            ],
        ),
        class_line("q", "p", &format!(r#"{{"class": "{P}"}}"#), &[("w", num_sig(&[("p", link_arg(P))]))]),
        cell("local/p/v", &[("c", "string", &c1)], "11"),
        cell("local/p/vd", &[("c", "string", &c1), ("day", "date", "2026-01-01")], "21"),
        cell("local/p/vd", &[("c", "string", &c1), ("day", "date", "2026-01-02")], "22"),
        cell("local/q/w", &[("p", "string", &p_of_c1())], "31"),
    ]
}

fn home() -> TempDir {
    let dir = TempDir::new("inside-keys");
    common::in_dir_050(dir.path()).unwrap();
    let f = dir.path().join("world.jsonl");
    std::fs::write(&f, format!("{}\n", world().join("\n"))).unwrap();
    let (code, out, err) = run(&dir, &["publish", &f.to_string_lossy()]);
    assert_eq!(code, 0, "publish the world: {err}{out}");
    dir
}

fn run(dir: &TempDir, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), dir.path().to_string_lossy().into_owned(), "--offline".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// The same value with `resolved` (the call as written), `issued` and `sig` (when it was signed) taken out, at every depth.
fn scrub(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| {
                    // A slice envelope carries the clock of the read as its own `asof`; a receipt's `asof` is kept.
                    !matches!(k.as_str(), "resolved" | "issued" | "sig") && !(k == "asof" && v.get("members").is_some())
                })
                .map(|(k, x)| (k.clone(), scrub(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(scrub).collect()),
        other => other.clone(),
    }
}

fn get(dir: &TempDir, request: &str) -> Value {
    let (code, out, err) = run(dir, &["get", request]);
    assert_eq!(code, 0, "get {request}: {err}{out}");
    json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("{out}: {e:?}"))
}

fn receipt_of(env: &Value) -> Value {
    env.get("receipt").unwrap_or_else(|| panic!("no receipt in {}", String::from_utf8_lossy(&env.to_jcs()))).clone()
}

fn cell_id(env: &Value) -> String {
    datumesh_core::Receipt::from_value(&receipt_of(env)).unwrap().cell().id()
}

fn value(env: &Value) -> String {
    s(&receipt_of(env), "value")
}

/// Each `(short, long)` pair gives the same cell, the same value and the same canonical arguments; `long` is the
/// address the receipt must show.
fn same_cell(dir: &TempDir, pairs: &[(&str, &str)], want: &str) {
    for (short, long) in pairs {
        let (a, b) = (get(dir, short), get(dir, long));
        assert_eq!(value(&a), want, "{short}");
        assert_eq!(cell_id(&a), cell_id(&b), "{short}: the cell id is the long form's");
        assert_eq!(scrub(&receipt_of(&a)), scrub(&receipt_of(&b)), "{short}: the receipt states the same cell");
        let text = String::from_utf8_lossy(&receipt_of(&a).to_jcs()).into_owned();
        assert!(!text.contains("\"local/"), "{short}: no short name in the canonical address: {text}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// A cell read.

#[test]
fn a_short_name_inside_a_key_in_a_cell_read() {
    let dir = home();
    same_cell(
        &dir,
        &[
            (r#"local/p(local/c("c1")).v()"#, r#"local.invalid/p(local.invalid/c("c1")).v()"#),
            (r#"local/p(local/c("c1")).v()"#, r#"local/p(local.invalid/c("c1")).v()"#),
            (r#"local.invalid/p(local/c("c1")).v()"#, r#"local/p(local.invalid/c("c1")).v()"#),
            (r#"local/p(c: local/c("c1")).v()"#, r#"local/p(local.invalid/c("c1")).v()"#),
            (r#"local/p(local/c(k: "c1")).v()"#, r#"local/p(local.invalid/c("c1")).v()"#),
        ],
        "11",
    );
}

#[test]
fn a_short_name_inside_a_key_in_the_plain_read_of_a_method() {
    let dir = home();
    same_cell(&dir, &[(r#"local/p/v(c: local/c("c1"))"#, r#"local/p/v(c: local.invalid/c("c1"))"#)], "11");
}

/// Two deep: `local/` at the outer level and at both inner ones, in every mix.
#[test]
fn local_at_any_depth() {
    let dir = home();
    let long = r#"local.invalid/q(local.invalid/p(local.invalid/c("c1"))).w()"#;
    same_cell(
        &dir,
        &[
            (r#"local/q(local/p(local/c("c1"))).w()"#, long),
            (r#"local/q(local.invalid/p(local.invalid/c("c1"))).w()"#, long),
            (r#"local.invalid/q(local/p(local.invalid/c("c1"))).w()"#, long),
            (r#"local.invalid/q(local.invalid/p(local/c("c1"))).w()"#, long),
            (r#"local/q(local.invalid/p(local/c("c1"))).w()"#, long),
        ],
        "31",
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// A slice read.

#[test]
fn a_short_name_inside_a_key_in_a_slice_read() {
    let dir = home();
    for (short, long) in [
        (r#"local/p(local/c("c1")).vd(*)"#, r#"local.invalid/p(local.invalid/c("c1")).vd(*)"#),
        (r#"local/p/vd(c: local/c("c1"), day: *)"#, r#"local/p/vd(c: local.invalid/c("c1"), day: *)"#),
        (
            r#"local/p/vd(c: local/c("c1"), day: [2026-01-01..2026-01-02])"#,
            r#"local/p/vd(c: local.invalid/c("c1"), day: [2026-01-01..2026-01-02])"#,
        ),
    ] {
        let (a, b) = (get(&dir, short), get(&dir, long));
        assert_eq!(scrub(&a), scrub(&b), "{short}");
        let text = String::from_utf8_lossy(&a.to_jcs()).into_owned();
        assert!(!text.contains("\"local/"), "{short}: no short name in the canonical address: {text}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// describe.

#[test]
fn a_short_name_inside_a_key_in_describe() {
    let dir = home();
    // describe takes an object's key encoding (9.6), the form the resolver writes: the link bare, quotes doubled.
    let long = r#"local.invalid/p(c:local.invalid/c(k:""c1""))"#;
    let (code, want, err) = run(&dir, &["describe", long]);
    assert_eq!(code, 0, "the long form is described (a premise of this test): {err}{want}");
    for short in [
        r#"local/p(c:local/c(k:""c1""))"#,
        r#"local.invalid/p(c:local/c(k:""c1""))"#,
        r#"local/p(c:local.invalid/c(k:""c1""))"#,
    ] {
        let (code, out, err) = run(&dir, &["describe", short]);
        assert_eq!(code, 0, "describe {short}: {err}{out}");
        assert_eq!(
            scrub(&json::parse(out.trim_end().as_bytes()).unwrap()),
            scrub(&json::parse(want.trim_end().as_bytes()).unwrap()),
            "{short}"
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// whatif.

#[test]
fn a_short_name_inside_a_key_in_whatif() {
    let dir = home();
    for (request, cell) in [
        (r#"local/p(local/c("c1")).v()"#, r#"local/p(local/c("c1")).v()"#),
        (r#"local/p(local/c("c1")).v()"#, r#"local.invalid/p(local.invalid/c("c1")).v()"#),
        (r#"local.invalid/p(local.invalid/c("c1")).v()"#, r#"local/p(local/c("c1")).v()"#),
        (r#"local/q(local/p(local/c("c1"))).w()"#, r#"local/q(local/p(local/c("c1"))).w()"#),
    ] {
        let set = format!("{cell}=7");
        let (code, out, err) = run(&dir, &["whatif", request, "--set", &set, "--json"]);
        assert_eq!(code, 0, "whatif {request} --set {set}: {err}{out}");
        let v = json::parse(out.trim_end().as_bytes()).unwrap();
        assert_eq!(s(&v, "value"), "7", "{request} / {cell}: {out}");
    }
    // Nothing was stored: the real value is the recorded one.
    assert_eq!(value(&get(&dir, r#"local/p(local/c("c1")).v()"#)), "11");
}

// ---------------------------------------------------------------------------------------------------------------------
// MCP.

#[test]
fn a_short_name_inside_a_key_in_the_mcp_tools() {
    let dir = home();
    let up = upstream();
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    // get
    let want = value(&get(&dir, r#"local.invalid/p(local.invalid/c("c1")).v()"#));
    for request in [r#"local/p(local/c("c1")).v()"#, r#"local/q(local/p(local/c("c1"))).w()"#] {
        let v = tool(&srv, "get", &format!(r#"{{"request": {}}}"#, q(request)));
        assert!(!is_error(&v), "get {request}: {}", tools::jcs(&v));
        let sc = structured(&v);
        let got = sc
            .get("envelope")
            .and_then(|e| e.get("receipt"))
            .map(|r| s(r, "value"))
            .unwrap_or_else(|| panic!("{}", tools::jcs(sc)));
        assert_eq!(got, if request.contains("local/q") { "31" } else { want.as_str() }, "{request}");
    }
    // describe
    let v = tool(&srv, "describe", &format!(r#"{{"id": {}}}"#, q(r#"local/p(c:local/c(k:""c1""))"#)));
    assert!(!is_error(&v), "{}", tools::jcs(&v));
    // whatif
    let args = format!(
        r#"{{"request": {}, "overrides": [{{"cell": {}, "value": "7"}}]}}"#,
        q(r#"local/p(local/c("c1")).v()"#),
        q(r#"local/p(local/c("c1")).v()"#)
    );
    let v = tool(&srv, "whatif", &args);
    assert!(!is_error(&v), "{}", tools::jcs(&v));
    assert_eq!(s(structured(&v), "value"), "7");
}

// ---------------------------------------------------------------------------------------------------------------------
// The error says which part is wrong.

#[test]
fn a_bad_inner_name_is_named_in_the_error() {
    let dir = home();
    let (code, out, err) = run(&dir, &["get", r#"local/p(local/zzz("c1")).v()"#]);
    let text = format!("{err}{out}");
    assert_ne!(code, 0, "{text}");
    assert!(text.contains("zzz"), "the error names the inner part that is wrong: {text}");
    assert!(!text.contains("E_PARSE_URI"), "not the whole-request parse error: {text}");
}

#[test]
fn the_long_form_inside_still_answers() {
    let dir = home();
    assert_eq!(value(&get(&dir, r#"local/p(local.invalid/c("c1")).v()"#)), "11");
    assert_eq!(value(&get(&dir, r#"local.invalid/q(local.invalid/p(local.invalid/c("c1"))).w()"#)), "31");
}
