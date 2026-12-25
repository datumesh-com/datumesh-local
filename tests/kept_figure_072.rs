//! A kept figure given as today's (REPORT-a-kept-figure-that-took-another-way.md; PUSH-25-12/repro/kept-figure-new-input.py and
//! kept-figure-caught-fault.py), through the command line of the RELEASED line (0.7.1: no class layer). Written, NOT compiled or
//! run by me. Every step (define, publish, get) is its own `datumesh_local::cli::run` on one `--home` with `--offline`, as the
//! scripts do: a new process each time is what shows the fault. Test 4 uses ONE long-lived `Resolver` over the same home,
//! the publishes still made by `cli::run`.
//!
//! What each test gets on 0.7.1 (the old figure, which the assertion message names):
//! * form 1 (tests `form1_*`): step "c 99, ask" gives 10 (the right figure is 99) when the question between "a 2" and "c 99"
//!   was asked; it is right (99) when it was not asked; a figure above `top` gives 10 as well. The report's table: 20 for 12, 60 for 36.
//! * form 2 (tests `form2_*`): `d` right, `p` right, `q` the fallback "10" (the right figure is "good"); on 0.6.0 to 0.7.0 `p` too.
//! * the numbers of the report (`invoice_*`): price 20 where 12 is right, invoice 60 where 36 is right.
//!
//! The tests that are right on 0.7.1 (form 1 without the question; `d` and `p` of form 2) are guards: they must stay green.

mod common;

use common::*;
use datumesh_core::json;
use datumesh_local::Resolver;

fn cli(dir: &TempDir, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), dir.path().to_string_lossy().into_owned(), "--offline".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn ok(dir: &TempDir, args: &[&str]) -> String {
    let (code, out, err) = cli(dir, args);
    assert_eq!(code, 0, "{args:?}: {out} {err}");
    out
}

fn sig(arg: &str, ty: &str) -> String {
    let returns = if ty == "number" { r#"{"type":"number","unit":"1"}"# } else { r#""string""# };
    format!(r#"{{"args":{{"{arg}":{{"type":"string","valid":false}}}},"order":["{arg}"],"returns":{returns}}}"#)
}

fn stored(dir: &TempDir, name: &str, arg: &str, ty: &str) {
    ok(dir, &["define", &format!("local/{name}"), "--stored", "--signature", &sig(arg, ty)]);
}

fn formula(dir: &TempDir, name: &str, arg: &str, ty: &str, source: &str) {
    ok(dir, &["define", &format!("local/{name}"), "--formula", source, "--signature", &sig(arg, ty)]);
}

/// Publishes one cell of `local/<name>` with its one argument `arg` = "x", by `cli::run`.
fn put(dir: &TempDir, name: &str, arg: &str, ty: &str, v: &str) {
    let line = format!(
        r#"{{"cell": {{"fn": "local/{name}", "args": {{"{arg}": {{"type": "string", "value": "x"}}}}}}, "value": {{"type": "{ty}", "value": "{v}"}}, "licence": "CC0-1.0", "summary": "t"}}"#
    );
    let path = jsonl(dir, "r.jsonl", &[&line]);
    ok(dir, &["publish", &path.to_string_lossy()]);
}

fn call(name: &str, arg: &str) -> String {
    format!(r#"local.invalid/{name}({arg}: "x")"#)
}

/// The value of a get by its own process.
fn get(dir: &TempDir, target: &str) -> String {
    let out = ok(dir, &["get", target]);
    let env = json::parse(out.lines().next().unwrap().as_bytes()).unwrap();
    s(&env.get("receipt").cloned().unwrap_or_else(|| panic!("no receipt: {out}")), "value")
}

/// The value of a get by a long-lived resolver.
fn rget(r: &Resolver, target: &str) -> String {
    let g = r.get(target).unwrap();
    assert_eq!(g.status, 200, "{}", String::from_utf8_lossy(&g.body));
    s(&receipt(&g.body), "value")
}

fn home(what: &str) -> TempDir {
    let dir = TempDir::new(what);
    datumesh_local::Config::in_dir(dir.path()).unwrap();
    dir
}

// ---- form 1: a formula changes its way and the value happens to be equal ----

const TOP: &str =
    r#"if local.invalid/lina(id: id) = "1" then local.invalid/linb(kb: id) else local.invalid/linc(kc: id)"#;

fn form1_world(dir: &TempDir) {
    stored(dir, "lina", "id", "string");
    stored(dir, "linb", "kb", "string");
    stored(dir, "linc", "kc", "string");
    formula(dir, "top", "id", "string", TOP);
    formula(dir, "above", "id", "string", &call("top", "id").replace(r#""x""#, "id"));
}

/// `asked`: the figure asked (top or above); `between`: asked after "a 2" too. Old figure on 0.7.1 at the last two asks: "10".
fn form1(asked: &str, between: bool) {
    let dir = home("kept1");
    form1_world(&dir);
    put(&dir, "lina", "id", "string", "1");
    put(&dir, "linb", "kb", "string", "10");
    put(&dir, "linc", "kc", "string", "10");
    let t = call(asked, "id");
    assert_eq!(get(&dir, &t), "10");
    put(&dir, "lina", "id", "string", "2");
    if between {
        assert_eq!(get(&dir, &t), "10", "a is 2 now: the way is c, 10 as well");
    }
    put(&dir, "linc", "kc", "string", "99");
    let (first, second) = (get(&dir, &t), get(&dir, &t));
    let note = if between { "0.7.1 gives the old figure \"10\" here" } else { "0.7.1 is right here too" };
    assert_eq!(first, "99", "{asked}, question between={between}: the first ask after c 99 ({note})");
    assert_eq!(second, "99", "{asked}: the second ask ({note})");
}

#[test]
fn form1_top_with_the_question_between() {
    form1("top", true);
}

#[test]
fn form1_a_figure_above_top_with_the_question_between() {
    form1("above", true);
}

#[test]
fn form1_top_without_the_question_between_guard() {
    form1("top", false);
}

#[test]
fn form1_a_figure_above_top_without_the_question_between_guard() {
    form1("above", false);
}

/// Test 4: one long-lived Resolver asked before and after; the publishes by `cli::run` on the same home. 0.7.1: "10" at the end.
fn form1_resolver(asked: &str) {
    let dir = home("kept1r");
    form1_world(&dir);
    put(&dir, "lina", "id", "string", "1");
    put(&dir, "linb", "kb", "string", "10");
    put(&dir, "linc", "kc", "string", "10");
    let r = Resolver::open(datumesh_local::Config::in_dir(dir.path()).unwrap()).unwrap();
    r.set_offline(true);
    let t = call(asked, "id");
    assert_eq!(rget(&r, &t), "10");
    put(&dir, "lina", "id", "string", "2");
    assert_eq!(rget(&r, &t), "10");
    put(&dir, "linc", "kc", "string", "99");
    assert_eq!(rget(&r, &t), "99", "{asked}, one resolver: 0.7.1 gives the old figure \"10\"");
    assert_eq!(rget(&r, &t), "99", "{asked}, one resolver, asked again: 0.7.1 gives \"10\"");
}

#[test]
fn form1_with_one_long_lived_resolver() {
    form1_resolver("top");
}

#[test]
fn form1_above_with_one_long_lived_resolver() {
    form1_resolver("above");
}

// ---- form 2: a fallback was used and the real value arrives later ----

fn form2_world(dir: &TempDir) {
    stored(dir, "lina", "id", "string");
    stored(dir, "linb", "kb", "string");
    let e = r#"first(filter(local.invalid/lina(id: [id .. id]), v -> v = "good"))"#;
    formula(dir, "e", "id", "string", e);
    formula(dir, "d", "id", "string", r#"otherwise(local.invalid/e(id: id), local.invalid/linb(kb: id))"#);
    formula(dir, "p", "id", "string", r#"local.invalid/d(id: id)"#);
    formula(dir, "q", "id", "string", r#"local.invalid/p(id: id)"#);
}

/// Each in a home of its own. On 0.7.1: d and p right, q "10" (the fallback). `old` is what 0.7.1 gives.
fn form2(asked: &str, old: &str) {
    let dir = home("kept2");
    form2_world(&dir);
    put(&dir, "lina", "id", "string", "bad");
    put(&dir, "linb", "kb", "string", "10");
    let t = call(asked, "id");
    assert_eq!(get(&dir, &t), "10", "the fallback while a is bad");
    put(&dir, "lina", "id", "string", "good");
    let (first, second) = (get(&dir, &t), get(&dir, &t));
    assert_eq!(first, "good", "{asked}: 0.7.1 gives {old}");
    assert_eq!(second, "good", "{asked}, asked twice: 0.7.1 gives {old}");
}

#[test]
fn form2_d_guard() {
    form2("d", "\"good\" (right)");
}

#[test]
fn form2_p_guard_wrong_on_0_6_to_0_7_0() {
    form2("p", "\"good\" (right; 0.6.0 to 0.7.0 give the fallback \"10\")");
}

#[test]
fn form2_q() {
    form2("q", "the fallback \"10\"");
}

/// Test 4 for form 2: one long-lived Resolver asked before and after (0.7.1: q gives "10").
#[test]
fn form2_q_with_one_long_lived_resolver() {
    let dir = home("kept2r");
    form2_world(&dir);
    put(&dir, "lina", "id", "string", "bad");
    put(&dir, "linb", "kb", "string", "10");
    let r = Resolver::open(datumesh_local::Config::in_dir(dir.path()).unwrap()).unwrap();
    r.set_offline(true);
    let t = call("q", "id");
    assert_eq!(rget(&r, &t), "10");
    put(&dir, "lina", "id", "string", "good");
    assert_eq!(rget(&r, &t), "good", "one resolver: 0.7.1 gives the fallback \"10\"");
    assert_eq!(rget(&r, &t), "good", "one resolver, asked again: 0.7.1 gives \"10\"");
}

// ---- the numbers of the report: the price of a customer, and the invoice above it ----

const PRICE: &str = r#"if local.invalid/size(cust: cust) < 100 then local.invalid/list(sku: cust) else local.invalid/contract(deal: cust)"#;

/// size 50 and 500, list and contract price 20, then the contract price 12: price 12 and the invoice (three pieces) 36.
/// 0.7.1: price 20 and invoice 60. Numbers compared by value.
fn invoice(size_after: &str, between: bool) {
    let dir = home("kept3");
    stored(&dir, "size", "cust", "number");
    stored(&dir, "list", "sku", "number");
    stored(&dir, "contract", "deal", "number");
    formula(&dir, "price", "cust", "number", PRICE);
    formula(&dir, "invoice", "cust", "number", r#"local.invalid/price(cust: cust) * 3"#);
    let num = |v: &str| v.parse::<f64>().unwrap_or_else(|_| panic!("not a number: {v}"));
    put(&dir, "size", "cust", "number", "50");
    put(&dir, "list", "sku", "number", "20");
    put(&dir, "contract", "deal", "number", "20");
    let (price, inv) = (call("price", "cust"), call("invoice", "cust"));
    assert_eq!(num(&get(&dir, &price)), 20.0);
    assert_eq!(num(&get(&dir, &inv)), 60.0);
    put(&dir, "size", "cust", "number", size_after);
    if between {
        assert_eq!(num(&get(&dir, &price)), 20.0, "size {size_after}: the contract price 20");
    }
    put(&dir, "contract", "deal", "number", "12");
    assert_eq!(num(&get(&dir, &price)), 12.0, "the price: 0.7.1 gives the old 20");
    assert_eq!(num(&get(&dir, &inv)), 36.0, "the invoice, three pieces: 0.7.1 gives the old 60");
}

#[test]
fn invoice_size_500_with_the_question_between() {
    invoice("500", true);
}

/// Guard: without the question after "size 500" the figure is right on 0.7.1 too (the report's remark).
#[test]
fn invoice_size_500_without_the_question_between_guard() {
    invoice("500", false);
}
