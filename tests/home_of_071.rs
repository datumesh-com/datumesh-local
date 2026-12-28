//! A home as 0.7.1 leaves it, opened by the new store (release 0.7.2; the kept figure that took another way). Written, NOT
//! compiled or run by me. Each step is its own `datumesh_local::cli::run` on one `--home` with `--offline`; the file
//! `<home>/store.sqlite` is changed with `rusqlite` only while no Resolver is open.
//!
//! The world is form 1's: a 1, b 10, c 10; `top` and `above` asked (10, kept); then a 2 and c 99 published with NO question
//! after them. The checks of `top` and `above` name a and b only; they are moved over c 99 (the fault) by
//! `UPDATE computed_checks SET checked_seq = (SELECT max(seq) FROM versions), checked_recorded = (SELECT max(coalesce(recorded, tx)) FROM versions)` (the latest recorded instant of the
//! store, as a really moved check has it); then the file is made what 0.7.1 leaves:
//! `ALTER TABLE computed_checks DROP COLUMN mark` and migration 19 deleted from `datumesh_schema_migrations`.
//! * `a_home_of_0_7_1_is_proved_again_and_answers_99`: the new store migrates at the first question; `top` and `above` give 99,
//!   twice; migration 19 is recorded; every receipt held before is unchanged byte for byte; the checks now handed out carry
//!   the mark `3 <checked_seq> <checked_recorded>` (the joined line's generation).
//! * `guard_a_trusted_moved_check_gives_the_old_figure`: the same rows with the column kept and the mark set to
//!   `'3 ' || checked_seq || ' ' || checked_recorded` (a trusted check): the answer is the OLD figure 10. If it is not 10, the
//!   rows are not the dangerous ones and the first test proves nothing (the engine's horizon rules,
//!   `Req::row_fresh`/`inputs_hold`, may ask for more than checked_seq: then the UPDATE must be widened).
//! * `a_mark_of_0_7_2_is_not_trusted_and_the_figure_is_proved_again`: the same rows with every mark set to
//!   `'1 ' || checked_seq || ' ' || checked_recorded` (exactly what 0.7.2 writes, so 0.7.2 would trust it), and again on a
//!   home of its own with a mark beginning `'2 '` (written only by a build between, never released): the joined line
//!   trusts neither, so `top` and `above` give 99 at the first question and at the second, every receipt held before is
//!   unchanged byte for byte, and the checks handed out afterwards carry the joined line's mark `3 ...`. The guard above
//!   shows that the same rows do give 10 when the mark is trusted.

mod common;

use common::*;
use datumesh_core::json;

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

fn home(what: &str) -> TempDir {
    let dir = TempDir::new(what);
    datumesh_local::Config::in_dir(dir.path()).unwrap();
    dir
}

const TOP: &str =
    r#"if local.invalid/lina(id: id) = "1" then local.invalid/linb(kb: id) else local.invalid/linc(kc: id)"#;

fn sql(dir: &TempDir, text: &str) {
    let c = rusqlite::Connection::open(dir.path().join("store.sqlite")).unwrap();
    c.execute_batch(text).unwrap_or_else(|e| panic!("{text}: {e}"));
}

fn one<T: rusqlite::types::FromSql>(dir: &TempDir, text: &str) -> T {
    let c = rusqlite::Connection::open_with_flags(
        dir.path().join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    c.query_row(text, [], |r| r.get(0)).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn receipts(dir: &TempDir) -> Vec<(String, Vec<u8>)> {
    let c = rusqlite::Connection::open_with_flags(
        dir.path().join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut st = c.prepare("SELECT hash, bytes FROM receipts ORDER BY hash").unwrap();
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))).unwrap().map(|x| x.unwrap()).collect()
}

/// Form 1's world up to "a 2, c 99, no question after them", the checks moved over c 99 (the fault).
fn moved_home() -> TempDir {
    let dir = home("home071");
    stored(&dir, "lina", "id", "string");
    stored(&dir, "linb", "kb", "string");
    stored(&dir, "linc", "kc", "string");
    formula(&dir, "top", "id", "string", TOP);
    formula(&dir, "above", "id", "string", &call("top", "id").replace(r#""x""#, "id"));
    put(&dir, "lina", "id", "string", "1");
    put(&dir, "linb", "kb", "string", "10");
    put(&dir, "linc", "kc", "string", "10");
    for f in ["top", "above"] {
        assert_eq!(get(&dir, &call(f, "id")), "10");
    }
    put(&dir, "lina", "id", "string", "2");
    put(&dir, "linc", "kc", "string", "99");
    let n: i64 = one(&dir, "SELECT count(*) FROM computed_checks");
    assert!(n >= 2, "the checks of top and above are held ({n})");
    sql(
        &dir,
        "UPDATE computed_checks SET checked_seq = (SELECT max(seq) FROM versions), \
         checked_recorded = (SELECT max(coalesce(recorded, tx)) FROM versions)",
    );
    dir
}

#[test]
fn a_home_of_0_7_1_is_proved_again_and_answers_99() {
    let dir = moved_home();
    // What 0.7.1 leaves: no column `mark`, no table of migration 20 (each takes its own triggers with it) nor its three
    // triggers on `versions`, and neither migration recorded.
    sql(
        &dir,
        "ALTER TABLE computed_checks DROP COLUMN mark; \
         DROP TRIGGER versions_cell_values; DROP TRIGGER versions_function_marks; \
         DROP TRIGGER versions_function_marks_raw; DROP TABLE cell_values; DROP TABLE keyed_reads; \
         DELETE FROM datumesh_schema_migrations WHERE version IN (19, 20);",
    );
    assert_eq!(one::<i64>(&dir, "SELECT count(*) FROM datumesh_schema_migrations"), 18, "the 18 migrations of 0.7.1");
    assert_eq!(one::<i64>(&dir, "SELECT count(*) FROM pragma_table_info('computed_checks') WHERE name = 'mark'"), 0);
    let before = receipts(&dir);
    for f in ["top", "above"] {
        let t = call(f, "id");
        assert_eq!(
            get(&dir, &t),
            "99",
            "{f}: a check moved over c 99 is not trusted by the new store (0.7.1 gives the old 10)"
        );
        assert_eq!(get(&dir, &t), "99", "{f} asked again");
    }
    assert_eq!(
        one::<i64>(&dir, "SELECT count(*) FROM datumesh_schema_migrations WHERE version = 19"),
        1,
        "migration 19 recorded"
    );
    assert_eq!(one::<i64>(&dir, "SELECT count(*) FROM pragma_table_info('computed_checks') WHERE name = 'mark'"), 1);
    let after = receipts(&dir);
    for (h, b) in &before {
        let held = after.iter().find(|(h2, _)| h2 == h).unwrap_or_else(|| panic!("receipt {h} is gone"));
        assert!(held.1 == *b, "receipt {h} changed");
    }
    // The checks handed out now carry the mark; those the old store left have none.
    let marked: i64 = one(&dir, "SELECT count(*) FROM computed_checks WHERE mark <> ''");
    assert!(marked >= 2, "a check with a mark for top and one for above ({marked})");
    let wrong: i64 = one(
        &dir,
        "SELECT count(*) FROM computed_checks WHERE mark <> '' AND mark <> '3 ' || checked_seq || ' ' || checked_recorded",
    );
    assert_eq!(wrong, 0, "every mark is `3 <checked_seq> <checked_recorded>`");
}

#[test]
fn guard_a_trusted_moved_check_gives_the_old_figure() {
    let dir = moved_home();
    sql(&dir, "UPDATE computed_checks SET mark = '3 ' || checked_seq || ' ' || checked_recorded");
    for f in ["top", "above"] {
        let v = get(&dir, &call(f, "id"));
        assert_eq!(
            v, "10",
            "{f}: a trusted check moved over c 99 must give the OLD figure 10; if it does not, these rows are not the dangerous ones \
             and a_home_of_0_7_1_is_proved_again_and_answers_99 proves nothing (got {v})"
        );
    }
}

#[test]
fn a_mark_of_0_7_2_is_not_trusted_and_the_figure_is_proved_again() {
    // `1` is what release 0.7.2 writes; `2` was written only by a build between, never released.
    for generation in ["1", "2"] {
        let dir = moved_home();
        let set = format!("'{generation} ' || checked_seq || ' ' || checked_recorded");
        sql(&dir, &format!("UPDATE computed_checks SET mark = {set}"));
        let old: i64 = one(&dir, &format!("SELECT count(*) FROM computed_checks WHERE mark = {set}"));
        assert!(old >= 2, "generation {generation}: the checks of top and above carry the mark just set ({old})");
        let before = receipts(&dir);
        for f in ["top", "above"] {
            let t = call(f, "id");
            assert_eq!(
                get(&dir, &t),
                "99",
                "{f}: a check moved over c 99 with a mark of generation {generation} is not trusted by the joined line"
            );
            assert_eq!(get(&dir, &t), "99", "{f} asked again (generation {generation})");
        }
        let after = receipts(&dir);
        for (h, b) in &before {
            let held = after.iter().find(|(h2, _)| h2 == h).unwrap_or_else(|| panic!("receipt {h} is gone"));
            assert!(held.1 == *b, "receipt {h} changed (generation {generation})");
        }
        // Rows of older versions of the figures may rightly keep their old mark: only the good ones are counted.
        let good: i64 = one(
            &dir,
            "SELECT count(*) FROM computed_checks WHERE mark = '3 ' || checked_seq || ' ' || checked_recorded",
        );
        assert!(good >= 2, "generation {generation}: a good mark of the joined line for top and for above ({good})");
    }
}
