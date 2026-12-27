//! datumesh-local, `datumesh recheck [<function or cell>...] [--sample N | --all] [--seed S] [--seconds T] [--json]`
//! (BRIEF-check-figures.md, cases 1 to 4, 6 and 7 here; track 1, 25 Dec; test writer's; written before the source; names provisional; not
//! compiled or run). For each figure two answers as of one instant: what a new process would give today, and what is worked out anew from
//! the recorded cells and definitions alone. Exit 0 all equal, 1 a difference, 2 the call is wrong. `--json`, one line with `asof`, `seed`,
//! `held`, `looked_at`, `equal`, `not_looked_at`, `differences` (each with `cell`, `held`, `recalculated`, `starts_at`) and `not_comparable`.
//!
//! 1. a good home (an `if`, an `otherwise` over a figure that faults and two figures above it, a list of recorded and one of worked-out cells,
//!    a figure above): `--all` exits 0 with no difference, also after inputs changed and nobody asked again;
//! 2. a home spoiled by hand (a receipt with a wrong value put in with a good check, written through the store): `get` is wrong, the command
//!    names it with both values, and a figure above it with `starts_at` the spoiled one;
//! 3. the fault of 0.7.1, its rows written BY HAND (not by the published 0.7.1 binary, which a test on the service cannot run: a kept figure
//!    whose receipt cites the old inputs and whose check names only the old functions): with the old mark `get` is right and nothing differs;
//!    with a good mark ("3 <seq> <recorded>") `get` is wrong and the command names it;
//! 4. it writes nothing (every table's rows before and after, also after differences), and two runs give the same;
//! 6. the sample leans: 2,000 plain figures and 10 with `if` (each kept wrong, so that it differs): `--sample 40` names all 10, and the same
//!    seed gives the same;
//! 7. `--seconds 0` looks at none; an unknown word, `--sample 0` and `--sample` with `--all`: exit 2.
//!
//! Left out here, said plainly: 5 (not comparable: a permission, the limit of steps when built up in three questions, a function that
//! reads its own as-of, an input of another mesh not held, an older definition) needs worlds this file does not make; the engine's file covers
//! the engine's side of three of them.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};

use common::{jsonl, receipt_bytes, seed_of, ManualClock, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_core::{Receipt, ReceiptBuilder, SigningKey};
use datumesh_local::{Config, Resolver};
use datumesh_store::{Lineage, SqliteStore, Store};
use files_host::{dm, publisher_home};

const SIG_ID: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": "string"}"#;
const SIG_NUM: &str = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "1"}}"#;

fn sig_of(k: &str) -> String {
    SIG_ID.replace("\"id\"", &format!("\"{k}\""))
}

fn sig(t: &str) -> Value {
    json::parse(t.as_bytes()).unwrap()
}

fn tx(k: usize) -> String {
    format!("2026-12-01T10:{:02}:{:02}.000000Z", k / 60, k % 60)
}

/// A home with a, b, c of different signatures (string cells), the `if` over them, a figure above it, `e`/`d`/`p`/`q` (an `otherwise` over a
/// figure that faults, and two levels above), a list of recorded cells and one of worked-out cells, and plain figures.
fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new("recheck");
    let home = publisher_home(dir.path());
    let mut c = Config::in_dir(&home).unwrap();
    c.offline = true;
    let r = Resolver::open_with_clock(c, ManualClock::new("2026-11-15T10:00:00.000000Z")).unwrap();
    for (f, k) in [("local/lina", "id"), ("local/linb", "kb"), ("local/linc", "kc")] {
        r.define_stored(f, &sig(&sig_of(k))).unwrap();
    }
    r.define_stored("local/row", &sig(SIG_NUM)).unwrap();
    r.define_formula(
        "local/top",
        r#"if local/lina(id: id) = "1" then local/linb(kb: id) else local/linc(kc: id)"#,
        &sig(SIG_ID),
    )
    .unwrap();
    r.define_formula("local/above", "local/top(id: id)", &sig(SIG_ID)).unwrap();
    r.define_formula("local/above2", "local/above(id: id)", &sig(SIG_ID)).unwrap();
    r.define_formula("local/e", r#"first(filter(local/lina(id: [id .. id]), v -> v = "good"))"#, &sig(SIG_ID)).unwrap();
    r.define_formula("local/d", "otherwise(local/e(id: id), local/linb(kb: id))", &sig(SIG_ID)).unwrap();
    r.define_formula("local/p", "local/d(id: id)", &sig(SIG_ID)).unwrap();
    r.define_formula("local/q", "local/p(id: id)", &sig(SIG_ID)).unwrap();
    r.define_formula("local/plain", "local/row(id: id) + 1", &sig(SIG_NUM)).unwrap();
    r.define_formula(
        "local/rowsum",
        "sum(map(local/row(id: *), v -> v))",
        &sig(r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#),
    )
    .unwrap();
    r.define_formula(
        "local/plainsum",
        "sum(for_each(local.invalid/plain(id: *), local.invalid/row(id: *)))",
        &sig(r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#),
    )
    .unwrap();
    drop(r);
    (dir, home)
}

fn string_line(f: &str, k: &str, id: &str, v: &str, at: &str) -> String {
    format!(
        r#"{{"cell": {{"fn": "{f}", "args": {{"{k}": {{"type": "string", "value": "{id}"}}}}}}, "value": {{"type": "string", "value": "{v}"}}, "tx": "{at}", "asof": "{at}", "licence": "CC0-1.0", "summary": "t"}}"#
    )
}

/// Records one version (the clock stands at its tx, so rule A holds).
fn put(home: &Path, f: &str, k: &str, id: &str, v: &str, at: &str) {
    let mut c = Config::in_dir(home).unwrap();
    c.offline = true;
    let r = Resolver::open_with_clock(c, ManualClock::new(at)).unwrap();
    let dir = TempDir::new("recheck-put");
    let line = string_line(f, k, id, v, at);
    r.publish(&jsonl(&dir, "v.jsonl", &[&line])).unwrap();
}

fn put_rows(home: &Path, n: usize, at: &str) {
    let mut c = Config::in_dir(home).unwrap();
    c.offline = true;
    let r = Resolver::open_with_clock(c, ManualClock::new(at)).unwrap();
    let dir = TempDir::new("recheck-rows");
    let lines: Vec<String> = (1..=n)
        .map(|i| {
            format!(
                r#"{{"cell": {{"fn": "local/row", "args": {{"id": {{"type": "string", "value": "r{i:04}"}}}}}}, "value": {{"type": "number", "value": "1"}}, "tx": "{at}", "asof": "{at}", "licence": "CC0-1.0", "summary": "t"}}"#
            )
        })
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish(&jsonl(&dir, "rows.jsonl", &refs)).unwrap();
}

fn get(home: &Path, call: &str) -> (i32, Value) {
    let (code, out, err) = dm(home, &["--offline", "get", call]);
    let v = json::parse(out.lines().next().unwrap_or("").as_bytes())
        .unwrap_or_else(|e| panic!("get {call}: not JSON ({e:?}): {out}\n{err}"));
    (code, v)
}

fn value_of(v: &Value) -> String {
    match v.get("receipt").unwrap_or(v).get("value") {
        Some(Value::String(s)) => s.clone(),
        other => panic!("no value: {other:?}"),
    }
}

fn receipt_of(v: &Value) -> Receipt {
    Receipt::from_json(&v.get("receipt").expect("a receipt").to_jcs()).unwrap()
}

/// `recheck --json` with `args`: the exit code and the JSON line.
fn check(home: &Path, args: &[&str]) -> (i32, Value) {
    let mut all = vec!["--offline", "recheck"];
    all.extend_from_slice(args);
    all.push("--json");
    let (code, out, err) = dm(home, &all);
    let line = out.lines().find(|l| l.starts_with('{'));
    let v = line
        .map(|l| json::parse(l.as_bytes()).unwrap_or_else(|e| panic!("not JSON ({e:?}): {l}")))
        .unwrap_or(Value::Null);
    eprintln!("recheck: {all:?}: exit {code}: {out}{err}");
    (code, v)
}

fn differences(v: &Value) -> Vec<Value> {
    match v.get("differences") {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("no differences list: {other:?}"),
    }
}

fn num_of(v: &Value, k: &str) -> i64 {
    v.get(k)
        .and_then(Value::as_number_text)
        .and_then(|t| t.parse().ok())
        .unwrap_or_else(|| panic!("no number {k}: {}", String::from_utf8_lossy(&v.to_jcs())))
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

fn machine_key(home: &Path) -> SigningKey {
    let text = std::fs::read_to_string(home.join("machine.key")).unwrap();
    SigningKey::from_seed(&seed_of(text.lines().next().unwrap().trim()))
}

fn store(home: &Path) -> SqliteStore {
    SqliteStore::open(home.join("store.sqlite")).unwrap()
}

/// Hand-writes a computed version of `cell_json`'s cell: a receipt with `value`, citing `inputs`, put in with a check that names `fns`.
/// `like`'s cell with another `id`.
fn cell_with_id(like: &Receipt, id: &str) -> datumesh_core::Cell {
    let mut c = like.cell().clone();
    c.args.insert(
        "id".to_string(),
        datumesh_core::Arg::Value(datumesh_core::Scalar::from_lexical(datumesh_core::Type::String, id).unwrap()),
    );
    c
}

/// The full name of a receipt's function (`local.invalid/lina`): the form a check's names are in, which the store resolves.
fn full(r: &Receipt) -> String {
    format!("{}/{}", r.cell().ns, r.cell().fn_name)
}

fn plant(
    home: &Path,
    like: &Receipt,
    cell: datumesh_core::Cell,
    value: &str,
    inputs: Vec<String>,
    fns: &[String],
    names: &[(&str, &String)],
) -> String {
    let mut inputs = inputs;
    // `inputs` must be strictly ascending.
    inputs.sort();
    let receipt = ReceiptBuilder::new()
        .cell(cell.clone())
        .value(datumesh_core::Scalar::from_lexical(datumesh_core::Type::String, value).unwrap())
        .valid(like.valid().clone())
        .asof(like.asof())
        .tx(like.tx())
        .issued(like.issued())
        .publisher(like.publisher())
        .signer_host(like.signer_host())
        .inputs(inputs)
        .licence(like.licence())
        .summary("planted")
        .sign(&machine_key(home))
        .unwrap();
    let s = store(home);
    let h = s.put_receipt(&receipt_bytes(&receipt)).unwrap();
    let mut sorted = fns.to_vec();
    sorted.sort();
    let lineage = Lineage {
        fns: sorted,
        names: names.iter().map(|n| n.0.to_string()).collect(),
        name_fns: names.iter().map(|n| n.1.clone()).collect(),
        hosts: vec![like.signer_host().to_string()],
        input_licences: vec!["CC0-1.0".to_string(); fns.len()],
    };
    let horizon = s.seq_horizon().unwrap();
    s.put_computed_checked(&cell.id(), like.tx(), &h, &lineage, (horizon, "2026-11-30T00:00:00.000000Z")).unwrap();
    h
}

/// The kept-over-the-move store state of 0.7.1 for the figure `local/top(id: <id>)`: a 1, b 10, c 10, then a 2 (the figure kept: its receipt
/// cites the old a and b, its check names only the functions of a and b, born after a 2), then c 99. `k` is the first free second of txs.
fn kept_over_the_move(home: &Path, id: &str, k: usize) {
    kept_over_the_moves(home, &[id], k);
}

/// The same for several ids, in PHASES over all of them (each later write of `lina` or `linb` moves the function's high-water that every earlier
/// figure's check names, so one id after the other would leave the earlier checks out of date, and `get` would work them out right): all rows and
/// shapes, all plants, all `a` = 2, then every check moved to the horizon taken AFTER the last write to `lina` and `linb`, and last all `c` = 99.
fn kept_over_the_moves(home: &Path, ids: &[&str], k: usize) {
    struct Planted {
        cell: datumesh_core::Cell,
        tx: String,
    }
    // Phase 1: every id's rows, and the shape's rows (an honest figure of another id gives the receipt its form).
    for id in ids {
        let shape = format!("{id}-shape");
        for who in [*id, shape.as_str()] {
            put(home, "local/lina", "id", who, "1", &tx(k));
            put(home, "local/linb", "kb", who, "10", &tx(k + 1));
            put(home, "local/linc", "kc", who, "10", &tx(k + 2));
        }
    }
    // Phase 2: every figure planted (born at the horizon now: before any `a` = 2).
    let mut planted = Vec::new();
    for id in ids {
        let (_, a1) = get(home, &format!(r#"local/lina(id: "{id}")"#));
        let (_, b) = get(home, &format!(r#"local/linb(kb: "{id}")"#));
        let shape = format!("{id}-shape");
        let (_, honest) = get(home, &format!(r#"local/top(id: "{shape}")"#));
        let like = receipt_of(&honest);
        let cell = cell_with_id(&like, id);
        let (ra, rb) = (receipt_of(&a1), receipt_of(&b));
        plant(
            home,
            &like,
            cell.clone(),
            "10",
            vec![ra.hash().to_string(), rb.hash().to_string()],
            &[ra.cell().fn_hash.clone(), rb.cell().fn_hash.clone()],
            &[(full(&ra).as_str(), &ra.cell().fn_hash), (full(&rb).as_str(), &rb.cell().fn_hash)],
        );
        planted.push(Planted { cell, tx: like.tx().to_string() });
    }
    // Phase 3: every `a` becomes 2, and every check moves to the horizon after the last of those writes.
    for id in ids {
        put(home, "local/lina", "id", id, "2", &tx(k + 3));
    }
    let s = store(home);
    let h2 = s.seq_horizon().unwrap();
    for p in &planted {
        s.record_checked(&p.cell.id(), &p.tx, &p.tx, h2, "2026-12-24T00:00:00.000000Z").unwrap();
    }
    // Phase 4: `c` = 99 (not named by any check).
    for id in ids {
        put(home, "local/linc", "kc", id, "99", &tx(k + 4));
    }
}

/// A copy of a directory tree (files and directories).
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), &target).unwrap();
        }
    }
}

fn tables(home: &Path) -> Vec<String> {
    let c =
        rusqlite::Connection::open_with_flags(home.join("store.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let names: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    names
        .into_iter()
        .map(|t| {
            let n: i64 = c.query_row(&format!("SELECT count(*) FROM \"{t}\""), [], |r| r.get(0)).unwrap();
            let marks: String = if t == "computed_checks" {
                let mut s = c.prepare("SELECT checked_seq || '|' || checked_recorded || '|' || mark FROM computed_checks ORDER BY cell_id, tx").unwrap();
                s.query_map([], |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()).collect::<Vec<_>>().join(";")
            } else {
                String::new()
            };
            format!("{t}: {n} {marks}")
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------------------- 1

/// 1. A good home: no difference, also after inputs changed and nobody asked again.
#[test]
fn c1_a_good_home_has_no_difference() {
    let (_d, home) = home();
    put(&home, "local/lina", "id", "x", "1", &tx(1));
    put(&home, "local/linb", "kb", "x", "10", &tx(2));
    put(&home, "local/linc", "kc", "x", "10", &tx(3));
    put_rows(&home, 6, &tx(4));
    for call in [
        r#"local/top(id: "x")"#,
        r#"local/above(id: "x")"#,
        r#"local/q(id: "x")"#,
        "local/rowsum()",
        "local/plainsum()",
    ] {
        let (code, _) = get(&home, call);
        assert_eq!(code, 0, "{call}");
    }
    let (code, v) = check(&home, &["--all"]);
    assert_eq!(code, 0, "{v:?}");
    assert!(differences(&v).is_empty(), "{v:?}");
    // Inputs change, nobody asks again: the held figure is old, today's answer is worked out again.
    put(&home, "local/lina", "id", "x", "2", &tx(10));
    put(&home, "local/linc", "kc", "x", "99", &tx(11));
    let (code, v) = check(&home, &["--all"]);
    assert_eq!(code, 0, "after inputs changed and nobody asked again: {v:?}");
    assert!(differences(&v).is_empty(), "{v:?}");
}

// ---------------------------------------------------------------------------------------------------------------------------- 2

/// 2. Spoiled by hand: a receipt with a wrong value (999) for `local/top(id: "t")` put in with a good check; `local/above(id: "t")` made from it.
#[test]
fn c2_a_spoiled_home_is_named_with_starts_at() {
    let (_d, home) = home();
    for (f, k, v, s) in [("local/lina", "id", "1", 1), ("local/linb", "kb", "10", 2), ("local/linc", "kc", "10", 3)] {
        put(&home, f, k, "s", v, &tx(s));
        put(&home, f, k, "u", v, &tx(s + 3));
    }
    // An honest figure of "s" shows the receipt's shape; the figure of "u" is signed with a wrong value and put in with a good check.
    let like = receipt_of(&get(&home, r#"local/top(id: "s")"#).1);
    let (ra, rb) =
        (receipt_of(&get(&home, r#"local/lina(id: "u")"#).1), receipt_of(&get(&home, r#"local/linb(kb: "u")"#).1));
    let mut cell_u = like.cell().clone();
    cell_u.args.insert(
        "id".to_string(),
        datumesh_core::Arg::Value(datumesh_core::Scalar::from_lexical(datumesh_core::Type::String, "u").unwrap()),
    );
    plant(
        &home,
        &like,
        cell_u,
        "999",
        vec![ra.hash().to_string(), rb.hash().to_string()],
        &[ra.cell().fn_hash.clone(), rb.cell().fn_hash.clone()],
        &[(full(&ra).as_str(), &ra.cell().fn_hash), (full(&rb).as_str(), &rb.cell().fn_hash)],
    );
    let (_, wrong) = get(&home, r#"local/top(id: "u")"#);
    assert_eq!(value_of(&wrong), "999", "setup: get gives the wrong value");
    let (_, above) = get(&home, r#"local/above(id: "u")"#);
    assert_eq!(value_of(&above), "999", "setup: the figure above is made from it");
    let (_, above2) = get(&home, r#"local/above2(id: "u")"#);
    assert_eq!(value_of(&above2), "999", "setup: and the figure two above it");
    let (code, v) = check(&home, &["--all"]);
    assert_eq!(code, 1, "{v:?}");
    let diffs = differences(&v);
    assert!(diffs.len() >= 3, "the spoiled figure and the two above are named: {v:?}");
    let two_above = diffs
        .iter()
        .find(|d| str_of(d, "cell").is_some_and(|c| c.contains("above2")))
        .unwrap_or_else(|| panic!("the figure two above is named: {v:?}"));
    let starts_at =
        two_above.get("starts_at").unwrap_or_else(|| panic!("a figure two above names `starts_at`: {two_above:?}"));
    assert!(
        str_of(starts_at, "cell").is_some_and(|c| c.contains("/top?")),
        "`starts_at` is the spoiled figure: {two_above:?}"
    );
    assert_eq!(
        (str_of(starts_at, "held").as_deref(), str_of(starts_at, "recalculated").as_deref()),
        (Some("999"), Some("10")),
        "{two_above:?}"
    );
    for d in &diffs {
        assert_eq!(str_of(d, "held").as_deref(), Some("999"), "{d:?}");
        assert_eq!(str_of(d, "recalculated").as_deref(), Some("10"), "{d:?}");
    }
    let with_starts_at = diffs.iter().filter(|d| d.get("starts_at").is_some_and(|l| !matches!(l, Value::Null))).count();
    assert!(with_starts_at >= 1, "the figure above names `starts_at`, the spoiled one: {v:?}");
}

// ---------------------------------------------------------------------------------------------------------------------------- 3

/// 3a. The old mark: its check is not trusted, `get` is right, nothing differs.
#[test]
fn c3a_the_old_marks_are_not_trusted_and_nothing_differs() {
    let (_d, home) = home();
    kept_over_the_move(&home, "x", 1);
    let c = rusqlite::Connection::open(home.join("store.sqlite")).unwrap();
    c.execute("UPDATE computed_checks SET mark = ''", []).unwrap();
    drop(c);
    let (_, g) = get(&home, r#"local/top(id: "x")"#);
    assert_eq!(value_of(&g), "99", "an untrusted check: the figure is worked out again");
    let (code, v) = check(&home, &["--all"]);
    assert_eq!(code, 0, "{v:?}");
    assert!(differences(&v).is_empty(), "{v:?}");
}

/// 3b. The same row with a good mark: `get` is wrong and the command names it.
#[test]
fn c3b_a_good_mark_on_the_old_row_is_named() {
    let (_d, home) = home();
    kept_over_the_move(&home, "x", 1);
    let (_, g) = get(&home, r#"local/top(id: "x")"#);
    assert_eq!(value_of(&g), "10", "setup: with a good mark get is wrong, as 0.7.1's was");
    let (code, v) = check(&home, &["--all"]);
    assert_eq!(code, 1, "{v:?}");
    let diffs = differences(&v);
    assert_eq!(diffs.len(), 1, "{v:?}");
    assert_eq!(
        (str_of(&diffs[0], "held").as_deref(), str_of(&diffs[0], "recalculated").as_deref()),
        (Some("10"), Some("99"))
    );
}

// ---------------------------------------------------------------------------------------------------------------------------- 4

/// 4. It writes nothing, also after differences, and two runs give the same.
#[test]
fn c4_it_writes_nothing_and_two_runs_agree() {
    let (_d, home) = home();
    kept_over_the_move(&home, "x", 1);
    let before = tables(&home);
    let (code, first) = check(&home, &["--all", "--seed", "7"]);
    assert_eq!(code, 1);
    assert_eq!(
        tables(&home),
        before,
        "every table's rows, and the checks' columns, before and after, with a difference"
    );
    let (_, second) = check(&home, &["--all", "--seed", "7"]);
    for k in ["seed", "held", "looked_at", "equal", "differences"] {
        assert_eq!(first.get(k).map(|v| v.to_jcs()), second.get(k).map(|v| v.to_jcs()), "{k}");
    }
    assert_eq!(tables(&home), before);
}

// ---------------------------------------------------------------------------------------------------------------------------- 6

/// 6. The sample leans: 2,000 plain figures and 10 with `if`, each of the 10 kept wrong: `--sample 40` names all 10; the same seed gives the
///    same.
#[test]
fn c6_the_sample_leans_to_the_figures_with_an_if() {
    let (_d, home) = home();
    put_rows(&home, 2000, &tx(1));
    let (code, _) = get(&home, "local/plainsum()");
    assert_eq!(code, 0, "the 2,000 plain figures are held");
    let ids: Vec<String> = (0..10).map(|i| format!("k{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    kept_over_the_moves(&home, &refs, 10);
    // Setup: with the good marks `get` is wrong (10) for each of the ten, asked on a COPY of the home so that what is checked stays as it is.
    let copy = TempDir::new("recheck-copy");
    copy_dir(&home, &copy.path().join("home"));
    for id in &ids {
        let (code, v) = get(&copy.path().join("home"), &format!(r#"local/top(id: "{id}")"#));
        assert_eq!((code, value_of(&v).as_str()), (0, "10"), "setup: get of {id} is wrong, 10");
    }
    let (code, v) = check(&home, &["--sample", "40", "--seed", "5"]);
    assert_eq!(code, 1, "{v:?}");
    assert_eq!(num_of(&v, "looked_at"), 40, "{v:?}");
    assert_eq!(differences(&v).len(), 10, "all 10 are among the 40: {v:?}");
    let (_, again) = check(&home, &["--sample", "40", "--seed", "5"]);
    assert_eq!(
        v.get("differences").map(|d| d.to_jcs()),
        again.get("differences").map(|d| d.to_jcs()),
        "the same seed gives the same sample"
    );
}

// ---------------------------------------------------------------------------------------------------------------------------- 7

/// 7. `--seconds 0` looks at none and says so; a wrong call exits 2.
#[test]
fn c7_seconds_zero_looks_at_none_and_a_wrong_call_exits_2() {
    let (_d, home) = home();
    put(&home, "local/lina", "id", "x", "1", &tx(1));
    put(&home, "local/linb", "kb", "x", "10", &tx(2));
    put(&home, "local/linc", "kc", "x", "10", &tx(3));
    assert_eq!(get(&home, r#"local/top(id: "x")"#).0, 0);
    let (code, v) = check(&home, &["--all", "--seconds", "0"]);
    assert_eq!(code, 0, "{v:?}");
    assert_eq!(num_of(&v, "looked_at"), 0, "looks at none: {v:?}");
    for bad in [vec!["--nonsense"], vec!["--sample", "0"], vec!["--sample", "5", "--all"]] {
        let (code, out, err) = dm(&home, &{
            let mut a = vec!["--offline", "recheck"];
            a.extend(bad.iter().copied());
            a
        });
        assert_eq!(code, 2, "{bad:?}: {out}{err}");
    }
}
