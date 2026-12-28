//! The checks beside a figure of another mesh, or of another home, at the command and the tools (SPEC 16.10 "Another mesh's figures",
//! "Older programs"; provisional; BRIEF-checks.md). Written from the specification before the source, NOT compiled or run here. The
//! mesh is `support/checks_mesh.rs`, the books `support/checks_books.rs`.
//!
//! 1. a mesh that says its checks: its figure asked here, and a figure here over it; its calls as it names them; a change there;
//! 2. one that did not look at everything: `(not all looked at)`, and never agreed;
//! 3. one of before, that refuses the question; one that is not reached: the figure is given, and it is not checked;
//! 4. export, and import into another home: the classes come with the figures, so the checks are worked out there and say what they
//!    said here; a second import brings the change; a class name that is bound there to another class stays, and the import says so.

#![cfg(unix)]

#[path = "support/checks_books.rs"]
mod checks_books;
#[path = "support/checks_mesh.rs"]
mod checks_mesh;
mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::path::Path;
use std::sync::Arc;

use checks_books::*;
use checks_mesh::{Books, Kind, MESH_NS};
use common::{jsonl, ManualClock, TempDir, LAPTOP};
use datumesh_core::json::Value;
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use files_host::dm;

/// `local/over(account)` = the other mesh's balance, times one.
fn define_over(home: &Path) {
    let source = format!("{MESH_NS}/ledger/balance(account: account) * 1");
    let (code, out, err) = dm(home, &["define", "local/over", "--formula", &source, "--signature", &account_sig()]);
    assert_eq!(code, 0, "{out}\n{err}");
}

/// `get --checks`: the value, and the lines about the checks.
fn ask(home: &Path, more: &[&str], call: &str) -> (String, Vec<String>) {
    let mut args = more.to_vec();
    args.extend(["get", "--checks", call]);
    let (code, out, err) = dm(home, &args);
    assert_eq!(code, 0, "{args:?}\n{out}\n{err}");
    (value_of(&asked(&out)), words(&out, &err))
}

// ---- 1. a mesh that says it ------------------------------------------------------------------------------------------------------------

#[test]
fn what_another_mesh_says_is_said_here_in_its_words() {
    let mesh = Books::start(Kind::Now);
    let dir = TempDir::new("lco-now");
    let home = mesh.home(dir.path());
    define_over(&home);
    let there = |account: &str| of(MESH_NS, "ledger/balance", account);
    let here = |account: &str| of(NS, "over", account);
    for turn in ["first", "again"] {
        for (call, value, said) in [
            (there("1200"), "1557", of_1200(MESH_NS)),
            (here("1200"), "1557", of_1200(MESH_NS)),
            (there("1000"), "30", agreed(4)),
            (here("1000"), "30", agreed(4)),
            (here("3000"), "8", said([0, 0, 0, 4], &[])),
        ] {
            let (got, lines) = ask(&home, &[], &call);
            assert_eq!(got, value, "{turn}: {call}");
            said.told(&lines, &format!("{turn}: {call}"));
        }
    }
    // Not asked, nothing is said.
    let (code, out, err) = dm(&home, &["get", &here("1200")]);
    assert_eq!(code, 0, "{err}");
    silent(&out, &err, "not asked");
    // The mesh's own calculation.
    let formula = format!("{} * 2", there("1200"));
    let (code, out, err) = dm(&home, &["calc", "--remote", "--checks", &formula]);
    assert_eq!(code, 0, "{out}\n{err}");
    of_1200(MESH_NS).told(&words(&out, &err), "a calculation there");
    // The statement is corrected there. What is told here afterwards is told by that mesh.
    mesh.publish(&[bank(MESH_NS, "1200", 2, 1200)]);
    let (code, out, err) = dm(&home, &["refresh"]);
    assert_eq!(code, 0, "{out}\n{err}");
    for call in [there("1200"), here("1200")] {
        let (value, lines) = ask(&home, &[], &call);
        assert_eq!(value, "1557", "{call}");
        said([2, 1, 0, 1], &[]).told(&lines, &format!("corrected there: {call}"));
    }
}

// ---- 2. not all looked at ----------------------------------------------------------------------------------------------------------------

#[test]
fn what_was_not_all_looked_at_is_said_and_is_never_agreed() {
    let mesh = Books::start(Kind::Limited);
    let dir = TempDir::new("lco-limited");
    let home = mesh.home(dir.path());
    define_over(&home);
    // All of 1000 agrees, and the mesh has looked at one cell.
    for call in [of(MESH_NS, "ledger/balance", "1000"), of(NS, "over", "1000"), of(MESH_NS, "ledger/balance", "1200")] {
        let (_, lines) = ask(&home, &[], &call);
        assert!(!lines.is_empty(), "{call}: nothing was said");
        assert!(lines[0].ends_with("(not all looked at)"), "{call}: {lines:?}");
        assert!(!lines[0].contains("agreed"), "{call}: a part: {lines:?}");
        assert!(!lines[0].starts_with("No check on its way."), "{call}: nobody knows that: {lines:?}");
    }
    let srv = McpServer::new(Arc::new(Resolver::open(Config::in_dir(&home).unwrap()).unwrap()));
    let v = tools::tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(&of(NS, "over", "1000"))));
    let text = tools::items(&v).join("\n");
    assert!(text.contains("not all looked at"), "{text}");
    let checks = beside(tools::structured(&v), "a part");
    assert_eq!(checks.get("status").and_then(Value::as_str), Some("not_checked"), "{}", jcs(checks));
    assert!(jcs(checks).contains(r#""unfinished":true"#), "{}", jcs(checks));
}

// ---- 3. one that does not say --------------------------------------------------------------------------------------------------------------

/// A figure whose checks a mesh does not say. Where that mesh answered for the whole figure (the receipt is signed by it), the sentence
/// that it does not say; where the figure was worked out here, one function below it is not checked.
fn unknown(home: &Path, more: &[&str], call: &str, what: &str) {
    let mut args = more.to_vec();
    args.extend(["get", "--checks", call]);
    let (code, out, err) = dm(home, &args);
    assert_eq!(code, 0, "{what}: {call}: {out}\n{err}");
    let answer = asked(&out);
    let value = value_of(&answer);
    assert!(value == "30" || value == "1557", "{what}: {call}: {value}");
    let envelope = parse(&answer);
    let signer = common::s(envelope.get("receipt").unwrap(), "computed_by");
    let here = signer.starts_with(&format!("{NS}#"));
    assert!(here || !call.starts_with(NS), "{what}: {call}: a figure of this home is worked out here: {signer}");
    let want = if here { said([0, 0, 0, 1], &[]).exact() } else { vec![NOT_KNOWN.to_string()] };
    assert_eq!(words(&out, &err), want, "{what}: {call}, signed by {signer}");
}

#[test]
fn a_mesh_of_before_that_refuses_the_question_is_not_checked() {
    let mesh = Books::start(Kind::Older);
    let dir = TempDir::new("lco-older");
    let home = mesh.home(dir.path());
    define_over(&home);
    for turn in ["first", "again"] {
        for call in [of(MESH_NS, "ledger/balance", "1000"), of(NS, "over", "1000"), of(NS, "over", "1200")] {
            unknown(&home, &[], &call, turn);
        }
    }
    // A calculation that the mesh itself makes: it refuses the member, and is asked again without it.
    let formula = format!("{} * 2", of(MESH_NS, "ledger/balance", "1000"));
    let (code, out, err) = dm(&home, &["calc", "--remote", "--checks", &formula]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(words(&out, &err), [NOT_KNOWN], "a calculation there");
}

#[test]
fn a_figure_that_is_held_while_its_mesh_is_not_reached_is_not_checked() {
    let mesh = Books::start(Kind::Now);
    let dir = TempDir::new("lco-offline");
    let home = mesh.home(dir.path());
    define_over(&home);
    let calls = [of(MESH_NS, "ledger/balance", "1000"), of(NS, "over", "1000"), of(NS, "over", "1200")];
    for call in &calls {
        let (code, out, err) = dm(&home, &["get", call]);
        assert_eq!(code, 0, "{call}: {out}\n{err}");
    }
    drop(mesh);
    for call in &calls {
        unknown(&home, &["--offline"], call, "offline");
    }
    // A figure of this home beside it keeps its own checks.
    define(&open(&home), NS, true);
    let file = dir.path().join("rows.jsonl");
    std::fs::write(&file, cells(NS).iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    let (code, out, err) = dm(&home, &["--offline", "publish", &file.to_string_lossy()]);
    assert_eq!(code, 0, "{out}\n{err}");
    let source = format!("{} + {}", of(NS, "ledger/balance", "1200"), of(NS, "over", "1000"));
    let (code, out, err) = dm(&home, &["--offline", "calc", "--checks", &source]);
    assert_eq!(code, 0, "{out}\n{err}");
    let mut want = of_1200(NS);
    want.not_checked += 1;
    want.told(&words(&out, &err), "this home's four days, and one function of a mesh that is not reached");
}

// ---- 4. export and import -------------------------------------------------------------------------------------------------------------------

const T0: &str = "2026-11-15T10:00:00.000000Z";
const T1: &str = "2026-12-01T10:00:00.000000Z";
const T2: &str = "2026-12-05T10:00:00.000000Z";
const T3: &str = "2026-12-06T10:00:00.000000Z";

#[test]
fn an_imported_figure_says_what_its_checks_say_worked_out_here() {
    let (dir, files) = (TempDir::new("lco-export"), TempDir::new("lco-export-files"));
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    c.host = LAPTOP.to_string();
    let clock = ManualClock::new(T0);
    let a = Arc::new(Resolver::open_with_clock(c, clock.clone()).unwrap());
    define(&a, LAPTOP, true);
    let srv = McpServer::new(a.clone());
    let publish = |name: &str, lines: &[String]| {
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        a.publish(&jsonl(&files, name, &refs)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    };
    // What is asked there, with its checks, so that the home holds the figures and what the checks said.
    let ask_there = |account: &str, want: &Said, what: &str| {
        let v = tools::tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(&of(LAPTOP, "ledger/balance", account))));
        want.is_member(beside(tools::structured(&v), what), what);
    };
    clock.set(T1);
    publish("1.jsonl", &cells(LAPTOP));
    ask_there("1200", &of_1200(LAPTOP), "there");
    ask_there("1000", &agreed(4), "there");
    let first = a.export().unwrap();
    clock.set(T2);
    publish("2.jsonl", &[bank(LAPTOP, "1000", 1, 21)]);
    let broken = said([3, 0, 1, 0], &[day_call(LAPTOP, "ledger/bank_agrees", "1000", 1)]);
    ask_there("1000", &broken, "after the statement changed");
    let second = a.export().unwrap();

    let other = TempDir::new("lco-import");
    let key = a.key_id().to_string();
    // `import`, by the command: its report, and what it says besides.
    let import = |name: &str, bundle: &[u8]| {
        let file = files.path().join(name);
        std::fs::write(&file, bundle).unwrap();
        let (code, out, err) = dm(other.path(), &["--offline", "import", &file.to_string_lossy(), "--trust-key", &key]);
        assert_eq!(code, 0, "{name}: {out}\n{err}");
        (parse(out.lines().next().unwrap()), format!("{out}{err}"))
    };
    let here = |account: &str, value: &str, said: &Said, what: &str| {
        let (got, lines) = ask(other.path(), &["--offline"], &of(LAPTOP, "ledger/balance", account));
        assert_eq!(got, value, "{what}: {account}");
        said.told(&lines, &format!("{what}: {account}"));
    };
    let described = || {
        let (code, out, err) = dm(other.path(), &["--offline", "describe", &format!("{LAPTOP}/ledger")]);
        assert_eq!(code, 0, "{out}\n{err}");
        let class = parse(out.lines().next().unwrap());
        assert!(jcs(&class).contains(r#""checked_by":{"movement":["bank_agrees"]}"#), "{out}");
        common::s(&class, "class_hash")
    };
    let (report, _) = import("1.json", &first);
    assert_eq!(common::s(&report, "classes"), "3", "ledger, vat and tax_ledger: {}", jcs(&report));
    let class = described();
    here("1200", "1557", &of_1200(LAPTOP), "the first import");
    here("1000", "30", &agreed(4), "the first import");
    import("2.json", &second);
    here("1000", "30", &broken, "the second import");
    here("1200", "1557", &of_1200(LAPTOP), "the second import");
    // The class is another one there now, without a check. Here its name is bound, and stays.
    clock.set(T3);
    a.define_class(&format!("{LAPTOP}/ledger"), ledger(LAPTOP, false).as_bytes()).unwrap();
    let (report, all) = import("3.json", &a.export().unwrap());
    assert!(all.contains(&format!("{LAPTOP}/ledger")), "the import names the class that it did not bind: {all}");
    assert_eq!(described(), class, "the class is the one it was: {}", jcs(&report));
    here("1000", "30", &broken, "the third import");
    // The figures and their receipts verify there as before, asked with the checks or without.
    let (code, out, err) = dm(other.path(), &["--offline", "get", &of(LAPTOP, "ledger/balance", "1000")]);
    assert_eq!(code, 0, "{err}");
    silent(&out, &err, "not asked");
}
