//! A home made by the RELEASED 0.7.2, opened and upgraded (BRIEF-where.md: migration 20 of SQLite, the table of values). Written, NOT
//! compiled or run by me. `data/home-072/` was made by the released binary (datumesh-0.7.2-x86_64-unknown-linux-musl, its sha256
//! checked) with the script `data/home-072/make.sh` beside it; nothing in it was changed. Its key is the one it made for itself, for
//! no other use.
//!
//! In it: `local/date(id)` and `local/amount(id)`; a (day 1, then day 2), b (day 1), c (day 2, then withdrawn), d (day 3); the
//! figures `n_all(d)` by `filter`, asked and kept after each change; and three functions in which `where` is a NAME: the argument of
//! `named`, the `let` of `named_let`, the lambda's of `named_lambda`.
//!
//! * the rows that were recorded before the table of values was there are found by value, as of now and as of before each change;
//! * a row that moves after the upgrade changes both days, by a resolver that lives on and by new runs;
//! * the functions that use the word as a name answer as they did, and no receipt of 0.7.2 is changed.

#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;

use common::{data, envelope, jsonl, s, TempDir};
use datumesh_core::json::Value;
use datumesh_local::{Config, Resolver};

/// Between the first six cells and a's move; between a's move and the withdrawal of c (`make.sh` printed them).
const BEFORE_MOVE: &str = "2026-12-28T08:05:11.218126Z";
const BEFORE_WITHDRAWAL: &str = "2026-12-28T08:05:12.166064Z";
const DAYS: [&str; 3] = ["2026-03-01", "2026-03-02", "2026-03-03"];

fn home(label: &str) -> TempDir {
    let dir = TempDir::new(label);
    for f in ["store.sqlite", "index.sqlite", "config.json", "aliases.json", "machine.key"] {
        let to = dir.path().join(f);
        std::fs::copy(data(&format!("home-072/{f}")), &to).unwrap();
        let mode = if f == "machine.key" { 0o600 } else { 0o644 };
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    dir
}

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

fn value(body: &str) -> String {
    let v = envelope(body.lines().next().unwrap_or_default().as_bytes());
    s(v.get("receipt").unwrap_or_else(|| panic!("no receipt: {body}")), "value")
}

fn get(dir: &TempDir, request: &str) -> String {
    value(&ok(dir, &["get", request]))
}

fn one(dir: &TempDir, sql: &str) -> i64 {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let c = rusqlite::Connection::open_with_flags(dir.path().join("store.sqlite"), flags).unwrap();
    c.query_row(sql, [], |r| r.get(0)).unwrap_or_else(|e| panic!("{sql}: {e}"))
}

fn receipts(dir: &TempDir) -> Vec<(String, Vec<u8>)> {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let c = rusqlite::Connection::open_with_flags(dir.path().join("store.sqlite"), flags).unwrap();
    let mut st = c.prepare("SELECT hash, bytes FROM receipts ORDER BY hash").unwrap();
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn publish(dir: &TempDir, id: &str, function: &str, ty: &str, v: &str) {
    let line = format!(
        r#"{{"cell": {{"fn": "local/{function}", "args": {{"id": {{"type": "string", "value": "{id}"}}}}}}, "value": {{"type": "{ty}", "value": "{v}"}}, "licence": "CC0-1.0", "summary": "Synthetic test data."}}"#
    );
    let path = jsonl(dir, "after.jsonl", &[&line]);
    ok(dir, &["publish", &path.to_string_lossy()]);
}

fn define(dir: &TempDir) {
    let sig = |unit: &str| {
        format!(
            r#"{{"args":{{"d":{{"type":"date","valid":false}}}},"order":["d"],"returns":{{"type":"number","unit":"{unit}"}}}}"#
        )
    };
    let list = "where(local.invalid/date(id: *), d)";
    ok(dir, &["define", "local/n", "--formula", &format!("count({list})"), "--signature", &sig("count")]);
    let total = format!("sum(for_each(local.invalid/amount(id: *), {list}))");
    ok(dir, &["define", "local/total", "--formula", &total, "--signature", &sig("1")]);
}

/// `calc` as of `asof`: a figure defined after the upgrade has no name as of before it, and a calculation has.
fn counted(dir: &TempDir, how: &str, day: &str, asof: &str) -> String {
    let list = match how {
        "where" => format!("where(local.invalid/date(id: *), {day})"),
        _ => format!("filter(local.invalid/date(id: *), x -> x = {day})"),
    };
    let out = ok(dir, &["calc", &format!("count({list})"), "--asof", asof]);
    let line = out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"));
    s(&envelope(line.as_bytes()), "value")
}

#[test]
fn the_home_is_what_0_7_2_leaves() {
    let dir = home("h072-guard");
    assert_eq!(one(&dir, "SELECT max(version) FROM datumesh_schema_migrations"), 19, "the migrations of 0.7.2");
    assert_eq!(one(&dir, "SELECT count(*) FROM sqlite_master WHERE name = 'cell_values'"), 0);
    assert_eq!(one(&dir, "SELECT count(*) FROM versions"), 10, "six dates and four amounts");
}

#[test]
fn the_rows_of_a_home_of_0_7_2_are_found_by_value_as_of_now_and_as_of_then() {
    let dir = home("h072-rows");
    let before = receipts(&dir);
    define(&dir);
    assert_eq!(one(&dir, "SELECT max(version) FROM datumesh_schema_migrations"), 20, "upgraded at the first use");
    for (day, n, total) in [(DAYS[0], "1", "5"), (DAYS[1], "1", "10"), (DAYS[2], "1", "4")] {
        for _ in 0..2 {
            assert_eq!(get(&dir, &format!("local.invalid/n(d: {day})")), n, "{day}");
            assert_eq!(get(&dir, &format!("local.invalid/total(d: {day})")), total, "{day}");
            assert_eq!(get(&dir, &format!("local.invalid/n_all(d: {day})")), n, "{day}: the figure of 0.7.2");
        }
    }
    for (asof, want) in [(BEFORE_MOVE, ["2", "1", "0"]), (BEFORE_WITHDRAWAL, ["1", "2", "0"])] {
        for (day, want) in DAYS.iter().zip(want) {
            for how in ["where", "filter"] {
                assert_eq!(counted(&dir, how, day, asof), want, "by {how}, {day} as of {asof}");
            }
        }
    }
    let after = receipts(&dir);
    for r in &before {
        assert!(after.contains(r), "receipt {} is gone or changed", r.0);
    }
    let out = ok(&dir, &["recheck", "--all", "--json"]);
    assert!(out.contains(r#""differences":[]"#), "{out}");
}

#[test]
fn a_row_that_moves_after_the_upgrade_changes_both_days() {
    let dir = home("h072-moves");
    define(&dir);
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    let long = Resolver::open(c).unwrap();
    let says = |want: [[&str; 2]; 3], what: &str| {
        for (day, [n, total]) in DAYS.iter().zip(want) {
            for (f, want) in [("n", n), ("total", total), ("n_all", n)] {
                let request = format!("local.invalid/{f}(d: {day})");
                let body = String::from_utf8(long.get(&request).unwrap().body).unwrap();
                assert_eq!(value(&body), want, "{what}: {f} of {day}, the resolver that lives on");
                assert_eq!(get(&dir, &request), want, "{what}: {f} of {day}, a new run");
            }
        }
    };
    says([["1", "5"], ["1", "10"], ["1", "4"]], "as it was");
    // b's date was recorded by 0.7.2 alone: that it was day 1 is known by the migration.
    publish(&dir, "b", "date", "date", DAYS[1]);
    says([["0", "0"], ["2", "15"], ["1", "4"]], "b moved");
    publish(&dir, "a", "date", "date", DAYS[0]);
    says([["1", "10"], ["1", "5"], ["1", "4"]], "a is back on its first day");
    // c was withdrawn by 0.7.2.
    publish(&dir, "c", "date", "date", DAYS[2]);
    says([["1", "10"], ["1", "5"], ["2", "11"]], "c has a date again");
}

#[test]
fn the_functions_that_use_the_word_as_a_name_answer_as_they_did() {
    let dir = home("h072-names");
    // The first three were asked in 0.7.2, the others were not.
    for (request, want) in [
        ("local.invalid/named(where: -3)", "3"),
        (r#"local.invalid/named_let(id: "a")"#, "20"),
        ("local.invalid/named_lambda(k: 1)", "26"),
        ("local.invalid/named(where: 7)", "7"),
        (r#"local.invalid/named_let(id: "b")"#, "10"),
        ("local.invalid/named_lambda(k: 2)", "52"),
    ] {
        assert_eq!(get(&dir, request), want, "{request}");
    }
    // Their hashes are those of 0.7.2: the same body defined again is the same function.
    let sig = r#"{"args":{"where":{"type":"number","unit":"1","valid":false}},"order":["where"],"returns":{"type":"number","unit":"1"}}"#;
    let out =
        ok(&dir, &["define", "local/again", "--formula", "if where > 1 then where else -where", "--signature", sig]);
    let line = out.lines().find(|l| l.starts_with('{')).unwrap();
    let v: Value = envelope(line.as_bytes());
    assert_eq!(s(&v, "fn_hash"), "16edb50702036caa4a969e6ccc29f4acf84fc872f8eff9ace792f04a6dc68c01");
    // The name beside the word, in a new body.
    let both = "count(where(local.invalid/date(id: *), where))";
    let sig = r#"{"args":{"where":{"type":"date","valid":false}},"order":["where"],"returns":{"type":"number","unit":"count"}}"#;
    ok(&dir, &["define", "local/both", "--formula", both, "--signature", sig]);
    assert_eq!(get(&dir, &format!("local.invalid/both(where: {})", DAYS[2])), "1");
}
