//! The two language fixes the owner ordered on 7 Dec, written before the implementation.
//!
//! * A. A formula with no inputs is allowed. The spec has no rule refusing it: a computed receipt
//!   with no input receipts is a valid receipt (8.1: `inputs` is "what was read", empty when nothing
//!   was); its licence is the mesh's own, reason `no_inputs` (8.5 step 1: "the function read nothing,
//!   a constant, or only empty slices"; 10.3); its trust is `primary` when the namespace's host signed
//!   it with no inputs and no `source` (5.5, D29). Today the resolver refuses it (`Error::NoInputs`)
//!   in `define_formula_at` (so in define, define with tests and publish) and in `define` from a
//!   descriptor, and the error text says "a formula with no inputs: refused".
//! * B. A formula alias that resolves to nothing is `E_FORMULA_ALIAS` (15.7, 15.11: "An alias not in
//!   the alias map"), naming the alias and the prefix entry it went through. Today `@local/g9` is
//!   expanded through the prefix entry `local/` -> `local.invalid/` to `local.invalid/g9`, which has
//!   no binding, and the answer is `E_FORMULA_UNRESOLVED` naming only the expansion. A full name with
//!   no binding (no `@`) stays `E_FORMULA_UNRESOLVED` (15.11: "A function name with no binding").

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_core::{check_entitlement, KeyDocument, Receipt};
use datumesh_formula::definition::{define_function, Callee, Callees};
use datumesh_local::mcp::{McpServer, Transport};
use datumesh_local::Resolver;

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

/// The handover's signature: one number argument `x`, not valid-time; a bare number back.
const X_SIG: &str = r#"{"args": {"x": {"type": "number", "unit": "1", "valid": false}}, "order": ["x"], "returns": {"type": "number", "unit": "1"}}"#;
/// No arguments at all; a bare number back.
const CONST_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
/// No arguments; an instant back.
const ASOF_SIG: &str = r#"{"args": {}, "order": [], "returns": "instant"}"#;
/// The stored function of part B: `local.invalid/g1(a)`.
const G_SIG: &str = r#"{"args": {"a": {"type": "number", "unit": "1", "valid": false}}, "order": ["a"], "returns": {"type": "number", "unit": "1"}}"#;

const START: &str = "2026-11-01T00:00:00.000000Z";
const LATER: &str = "2026-11-15T12:00:00.000000Z";
/// Between `START` and `LATER`.
const BETWEEN: &str = "2026-11-10T00:00:00.000000Z";

/// The answer to `request`, which must be 200: its envelope and its receipt.
fn ok(r: &Resolver, request: &str) -> (Value, Value) {
    let a = r.get(request).unwrap();
    assert_eq!(a.status, 200, "{request}: {}", String::from_utf8_lossy(&a.body));
    (envelope(&a.body), receipt(&a.body))
}

/// What the spec says of a receipt with no input receipts, signed here for a cell under this
/// machine's namespace: `inputs` empty, no `source`, signed by `local.invalid` (the namespace's host),
/// so `trust` `primary` (5.5); its licence the mesh's own, entitled with reason `no_inputs` (8.5
/// step 1, 10.3); and it verifies.
fn assert_no_input_receipt(r: &Resolver, request: &str, env: &Value, rc: &Value) {
    assert!(matches!(rc.get("inputs"), Some(Value::Array(i)) if i.is_empty()), "{request}: {}", jcs(rc));
    assert!(rc.get("source").is_none(), "{request}: {}", jcs(rc));
    assert_eq!(s(rc.get("cell").unwrap(), "ns"), "local.invalid", "{request}");
    assert_eq!(s(rc, "computed_by"), format!("local.invalid#{}", r.key_id()), "{request}");
    assert_eq!(s(env, "trust"), "primary", "{request}: a receipt the namespace's host signed with no inputs (5.5)");
    // The licence: the mesh's own (8.5 step 1), and the entitlement check says `no_inputs` (10.3).
    assert_eq!(s(rc, "licence"), r.config().licence, "{request}");
    let parsed = Receipt::from_json(&rc.to_jcs()).unwrap();
    let kd = KeyDocument::from_json("local.invalid", &r.key_document()).unwrap();
    let e = check_entitlement(&parsed, Vec::<String>::new(), &kd).unwrap();
    assert!(e.entitled, "{request}: {e:?}");
    assert_eq!(e.reason.as_str(), "no_inputs", "{request}");
    // It verifies here (8.1: a receipt with empty inputs is a valid receipt).
    let v = r.verify(&rc.to_jcs());
    assert_eq!(v.get("ok"), Some(&Value::Bool(true)), "{request}: {}", jcs(&v));
}

fn jcs(v: &Value) -> String {
    String::from_utf8(v.to_jcs()).unwrap()
}

fn define_error(r: &Resolver, name: &str, source: &str, signature: &str) -> String {
    match r.define_formula(name, source, &sig(signature)) {
        Ok(d) => panic!("{name} = {source} was defined ({}), and should be refused", d.fn_hash),
        Err(e) => e.to_string(),
    }
}

// =====================================================================================================================
// A. A formula with no inputs

/// The handover's case: a formula over its arguments only, reading no cell.
#[test]
fn the_handovers_formula_over_its_arguments_only_is_defined_and_answers() {
    let up = upstream();
    let dir = TempDir::new("d-no-inputs-handover");
    let r = resolver(&dir, &up);
    let d = r.define_formula("local/no_inputs", "x * 2 + 1", &sig(X_SIG)).unwrap();
    assert_eq!(d.name, "local.invalid/no_inputs");
    assert!(d.bound);
    let request = "local.invalid/no_inputs(x: 4)";
    let (env, rc) = ok(&r, request);
    assert_eq!(s(&rc, "type"), "number");
    assert_eq!(s(&rc, "value"), "9");
    assert_no_input_receipt(&r, request, &env, &rc);
    // The full name defines the same function (already bound: nothing changes).
    assert!(!r.define_formula("local.invalid/no_inputs", "x * 2 + 1", &sig(X_SIG)).unwrap().bound);
}

/// A constant: no arguments, a literal body.
#[test]
fn a_constant_formula_defines_evaluates_and_its_receipt_verifies() {
    let up = upstream();
    let dir = TempDir::new("d-no-inputs-constant");
    let r = resolver(&dir, &up);
    let d = r.define_formula("local/answer", "40 + 2", &sig(CONST_SIG)).unwrap();
    assert_eq!(d.name, "local.invalid/answer");
    let request = "local/answer()";
    let (env, rc) = ok(&r, request);
    assert_eq!(s(&rc, "value"), "42");
    assert!(matches!(rc.get("cell").and_then(|c| c.get("args")), Some(Value::Object(m)) if m.is_empty()));
    assert_no_input_receipt(&r, request, &env, &rc);
    // With tests, in the same call (E6), as any formula.
    let tests = sig(r#"[{"call": "local.invalid/seven()", "expect": "7"}]"#);
    let t = r.define_formula_with_tests("local/seven", "7", &sig(CONST_SIG), &tests).unwrap();
    assert_eq!(t.name, "local.invalid/seven");
    let (_, rc7) = ok(&r, "local/seven()");
    assert_eq!(s(&rc7, "value"), "7");
}

/// A formula that reads only `asof()`: asof-dependent (15.12), still no inputs; its value is the
/// evaluation asof (D59).
#[test]
fn a_formula_reading_only_asof_works() {
    let up = upstream();
    let dir = TempDir::new("d-no-inputs-asof");
    let clock = ManualClock::new(START);
    let r = resolver_at(&dir, &up, &clock);
    r.define_formula("local/when", "asof()", &sig(ASOF_SIG)).unwrap();
    clock.set(LATER);
    let request = format!("local/when()?asof={BETWEEN}");
    let (env, rc) = ok(&r, &request);
    assert_eq!(s(&rc, "type"), "instant");
    assert_eq!(s(&rc, "value"), BETWEEN, "asof() is the evaluation asof (D59): {}", jcs(&rc));
    assert_no_input_receipt(&r, &request, &env, &rc);
    // Without `?asof=`: the evaluation asof is the clock's now.
    let (_, now) = ok(&r, "local/when()");
    assert_eq!(s(&now, "value"), LATER, "{}", jcs(&now));
}

/// No callee at all: what a formula with no reads is defined against.
struct NoCallees;

impl Callees for NoCallees {
    fn callee(&self, _name: &str, _at: &str) -> Result<Option<Callee>, String> {
        Ok(None)
    }
}

/// A descriptor written elsewhere (lang `formula`, `inputs` empty) is accepted by `define`.
#[test]
fn a_descriptor_of_a_formula_with_empty_inputs_is_accepted() {
    let up = upstream();
    let dir = TempDir::new("d-no-inputs-descriptor");
    let r = resolver(&dir, &up);
    // The canonical descriptor of `40 + 2`, as the formula library defines it (body the printed AST).
    let def = define_function("local.invalid/answer_d", "40 + 2", &sig(CONST_SIG), &BTreeMap::new(), &NoCallees, START)
        .unwrap();
    assert!(def.descriptor.inputs.is_empty());
    let bytes = def.descriptor.canonical();
    let d = r.define("local/answer_d", &bytes).unwrap();
    assert_eq!(d.name, "local.invalid/answer_d");
    assert_eq!(d.fn_hash, def.fn_hash);
    assert!(r.store().resolve_binding("local.invalid/answer_d", END).unwrap().is_some());
    let request = "local/answer_d()";
    let (env, rc) = ok(&r, request);
    assert_eq!(s(&rc, "value"), "42");
    assert_no_input_receipt(&r, request, &env, &rc);
}

/// Publish defines a formula line as define does: a constant formula line is published.
#[test]
fn publish_takes_a_formula_line_with_no_inputs() {
    let up = upstream();
    let dir = TempDir::new("d-no-inputs-publish");
    let clock = ManualClock::new(START);
    let r = resolver_at(&dir, &up, &clock);
    let file = jsonl(
        &dir,
        "answer.jsonl",
        &[
            r#"{"formula": "local/answer", "signature": {"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": "string"}, "source": "\"forty-two\""}"#,
        ],
    );
    let p = r.publish(&file).unwrap();
    assert_eq!(p.functions, 1);
    clock.set(LATER);
    let request = r#"local/answer(k: "a")"#;
    let (env, rc) = ok(&r, request);
    assert_eq!(s(&rc, "value"), "forty-two");
    assert_no_input_receipt(&r, request, &env, &rc);
}

/// `datumesh` text that says a formula with no inputs is refused: none is left in `src/` or `docs/`
/// (the error text "is a formula with no inputs: refused", and the doc comments "A formula with no
/// inputs is refused"). A line naming "no inputs" says nothing of a refusal.
#[test]
fn no_text_says_a_formula_with_no_inputs_is_refused() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    let mut stack = vec![root.join("src"), root.join("docs")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            for (i, line) in text.lines().enumerate() {
                let l = line.to_lowercase();
                if l.contains("no inputs") && l.contains("refus") {
                    found.push(format!("{}:{}: {}", p.strip_prefix(root).unwrap().display(), i + 1, line.trim()));
                }
            }
        }
    }
    assert!(found.is_empty(), "text still says a formula with no inputs is refused:\n{}", found.join("\n"));
}

fn rpc(server: &McpServer, method: &str, extra: &str) -> Value {
    const M: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
    let comma = if extra.is_empty() { "" } else { "," };
    let line = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{{{M}{comma}{extra}}}}}"#);
    json::parse(server.handle(&line, Transport::Stdio).expect("a response").as_bytes()).unwrap()
}

/// The MCP `define` of the old refusal's case (`tests/mcp_stdio.rs`, `local/const` = `1 + 1`) defines
/// it now, and its answer, the tool list and the instructions say nothing of a refusal.
#[test]
fn mcp_define_of_a_pure_formula_answers_defined_and_no_text_says_refused() {
    let up = upstream();
    let dir = TempDir::new("d-no-inputs-mcp");
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    let v = rpc(
        &srv,
        "tools/call",
        r#""name":"define","arguments":{"name":"local/const","formula":"1 + 1","signature":{"args":{},"order":[],"returns":{"type":"number","unit":"1"}}}"#,
    );
    let text = jcs(&v);
    let result = v.get("result").unwrap_or_else(|| panic!("a result in {text}"));
    assert_ne!(result.get("isError"), Some(&Value::Bool(true)), "{text}");
    assert!(!text.to_lowercase().contains("refused"), "{text}");
    assert!(!text.contains("no inputs"), "{text}");
    let d = result.get("structuredContent").expect("structuredContent");
    assert_eq!(s(d, "name"), "local.invalid/const", "{text}");
    let g = rpc(&srv, "tools/call", r#""name":"get","arguments":{"request":"local/const()"}"#);
    let a = g.get("result").and_then(|r| r.get("structuredContent")).unwrap_or_else(|| panic!("{}", jcs(&g)));
    assert_eq!(s(a.get("value").unwrap(), "value"), "2", "{}", jcs(&g));
    assert_eq!(s(a, "trust"), "primary", "{}", jcs(&g));
    // The tools' descriptions and the instructions: no line says such a formula is refused.
    for (method, extra) in [("tools/list", ""), ("server/discover", "")] {
        let t = jcs(&rpc(&srv, method, extra)).to_lowercase();
        assert!(!(t.contains("no inputs") && t.contains("refus")), "{method}: {t}");
    }
}

// =====================================================================================================================
// B. An alias that resolves to nothing

/// A resolver whose alias map is the default `local/` prefix entry and the exact entry `gee` ->
/// `local.invalid/g1`, with the stored function `local.invalid/g1(a)` and its one cell `g1(a: 1) = 5`.
fn alias_world(dir: &TempDir, up: &Upstream) -> (Resolver, Arc<ManualClock>) {
    let c = config(dir, up);
    std::fs::write(
        &c.aliases_file,
        r#"{"entries": [{"short": "local/", "full": "local.invalid/", "tx": "2026-01-01T00:00:00.000000Z"}, {"short": "gee", "full": "local.invalid/g1", "tx": "2026-01-01T00:00:00.000000Z"}]}"#,
    )
    .unwrap();
    let clock = ManualClock::new(START);
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    let file = jsonl(
        dir,
        "g1.jsonl",
        &[
            &format!(r#"{{"function": "local/g1", "bound": "{START}", "signature": {G_SIG}}}"#),
            r#"{"cell": {"fn": "local/g1", "args": {"a": {"type": "number", "value": "1"}}}, "value": {"type": "number", "value": "5"}, "tx": "2026-11-02T00:00:00.000000Z", "asof": "2026-11-02T00:00:00.000000Z", "licence": "CC0-1.0", "summary": "The g1 of 1."}"#,
        ],
    );
    r.publish(&file).unwrap();
    clock.set(LATER);
    (r, clock)
}

/// The handover's case: `@local/g9` goes through the prefix entry `local/` to `local.invalid/g9`,
/// which nothing binds: `E_FORMULA_ALIAS`, naming the alias and the entry; `@local/g1` resolves.
#[test]
fn an_alias_through_a_prefix_entry_to_nothing_is_e_formula_alias_naming_it_and_the_entry() {
    let up = upstream();
    let dir = TempDir::new("d-alias-prefix");
    let (r, _clock) = alias_world(&dir, &up);
    let e = define_error(&r, "local.invalid/alias_missing", "@local/g9(a: 1) + 1", CONST_SIG);
    assert!(e.contains("E_FORMULA_ALIAS"), "{e}");
    assert!(!e.contains("E_FORMULA_UNRESOLVED"), "{e}");
    assert!(e.contains("@local/g9"), "the alias as written: {e}");
    assert!(e.contains("local/"), "the prefix entry's short name: {e}");
    assert!(e.contains("local.invalid/"), "the prefix entry's full name: {e}");
    assert!(r.store().resolve_binding("local.invalid/alias_missing", END).unwrap().is_none());
    // The prefix entry stays: an alias through it to a bound name resolves.
    let d = r.define_formula("local.invalid/alias_ok", "@local/g1(a: 1) + 1", &sig(CONST_SIG)).unwrap();
    assert_eq!(d.name, "local.invalid/alias_ok");
    let (_, rc) = ok(&r, "local.invalid/alias_ok()");
    assert_eq!(s(&rc, "value"), "6");
}

/// An alias with no entry at all (no exact entry, no prefix entry) is `E_FORMULA_ALIAS` naming it.
#[test]
fn an_alias_with_no_entry_at_all_is_e_formula_alias_naming_it() {
    let up = upstream();
    let dir = TempDir::new("d-alias-none");
    let (r, _clock) = alias_world(&dir, &up);
    let e = define_error(&r, "local/nowhere", "@nowhere/f(a: 1) + 1", CONST_SIG);
    assert!(e.contains("E_FORMULA_ALIAS"), "{e}");
    assert!(e.contains("@nowhere/f"), "{e}");
    let bare = define_error(&r, "local/nobody", "@nobody(a: 1) + 1", CONST_SIG);
    assert!(bare.contains("E_FORMULA_ALIAS"), "{bare}");
    assert!(bare.contains("nobody"), "{bare}");
}

/// An exact entry (`gee` -> `local.invalid/g1`) still resolves.
#[test]
fn an_exact_alias_entry_still_resolves() {
    let up = upstream();
    let dir = TempDir::new("d-alias-exact");
    let (r, _clock) = alias_world(&dir, &up);
    r.define_formula("local/via_gee", "@gee(a: 1) + 1", &sig(CONST_SIG)).unwrap();
    let (_, rc) = ok(&r, "local/via_gee()");
    assert_eq!(s(&rc, "value"), "6");
}

/// A full name (no `@`) with no binding stays `E_FORMULA_UNRESOLVED` (15.7, 15.11).
#[test]
fn an_unbound_full_name_stays_e_formula_unresolved() {
    let up = upstream();
    let dir = TempDir::new("d-alias-full");
    let (r, _clock) = alias_world(&dir, &up);
    let e = define_error(&r, "local/full_missing", "local.invalid/g9(a: 1) + 1", CONST_SIG);
    assert!(e.contains("E_FORMULA_UNRESOLVED"), "{e}");
    assert!(!e.contains("E_FORMULA_ALIAS"), "{e}");
}
