//! A value is of its function's type (SPEC 8.1, the last paragraph; provisional, the class layer; REPORT-a-value-of-the-
//! wrong-type-and-a-closed-list.md part 1), on this machine: a value whose `type` is not the declared return type of its
//! function is refused with `E_RETURN_TYPE` (the cell, the declared and the given type named) when it is recorded or
//! imported, and a value of the wrong type already held is not evaluated with and not served as the cell's answer; `get`
//! says what is wrong. Written before the code.
//!
//! Ways in tested: `publish` (JSONL cell lines), `import-file`, `import-table` (CSV), a receipt fetched from another mesh,
//! a value already in the store. NOT tested, said plainly: `import` of a working-set bundle (its receipts are verified
//! against their signatures, so a wrong-typed receipt cannot be made without a signer that accepts it: the machine's own
//! publish refuses it; the foreign receipt test covers the signed path), `import-table` from SQLite (same route as CSV),
//! and what the message holds beyond: the code, the cell's function name, the declared and the given type.
//!
//! The flags of `import-table` and `import-file` are as the usage text gives them; if the implementer's route refuses
//! the file for another reason first, these tests say so by their message.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};

use common::{jsonl, upstream_key, ManualClock, TempDir, HOST};
use datumesh_core::json;
use datumesh_core::{Arg, Cell, ReceiptBuilder, Scalar, SigningKey, Type};
use datumesh_local::{Config, Resolver};
use files_host::{dm, publisher_home};

const T_PUB: &str = "2026-12-01T10:00:00.000000Z";
const NUMBER_SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": "GBP"}}"#;
const WORD_SIG: &str = r#"{"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": "string"}"#;

fn cell_line(f: &str, k: &str, value: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "{f}", "args": {{"k": {{"type": "string", "value": "{k}"}}}}}}, "value": {value}, "tx": "{T_PUB}", "asof": "{T_PUB}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

fn number(v: &str) -> String {
    format!(r#"{{"type": "number", "value": "{v}"}}"#)
}

fn word(v: &str) -> String {
    format!(r#"{{"type": "string", "value": "{v}"}}"#)
}

/// A home with `local/n` (returns a number) and `local/w` (returns a word) defined, offline, the clock at `T_PUB`.
fn home(label: &str) -> (TempDir, PathBuf, std::sync::Arc<ManualClock>) {
    let dir = TempDir::new(label);
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let clock = ManualClock::new("2026-11-15T10:00:00.000000Z");
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    r.define_stored("local/n", &json::parse(NUMBER_SIG.as_bytes()).unwrap()).unwrap();
    r.define_stored("local/w", &json::parse(WORD_SIG.as_bytes()).unwrap()).unwrap();
    drop(r);
    (dir, home, clock)
}

fn file(dir: &TempDir, name: &str, lines: &[String]) -> PathBuf {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    jsonl(dir, name, &refs)
}

fn get(home: &Path, request: &str) -> (i32, String, String) {
    dm(home, &["--offline", "get", request])
}

const N_A: &str = r#"local/n(k: "a")"#;

/// What a refusal says: the code, the function, the declared and the given type.
fn says(text: &str, names: &[&str]) {
    for n in std::iter::once("E_RETURN_TYPE").chain(names.iter().copied()) {
        assert!(text.contains(n), "the message names {n}: {text}");
    }
}

// ---- publish ------------------------------------------------------------------------------------------------------------

#[test]
fn publish_refuses_a_string_for_a_number_and_writes_nothing() {
    let (dir, home, _) = home("vtl-1");
    let f =
        file(&dir, "bad.jsonl", &[cell_line("local/n", "a", &number("1")), cell_line("local/n", "b", &word("oops"))]);
    let (code, out, err) = dm(&home, &["publish", f.to_str().unwrap()]);
    assert_ne!(code, 0, "{out}");
    says(&err, &["/n", "number", "string"]);
    assert!(err.contains("line 2") || err.contains("2"), "the line of the cell: {err}");
    // nothing of the file was kept: not even the first, right cell
    let (code, out, _) = get(&home, N_A);
    assert_ne!(code, 0, "the first cell was written: {out}");
}

#[test]
fn publish_refuses_a_number_and_a_boolean_for_a_word() {
    for (label, value) in [("vtl-2", number("1")), ("vtl-3", r#"{"type": "boolean", "value": true}"#.to_string())] {
        let (dir, home, _) = home(label);
        let f = file(&dir, "bad.jsonl", &[cell_line("local/w", "a", &value)]);
        let (code, out, err) = dm(&home, &["publish", f.to_str().unwrap()]);
        assert_ne!(code, 0, "{out}");
        says(&err, &["/w", "string"]);
    }
}

#[test]
fn publish_of_the_declared_types_and_a_withdrawal_is_unchanged() {
    let (dir, home, _) = home("vtl-4");
    let f = file(
        &dir,
        "ok.jsonl",
        &[cell_line("local/n", "a", &number("5")), cell_line("local/w", "a", &word("vat_control"))],
    );
    let (code, out, err) = dm(&home, &["publish", f.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}\n{err}");
    let w = r#"{"cell": {"fn": "local/n", "args": {"k": {"type": "string", "value": "a"}}}, "withdrawn": "gone", "tx": "2026-12-02T10:00:00.000000Z", "asof": "2026-12-02T10:00:00.000000Z", "licence": "CC0-1.0", "summary": "t"}"#
        .to_string();
    let f = file(&dir, "w.jsonl", &[w]);
    let (code, out, err) = dm(&home, &["publish", f.to_str().unwrap()]);
    assert_eq!(code, 0, "a withdrawal has no type and passes: {out}\n{err}");
}

// ---- import -------------------------------------------------------------------------------------------------------------------

/// `import-file` records a blob and binds its function itself, as one that returns a blob: into a function that is bound to
/// another signature (here a number) it is refused, clearly, before any value is typed. (The wrong-type refusal cannot
/// arise through this route.)
#[test]
fn import_file_into_a_function_bound_to_another_signature_is_refused() {
    let (dir, home, _) = home("vtl-5");
    let p = dir.path().join("note.txt");
    std::fs::write(&p, "a note").unwrap();
    let (code, out, err) = dm(
        &home,
        &[
            "import-file",
            p.to_str().unwrap(),
            "--licence",
            "CC0-1.0",
            "--summary",
            "a note",
            "--function",
            "local/n",
            "--key",
            "k=a",
            "--media",
            "text/plain",
            "--own",
        ],
    );
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("bound to another signature"), "{err}");
    assert!(err.contains("number") && err.contains("blob"), "names both signatures: {err}");
}

/// `import-table`: a CSV whose value column is text, into a function declared to return a number.
#[test]
fn import_table_of_words_into_a_number_function_is_refused() {
    let (dir, home, _) = home("vtl-6");
    let p = dir.path().join("t.csv");
    std::fs::write(&p, "k,v\na,alpha\nb,beta\n").unwrap();
    let (code, out, err) = dm(
        &home,
        &[
            "import-table",
            p.to_str().unwrap(),
            "--publish",
            "--own",
            "--function",
            "local/n",
            "--key",
            "k=k",
            "--value",
            "v",
            "--unit",
            "GBP",
        ],
    );
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("E_RETURN_TYPE") || err.to_ascii_lowercase().contains("number"), "{err}");
    assert!(get(&home, N_A).0 != 0, "nothing was recorded");
}

// ---- a receipt from another mesh ------------------------------------------------------------------------------------------------

/// The test mesh holds a receipt whose value is a string for `ecb/fx_rate`, which returns a number (put there directly,
/// signed by its key). A local `get` of that cell is refused, naming the code, and keeps nothing.
#[test]
fn a_foreign_receipt_of_the_wrong_type_is_refused_and_not_kept() {
    let up = common::upstream();
    let ns = "mesh-test.datumesh.com/ecb";
    let hash = up.store.resolve_binding(&format!("{ns}/fx_rate"), common::END).unwrap().unwrap().fn_hash;
    let args = [("base", "EUR"), ("quote", "XXX"), ("date", "2026-10-30")]
        .iter()
        .map(|(k, v)| {
            let ty = if *k == "date" { Type::Date } else { Type::String };
            (k.to_string(), Arg::Value(Scalar::from_lexical(ty, v).unwrap()))
        })
        .collect();
    let cell = Cell { ns: ns.into(), fn_name: "fx_rate".into(), fn_hash: hash, args };
    let tx = "2026-10-30T10:00:00.000000Z";
    let key: SigningKey = upstream_key();
    let r = ReceiptBuilder::new()
        .cell(cell.clone())
        .value(Scalar::from_lexical(Type::String, "oops").unwrap())
        .valid(Default::default())
        .asof(tx)
        .tx(tx)
        .issued(tx)
        .publisher(ns)
        .signer_host(HOST)
        .licence("CC-BY-4.0")
        .summary("Synthetic test data.")
        .sign(&key)
        .unwrap();
    let h = up.store.put_receipt(&common::receipt_bytes(&r)).unwrap();
    up.store.put_version(&cell.id(), tx, &h).unwrap();
    let dir = TempDir::new("vtl-7");
    let r = common::resolver(&dir, &up);
    let call = r#"ecb/fx_rate(base: "EUR", quote: "XXX", date: 2026-10-30)"#;
    let reply = r.get(call);
    let text = match &reply {
        Ok(rep) => String::from_utf8_lossy(&rep.body).into_owned(),
        Err(e) => e.to_string(),
    };
    assert!(reply.as_ref().map(|rep| rep.status != 200).unwrap_or(true), "served: {text}");
    assert!(text.contains("E_RETURN_TYPE"), "{text}");
    r.set_offline(true);
    let again = r.get(call);
    assert!(again.as_ref().map(|rep| rep.status != 200).unwrap_or(true), "kept: the wrong receipt is held");
}

// ---- a wrong value already held ------------------------------------------------------------------------------------------------

/// A value of the wrong type put in the store directly, signed by this machine's key (a value recorded before the rule):
/// `get` does not answer it as the cell's value and says what is wrong; a formula that reads it fails with `E_RETURN_TYPE`.
#[test]
fn get_of_an_old_wrong_value_says_what_is_wrong() {
    let (_dir, home, clock) = home("vtl-8");
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let key_text = std::fs::read_to_string(&c.key_file).ok();
    let r = Resolver::open_with_clock(c, clock.clone()).unwrap();
    // the machine key's seed: the first line of its file, 64 hex digits (the file is this test's own home's)
    let seed_hex =
        key_text.unwrap_or_else(|| std::fs::read_to_string(Config::in_dir(&home).unwrap().key_file).unwrap());
    let seed_hex = seed_hex.lines().next().unwrap().trim().to_string();
    let seed: [u8; 32] = (0..32)
        .map(|i| u8::from_str_radix(&seed_hex[2 * i..2 * i + 2], 16).unwrap())
        .collect::<Vec<u8>>()
        .try_into()
        .unwrap();
    let key = SigningKey::from_seed(&seed);
    let hash = r.store().resolve_binding("local.invalid/n", common::END).unwrap().unwrap().fn_hash;
    let args = [("k".to_string(), Arg::Value(Scalar::from_lexical(Type::String, "a").unwrap()))].into_iter().collect();
    let cell = Cell { ns: "local.invalid".into(), fn_name: "n".into(), fn_hash: hash, args };
    let rc = ReceiptBuilder::new()
        .cell(cell.clone())
        .value(Scalar::from_lexical(Type::String, "oops").unwrap())
        .valid(Default::default())
        .asof(T_PUB)
        .tx(T_PUB)
        .issued(T_PUB)
        .publisher("local.invalid")
        .signer_host("local.invalid")
        .licence("CC0-1.0")
        .summary("t")
        .sign(&key)
        .unwrap();
    let h = r.store().put_receipt(&common::receipt_bytes(&rc)).unwrap();
    r.store().put_version(&cell.id(), T_PUB, &h).unwrap();
    clock.set("2026-12-02T10:00:00.000000Z");
    let reply = r.get(N_A);
    let text = match &reply {
        Ok(rep) => String::from_utf8_lossy(&rep.body).into_owned(),
        Err(e) => e.to_string(),
    };
    assert!(reply.as_ref().map(|rep| rep.status != 200).unwrap_or(true), "served as the cell's value: {text}");
    // `get` answers the envelope with the code and the call
    says(&text, &["/n(k:"]);
}
