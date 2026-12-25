//! `define <name> --class <file>` takes the class file form that `publish` takes (PLAN-class-layer, "What local's define
//! must accept"; SPEC 16.1, 16.2, 16.3): methods given as `{"stored": <signature>}` or `{"formula": <source>, "signature":
//! <signature>}` beside function hashes, in one step; `this` and `super` inside such a class; the parent given by its hash,
//! as today, or by its name, which define looks up and prints back with its hash; and a formula whose body calls a method on
//! an object of a class bound locally. The MCP `define` tool takes the same class object.
//!
//! What the released CLI (0.7.1, a throwaway home, `--offline`) does today, run on 25 December:
//! * `define local/one --class one.json` with an inline method: `datumesh: define: E_SCHEMA: a method is a function hash`;
//! * a parent given by a class name, with or without inline methods, in `define` and in `publish`:
//!   `the callees could not be read: invalid input: E_CANON_HEX at class_hash: expected 64 lowercase hex digits`
//!   (the same text for an unknown name: no clear error);
//! * a parent by hash with inline methods: `E_SCHEMA: a method is a function hash`; with no methods it defines;
//! * `define local/x --formula 'local/one(A).b()' ...` on a class bound by `define --class` (hashes) or by `publish` (inline
//!   methods): `E_FORMULA_UNRESOLVED: local.invalid/one has no binding` (the plain read `local/one/b(k: "A")` defines);
//! * `publish` of a line with inline methods works, and so does one with `super` and a parent by hash.
//!
//! So the tests below that need an inline method, a parent by name or an object call fail today for those reasons; the
//! ones that keep the old form pass. The text of a new message is not fixed: the tests check that the error is clear
//! (names the parent, is not the hex error), not its words. What `define` prints back for a parent given by name is not
//! fixed either (a member beside `bound`, `fn_hash`, `name`, `tests`): the tests ask for the parent's name and hash
//! somewhere in the output.

mod common;

use common::*;
use datumesh_core::json::{self, Value};

const SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "1"}}"#;
const STEWARD: &str = r#"{"namespace": "local.invalid", "process": "https://local.invalid/classes/change"}"#;
const NO_ARGS: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
const ONE: &str = "local.invalid/one";

fn home() -> TempDir {
    let dir = TempDir::new("define-class-file");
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

fn write(dir: &TempDir, name: &str, text: &str) -> String {
    let p = dir.path().join(name);
    std::fs::write(&p, text).unwrap();
    p.to_string_lossy().into_owned()
}

fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

/// `local/one`: key `k`; `b` stored, `a` is `this.b() * 2`, as a class file.
fn one_file() -> String {
    format!(
        r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {{"stored": {SIG}}}, "a": {{"formula": {}, "signature": {SIG}}}}}, "order": ["k"], "steward": {STEWARD}}}"#,
        q("this.b() * 2")
    )
}

/// A subclass file: no key of its own, `parent` as given (a hash or a name), the methods `(name, source)`.
fn sub_file(parent: &str, methods: &[(&str, &str)]) -> String {
    let m: Vec<String> =
        methods.iter().map(|(n, src)| format!(r#""{n}": {{"formula": {}, "signature": {SIG}}}"#, q(src))).collect();
    format!(
        r#"{{"keys": {{}}, "methods": {{{}}}, "order": [], "parent": {}, "steward": {STEWARD}}}"#,
        m.join(", "),
        q(parent)
    )
}

/// The cell `local/one/b(k: "A")` = 10, as a line of `publish`.
const CELL_B: &str = r#"{"cell": {"fn": "local/one/b", "args": {"k": {"type": "string", "value": "A"}}}, "value": {"type": "number", "value": "10"}, "licence": "CC0-1.0", "summary": "A base value."}"#;

fn define_ok(dir: &TempDir, name: &str, file: &str) -> Value {
    let path = write(dir, &format!("{}.json", name.replace('/', "_")), file);
    let (code, out, err) = run(dir, &["define", name, "--class", &path]);
    assert_eq!(code, 0, "define {name}: {err}");
    json::parse(out.trim_end().as_bytes()).unwrap_or_else(|e| panic!("{out}: {e:?}"))
}

fn define_err(dir: &TempDir, name: &str, file: &str) -> (i32, String, String) {
    let path = write(dir, &format!("{}.json", name.replace('/', "_")), file);
    run(dir, &["define", name, "--class", &path])
}

fn describe_class(dir: &TempDir, name: &str) -> Option<Value> {
    let (code, out, _) = run(dir, &["describe", name]);
    let v = json::parse(out.trim_end().as_bytes()).ok()?;
    (code == 0 && v.get("kind").and_then(Value::as_str) == Some("class")).then_some(v)
}

fn class_hash(dir: &TempDir, name: &str) -> String {
    describe_class(dir, name)
        .unwrap_or_else(|| panic!("{name} is not a bound class"))
        .get("class_hash")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

/// The value of the receipt `get` printed.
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

fn publish_cell(dir: &TempDir) {
    publish_cell_for(dir, "local/one/b");
}

fn publish_cell_for(dir: &TempDir, function: &str) {
    let line = CELL_B.replace("local/one/b", function);
    let f = write(dir, "cell.jsonl", &format!("{line}\n"));
    let (code, _, err) = run(dir, &["publish", &f]);
    assert_eq!(code, 0, "publish the cell: {err}");
}

/// Whether the name is bound as a function now: a probe formula that reads it must define.
fn function_is_bound(dir: &TempDir, name: &str) -> bool {
    let (code, _, _) =
        run(dir, &["define", "local/probe", "--formula", &format!(r#"{name}(k: "A")"#), "--signature", NO_ARGS]);
    code == 0
}

// ---------------------------------------------------------------------------------------------------------------------

/// A class file with a stored and a formula method defines in one step: the class is bound, so are the two methods' names,
/// `describe` shows them, and the formula method reads the stored cell through `this`. Defined again unchanged, nothing is
/// new (`bound: false`) and the hash is the same.
#[test]
fn a_class_file_with_inline_methods_defines_in_one_step() {
    let dir = home();
    let out = define_ok(&dir, "local/one", &one_file());
    assert_eq!(out.get("bound"), Some(&Value::Bool(true)), "{out:?}");
    assert_eq!(s(&out, "name"), ONE);
    let hash = class_hash(&dir, "local/one");
    assert_eq!(s(&out, "fn_hash"), hash, "fn_hash is the class hash, as it is for a class of hashes");
    let d = describe_class(&dir, "local/one").unwrap();
    let methods = d.get("methods").and_then(Value::as_object).unwrap();
    assert_eq!(methods.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(s(&methods[0].1, "fn"), "local.invalid/one/a");
    assert_eq!(s(&methods[1].1, "fn"), "local.invalid/one/b");
    // The descriptor the class holds has hashes (16.1), not sources.
    let methods = d.get("descriptor").and_then(|x| x.get("methods")).and_then(Value::as_object).unwrap();
    for (m, h) in methods {
        let h = h.as_str().unwrap_or_else(|| panic!("{m}: the descriptor holds a hash"));
        assert_eq!(h.len(), 64, "{m}");
    }
    publish_cell(&dir);
    assert_eq!(got(&dir, r#"local/one(A).b()"#), "10");
    assert_eq!(got(&dir, r#"local/one(A).a()"#), "20", "`this.b() * 2`");
    // Again: nothing is new.
    let again = define_ok(&dir, "local/one", &one_file());
    assert_eq!(again.get("bound"), Some(&Value::Bool(false)), "{again:?}");
    assert_eq!(s(&again, "fn_hash"), hash);
}

/// `this` inside a class file: one formula method reads another through `this`, and a method's tests of the object are the
/// object's own (the keys are passed).
#[test]
fn this_works_inside_a_class_file() {
    let dir = home();
    let file = format!(
        r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {{"stored": {SIG}}}, "a": {{"formula": {}, "signature": {SIG}}}, "z": {{"formula": {}, "signature": {SIG}}}}}, "order": ["k"], "steward": {STEWARD}}}"#,
        q("this.b() * 2"),
        q("this.a() + this.b()")
    );
    define_ok(&dir, "local/one", &file);
    publish_cell(&dir);
    assert_eq!(got(&dir, r#"local/one(A).z()"#), "30");
    // Outside a method `this` is reserved: a class file's formula is a method's, so a plain function using it is refused as before.
    let (code, _, err) = run(&dir, &["define", "local/plain", "--formula", "this.b()", "--signature", NO_ARGS]);
    assert_ne!(code, 0);
    assert!(err.contains("E_FORMULA_RESERVED"), "{err}");
}

/// `super` inside a class file: a subclass method reads the parent's method as the parent has it; the parent given by hash.
#[test]
fn super_works_inside_a_class_file() {
    let dir = home();
    define_ok(&dir, "local/one", &one_file());
    publish_cell(&dir);
    let parent = class_hash(&dir, "local/one");
    let out = define_ok(&dir, "local/two", &sub_file(&parent, &[("b", "super.b() + 1000"), ("c", "this.b() * 3")]));
    assert_eq!(out.get("bound"), Some(&Value::Bool(true)), "{out:?}");
    assert_eq!(got(&dir, r#"local/two(A).b()"#), "1010", "the override reads the parent's b through super");
    assert_eq!(got(&dir, r#"local/two(A).c()"#), "3030", "this.b() is the subclass's own b");
    // The parent is what it was.
    assert_eq!(got(&dir, r#"local/one(A).b()"#), "10");
}

/// The parent may be given by its name; define looks it up and prints it back with its hash. The class is the one the same
/// file with the parent's hash gives: the descriptor holds the hash. Both spellings of the name (`local/one` and
/// `local.invalid/one`) find it.
#[test]
fn the_parent_may_be_given_by_name_and_is_printed_back_with_its_hash() {
    let dir = home();
    define_ok(&dir, "local/one", &one_file());
    publish_cell(&dir);
    let parent = class_hash(&dir, "local/one");
    let methods = [("c", "this.b() * 3"), ("d", "super.a() + 1")];
    let by_hash = define_ok(&dir, "local/by_hash", &sub_file(&parent, &methods));
    for (name, spelling) in [("local/by_name", "local/one"), ("local/by_full_name", ONE)] {
        let path = write(&dir, &format!("{}.json", name.replace('/', "_")), &sub_file(spelling, &methods));
        let (code, out, err) = run(&dir, &["define", name, "--class", &path]);
        assert_eq!(code, 0, "{spelling}: {err}");
        let v = json::parse(out.trim_end().as_bytes()).unwrap();
        // The old members are there, with the same meanings.
        assert_eq!(v.get("bound"), Some(&Value::Bool(true)), "{out}");
        assert_eq!(s(&v, "name"), format!("local.invalid/{}", name.trim_start_matches("local/")));
        // The same descriptor as with the hash: the same class hash.
        assert_eq!(s(&v, "fn_hash"), s(&by_hash, "fn_hash"), "{spelling}: the same class as the parent given by hash");
        // The parent, found by its name, is printed back with its hash (the member's name is not fixed).
        assert!(out.contains(&parent), "the parent's hash is printed back: {out}");
        assert!(out.contains(ONE), "the parent's name is printed back: {out}");
        // What is stored names the parent by hash (16.2).
        let d = describe_class(&dir, name).unwrap();
        assert_eq!(d.get("descriptor").and_then(|x| x.get("parent")).and_then(Value::as_str), Some(parent.as_str()));
    }
    assert_eq!(got(&dir, r#"local/by_name(A).c()"#), "30");
    assert_eq!(got(&dir, r#"local/by_name(A).d()"#), "21", "super.a() is the parent's a: 20, and 1");
    // A parent given by hash prints nothing it did not print before.
    assert!(!String::from_utf8_lossy(&by_hash.to_jcs()).contains("parent"), "{by_hash:?}");
}

/// An unknown parent name is a clear error: it says which name, it is not the hex-digits error of today, and nothing is bound
/// (neither the class nor its inline methods). A name that is a function, not a class, is the same kind of error.
#[test]
fn an_unknown_parent_name_is_a_clear_error_and_binds_nothing() {
    let dir = home();
    define_ok(&dir, "local/one", &one_file());
    for (parent, shown) in [("local/nope", "nope"), ("local/one/b", "one/b"), ("local/ONE", "ONE")] {
        let (code, out, err) = define_err(&dir, "local/four", &sub_file(parent, &[("c", "this.b() * 3")]));
        assert_ne!(code, 0, "{parent}: {out}");
        assert!(err.contains(shown), "{parent}: the error names the parent: {err}");
        assert!(!err.contains("E_CANON_HEX"), "{parent}: not the hex error: {err}");
        assert!(!err.contains("expected 64 lowercase hex"), "{parent}: {err}");
        assert!(describe_class(&dir, "local/four").is_none(), "{parent}: no class is bound");
        assert!(!function_is_bound(&dir, "local/four/c"), "{parent}: no method is bound");
    }
    // The same without methods.
    let (code, _, err) = define_err(&dir, "local/four", &sub_file("local/nope", &[]));
    assert_ne!(code, 0);
    assert!(err.contains("nope") && !err.contains("E_CANON_HEX"), "{err}");
}

/// Nothing is bound when any part fails: a method whose formula is refused, a signature that is wrong, or a name
/// that is not a method; the class's other methods (the stored one, defined first) are not left behind, and a class
/// already bound under the name keeps its binding.
#[test]
fn nothing_is_bound_when_any_part_fails() {
    let dir = home();
    let bad_formula = format!(
        r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {{"stored": {SIG}}}, "a": {{"formula": {}, "signature": {SIG}}}}}, "order": ["k"], "steward": {STEWARD}}}"#,
        q("this.b() * local/no_such_function(k: k)")
    );
    let bad_signature = format!(
        r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {{"stored": {SIG}}}, "a": {{"formula": {}, "signature": {{"args": {{}}, "returns": "string"}}}}}}, "order": ["k"], "steward": {STEWARD}}}"#,
        q("this.b() * 2")
    );
    let not_a_method = format!(
        r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {{"stored": {SIG}}}, "a": {{"formula": {}, "signature": {SIG}}}}}, "order": ["k"], "steward": {STEWARD}}}"#,
        q("this.missing() * 2")
    );
    for (what, file) in [
        ("a refused formula", &bad_formula),
        ("a wrong signature", &bad_signature),
        ("a method that is not there", &not_a_method),
    ] {
        let (code, out, err) = define_err(&dir, "local/bad", file);
        assert_ne!(code, 0, "{what}: {out}");
        assert!(!err.is_empty(), "{what}");
        assert!(describe_class(&dir, "local/bad").is_none(), "{what}: the class is not bound");
        assert!(!function_is_bound(&dir, "local/bad/b"), "{what}: the stored method defined first is not left behind");
        assert!(!function_is_bound(&dir, "local/bad/a"), "{what}: nor the formula method");
    }
    // A class already bound keeps its binding when a new file of the same name fails.
    define_ok(&dir, "local/one", &one_file());
    let before = class_hash(&dir, "local/one");
    let (code, _, _) = define_err(&dir, "local/one", &bad_formula);
    assert_ne!(code, 0);
    assert_eq!(class_hash(&dir, "local/one"), before);
    publish_cell(&dir);
    assert_eq!(got(&dir, r#"local/one(A).a()"#), "20", "the class still answers as it did");
}

/// The old form keeps working: methods defined one by one and the class given their hashes, a parent by hash and no
/// methods of its own; the same four members printed.
#[test]
fn the_old_form_with_hashes_keeps_working() {
    let dir = home();
    let (code, out, err) = run(&dir, &["define", "local/one/b", "--stored", "--signature", SIG]);
    assert_eq!(code, 0, "{err}");
    let b = s(&json::parse(out.trim_end().as_bytes()).unwrap(), "fn_hash");
    let file = format!(
        r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {}}}, "order": ["k"], "steward": {STEWARD}}}"#,
        q(&b)
    );
    let out = define_ok(&dir, "local/one", &file);
    assert_eq!(out.get("bound"), Some(&Value::Bool(true)));
    assert_eq!(s(&out, "name"), ONE);
    assert_eq!(s(&out, "fn_hash"), class_hash(&dir, "local/one"));
    assert_eq!(out.get("tests").and_then(Value::as_number_text), Some("0"));
    let parent = class_hash(&dir, "local/one");
    let sub =
        format!(r#"{{"keys": {{}}, "methods": {{}}, "order": [], "parent": {}, "steward": {STEWARD}}}"#, q(&parent));
    let out = define_ok(&dir, "local/two", &sub);
    assert_eq!(out.get("bound"), Some(&Value::Bool(true)));
    assert_eq!(
        describe_class(&dir, "local/two")
            .unwrap()
            .get("descriptor")
            .and_then(|d| d.get("parent"))
            .and_then(Value::as_str),
        Some(parent.as_str())
    );
    publish_cell(&dir);
    assert_eq!(got(&dir, r#"local/two(A).b()"#), "10", "an inherited method of a class by hash");
}

/// A file may mix a hash and a source among its methods.
#[test]
fn a_class_file_may_mix_hashes_and_sources() {
    let dir = home();
    let (code, out, err) = run(&dir, &["define", "local/one/b", "--stored", "--signature", SIG]);
    assert_eq!(code, 0, "{err}");
    let b = s(&json::parse(out.trim_end().as_bytes()).unwrap(), "fn_hash");
    let mixed = format!(
        r#"{{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {}, "a": {{"formula": {}, "signature": {SIG}}}}}, "order": ["k"], "steward": {STEWARD}}}"#,
        q(&b),
        q("this.b() * 5")
    );
    define_ok(&dir, "local/mixed", &mixed);
    publish_cell_for(&dir, "local/mixed/b");
    assert_eq!(got(&dir, r#"local/mixed(A).a()"#), "50");
}

/// `define local/x --formula "..."` whose body calls a method on an object of a class bound locally: today the class "is
/// not bound" (E_FORMULA_UNRESOLVED), whether it was bound by `define --class` or by `publish`. It defines, and the function
/// answers: the object's method, a key given as the function's own argument, and a method of a subclass.
#[test]
fn a_formula_may_call_a_method_on_an_object_of_a_class_bound_locally() {
    let dir = home();
    define_ok(&dir, "local/one", &one_file());
    publish_cell(&dir);
    let (code, out, err) = run(&dir, &["define", "local/x", "--formula", "local/one(A).b()", "--signature", NO_ARGS]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(s(&json::parse(out.trim_end().as_bytes()).unwrap(), "name"), "local.invalid/x");
    assert_eq!(got(&dir, "local/x()"), "10");
    // The key is the function's own argument; a formula method of the class.
    let (code, _, err) = run(&dir, &["define", "local/y", "--formula", "local/one(k).a() + 1", "--signature", SIG]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(got(&dir, r#"local/y(k: "A")"#), "21");
    // A class bound by `publish` is the same.
    let f = write(
        &dir,
        "pub.jsonl",
        &format!(
            r#"{{"class": "local/other", "descriptor": {{"keys": {{"k": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"b": {{"stored": {SIG}}}}}, "order": ["k"], "steward": {STEWARD}}}}}
"#
        ),
    );
    let (code, _, err) = run(&dir, &["publish", &f]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = run(&dir, &["define", "local/z", "--formula", "local/other(A).b()", "--signature", NO_ARGS]);
    assert_eq!(code, 0, "a class bound by publish: {err}");
    // A subclass of the class, defined by a class file with the parent's name.
    define_ok(&dir, "local/two", &sub_file("local/one", &[("c", "this.b() * 3")]));
    let (code, _, err) =
        run(&dir, &["define", "local/w", "--formula", "local/two(A).c() + local/two(A).b()", "--signature", NO_ARGS]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(got(&dir, "local/w()"), "40");
    // A class that is not bound is still refused, with the code it had.
    let (code, _, err) = run(&dir, &["define", "local/v", "--formula", "local/ghost(A).b()", "--signature", NO_ARGS]);
    assert_ne!(code, 0);
    assert!(err.contains("E_FORMULA_UNRESOLVED"), "{err}");
}

/// The MCP `define` tool takes the same class object: inline methods, a parent by name, and the clear error for an unknown
/// one with nothing bound. Its result keeps `name`, `hash`, `kind` ("class"), `call`, `uri` and `tests`.
#[test]
fn the_mcp_define_tool_takes_the_class_file_form_too() {
    use datumesh_local::mcp::{McpServer, Transport};
    use std::sync::Arc;
    const M: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
    let up = upstream();
    let dir = TempDir::new("define-class-mcp");
    let srv = McpServer::new(Arc::new(resolver(&dir, &up)));
    let call = |tool: &str, arguments: &str| -> Value {
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{{M},"name":{},"arguments":{arguments}}}}}"#,
            q(tool)
        );
        json::parse(srv.handle(&line, Transport::Stdio).expect("a response").as_bytes()).unwrap()
    };
    let result = |v: &Value| {
        v.get("result").cloned().unwrap_or_else(|| panic!("a result in {}", String::from_utf8_lossy(&v.to_jcs())))
    };
    let is_error = |v: &Value| result(v).get("isError") == Some(&Value::Bool(true));
    let text = |v: &Value| String::from_utf8_lossy(&v.to_jcs()).into_owned();
    let one = format!(r#"{{"name": "local/one", "class": {}}}"#, one_file());
    let v = call("define", &one);
    assert!(!is_error(&v), "{}", text(&v));
    let r = result(&v);
    let sc = r.get("structuredContent").unwrap_or_else(|| panic!("{}", text(&v)));
    assert_eq!(s(sc, "kind"), "class");
    assert_eq!(s(sc, "name"), ONE);
    let hash = s(sc, "hash");
    assert_eq!(hash.len(), 64);
    // A subclass with the parent by name.
    let sub = format!(r#"{{"name": "local/two", "class": {}}}"#, sub_file("local/one", &[("c", "this.b() * 3")]));
    let v = call("define", &sub);
    assert!(!is_error(&v), "{}", text(&v));
    let out = text(&v);
    assert!(out.contains(&hash), "the parent's hash is printed back: {out}");
    // An unknown parent name: an error that says so, nothing bound.
    let bad = format!(r#"{{"name": "local/four", "class": {}}}"#, sub_file("local/nope", &[("c", "this.b() * 3")]));
    let v = call("define", &bad);
    let out = text(&v);
    assert!(v.get("error").is_some() || is_error(&v), "{out}");
    assert!(out.contains("nope") && !out.contains("E_CANON_HEX"), "{out}");
    let d = call("describe", r#"{"id": "local/four"}"#);
    assert!(is_error(&d) || d.get("error").is_some() || !text(&d).contains("class_hash"), "{}", text(&d));
}
