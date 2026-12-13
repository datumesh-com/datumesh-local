//! Two faults of `import-table` in the released 0.6.0, found by the experiments session (to/build 2026-12-13-04,
//! section 3; CONTRACT-piece3-final.md). Written before the fix: on 0.6.0 the tests of the fixed behaviour fail.
//!
//! * **Fault 1: one name rule for every route.** `--publish` took `--function local/f` (stored `local.invalid/f`), while
//!   `--out` refused it with `E_CANON_NAME` and wanted `local.invalid/f`. Part D's rule (D24: the tool reads `local/f`,
//!   `@local/f` and `local.invalid/f`, and writes `local.invalid/f`) now holds for `import-table` too: `--out` with
//!   any spelling writes the same file, naming `local.invalid/f`, and `--publish` takes all three.
//! * **Fault 2: `--out`, then `datumesh publish <file>`, never worked.** The file's function line carried `"bound": <the
//!   instant the file was written>`, and `publish` refuses a binding that starts before the mesh clock (rule A). The
//!   pinned behaviour: where the times are left to the run (no `--asof`, no `--bound`), `--out` leaves them to the
//!   publish: the function line has no `bound`, and the cell lines no `tx` and no `asof`, so the publish's clock gives
//!   all three (one instant: tx = asof = the binding's start, the page's rule). A `--bound` or an `--asof` given is
//!   written as given. Rule A stays: an earlier start, hand-written or given, is refused. `--to-folder` is unchanged.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::{dm, envelope, publish_to_folder, publisher_home, snapshot, write_fixed_key};
use table_import::{
    cells, data, function_lines, import, import_report, path_str, read_lines, scalar, set_flag, str_of, trial_flags,
    trial_flags_now, with_out, CO2, ROWS, T0,
};

/// The three spellings of the function `f` of this machine (part D, D24), and the one written.
const SPELLINGS: [&str; 3] = ["local/f", "@local/f", "local.invalid/f"];
const F_FULL: &str = "local.invalid/f";
/// The experiments session's name (fault 2's reproduction).
const FXR: &str = "local/fxr";
const FXR_FULL: &str = "local.invalid/fxr";

fn ok(code: i32, out: &str, err: &str, what: &str) {
    assert_eq!(code, 0, "{what}\nstdout: {out}\nstderr: {err}");
}

/// The trial's flags with times left to the run, the data the publisher's own (`--own`, no `--relayed-from`).
fn own_now(function: &str) -> Vec<String> {
    let mut v = trial_flags_now(function);
    let at = v.iter().position(|a| a == "--relayed-from").unwrap();
    v.drain(at..at + 5);
    v.push("--own".into());
    v
}

/// `args` with `--retrieved` set to `value` (added when absent).
fn with_retrieved(mut args: Vec<String>, value: &str) -> Vec<String> {
    match args.iter().position(|a| a == "--retrieved") {
        Some(at) => args[at + 1] = value.to_string(),
        None => args.extend(["--retrieved".to_string(), value.to_string()]),
    }
    args
}

fn with_publish(args: &[String]) -> Vec<String> {
    let mut v = args.to_vec();
    v.push("--publish".into());
    v
}

/// A fresh home (the default configuration) named `name` under `dir`.
fn fresh(dir: &Path, name: &str) -> PathBuf {
    let d = dir.join(name);
    std::fs::create_dir_all(&d).unwrap();
    publisher_home(&d)
}

/// A read-only connection to a home's store.
fn store(home: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(home.join("store.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
}

/// Every stored version's receipt, parsed, in insertion order.
fn stored_receipts(home: &Path) -> Vec<Value> {
    let c = store(home);
    let mut st =
        c.prepare("SELECT r.bytes FROM versions v JOIN receipts r ON r.hash = v.receipt_hash ORDER BY v.seq").unwrap();
    st.query_map([], |r| r.get::<_, Vec<u8>>(0)).unwrap().map(|b| json::parse(&b.unwrap()).unwrap()).collect()
}

/// The time-free content of a store: for each cell, its id, function, arguments, value, licence, summary and source
/// name; and the function's binding (name, hash).
fn time_free(home: &Path) -> (BTreeSet<String>, Vec<(String, String)>) {
    let cells: BTreeSet<String> = stored_receipts(home)
        .iter()
        .map(|r| {
            let keep: Vec<(String, Value)> = ["cell", "value", "type", "licence", "summary", "publisher"]
                .iter()
                .filter_map(|k| r.get(k).map(|v| (k.to_string(), v.clone())))
                .chain(r.get("source").and_then(|s| s.get("name")).map(|n| ("source".to_string(), n.clone())))
                .collect();
            String::from_utf8(Value::Object(keep).to_jcs()).unwrap()
        })
        .collect();
    let c = store(home);
    let mut st = c.prepare("SELECT fn_name, fn_hash FROM name_bindings ORDER BY fn_name").unwrap();
    let bindings = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    (cells, bindings)
}

fn versions_count(home: &Path) -> i64 {
    if !home.join("store.sqlite").exists() {
        return 0;
    }
    store(home).query_row("SELECT count(*) FROM versions", [], |r| r.get(0)).unwrap()
}

fn get_value(home: &Path, function: &str, country: &str, year: &str) -> String {
    let call = format!(r#"{function}(country: "{country}", year: {year})"#);
    let (code, out, err) = dm(home, &["get", &call]);
    ok(code, &out, &err, &call);
    scalar(envelope(&out).get("receipt").unwrap_or_else(|| panic!("a receipt: {out}"))).1
}

// =====================================================================================================================
// Fault 1: one name rule for every route

#[test]
fn out_takes_every_spelling_of_a_local_name_and_writes_one_file_naming_local_invalid() {
    let dir = TempDir::new("f1-out-spellings");
    let mut files = Vec::new();
    for (i, spelling) in SPELLINGS.iter().enumerate() {
        let home = fresh(dir.path(), &format!("h{i}"));
        let out = dir.path().join(format!("lines-{i}.jsonl"));
        // Times fixed (T0), so the three files can be compared byte for byte.
        let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(&trial_flags(spelling), &out));
        ok(code, &o, &e, &format!("--out --function {spelling}"));
        assert!(!e.contains("E_CANON_NAME"), "{spelling} is a name of this machine: {e}");
        assert_eq!(str_of(&import_report(&o), "function"), F_FULL, "the report names {F_FULL}: {o}");
        let lines = read_lines(&out);
        assert_eq!(str_of(function_lines(&lines)[0], "function"), F_FULL, "{spelling}: the function line");
        for c in cells(&lines) {
            assert_eq!(str_of(c.get("cell").unwrap(), "fn"), F_FULL, "{spelling}: a cell line");
        }
        for l in lines.iter().filter(|l| l.get("catalog").is_some()) {
            assert_eq!(str_of(l, "catalog"), F_FULL, "{spelling}: the catalogue line");
        }
        files.push(std::fs::read(&out).unwrap());
    }
    assert!(files[0] == files[1] && files[1] == files[2], "one file for the three spellings");
}

#[test]
fn publish_takes_every_spelling_too_and_stores_local_invalid() {
    let dir = TempDir::new("f1-publish-spellings");
    for (i, spelling) in SPELLINGS.iter().enumerate() {
        let home = fresh(dir.path(), &format!("h{i}"));
        let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_publish(&own_now(spelling)));
        ok(code, &o, &e, &format!("--publish --function {spelling}"));
        assert_eq!(str_of(&import_report(&o), "function"), F_FULL, "the report names {F_FULL}: {o}");
        assert_eq!(get_value(&home, F_FULL, "World", "2000"), "25507.824", "{spelling}");
        let (_, bindings) = time_free(&home);
        assert_eq!(bindings.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), [F_FULL], "{spelling}");
    }
}

// =====================================================================================================================
// Fault 2: --out, then publish

/// `import-table --out` in `home` with `args`: the file.
fn out_file(home: &Path, dir: &Path, name: &str, args: &[String]) -> PathBuf {
    let out = dir.join(name);
    let (code, o, e) = import(home, &path_str(&data("co2.csv")), &with_out(args, &out));
    ok(code, &o, &e, "import-table --out");
    out
}

#[test]
fn out_then_publish_in_a_fresh_home_succeeds_and_gives_the_cells_of_publish() {
    let dir = TempDir::new("f2-two-step");
    // The two-step route, as the experiments session ran it, in a fresh home (the full name, which 0.6.0's --out took).
    let a = fresh(dir.path(), "a");
    let file = out_file(&a, dir.path(), "fxr.jsonl", &own_now(FXR_FULL));
    let (code, out, err) = dm(&a, &["publish", &path_str(&file)]);
    ok(code, &out, &err, "datumesh publish <the --out file>");
    assert!(!err.contains("rule A"), "{err}");
    // The one-step route, in another fresh home.
    let b = fresh(dir.path(), "b");
    let (code, o, e) = import(&b, &path_str(&data("co2.csv")), &with_publish(&own_now(FXR)));
    ok(code, &o, &e, "import-table --publish");
    // The same cells, values, licence, summary and binding.
    let (ta, tb) = (time_free(&a), time_free(&b));
    assert_eq!(ta.0.len(), ROWS.len(), "one cell a row");
    assert_eq!(ta, tb, "the two routes give the same cells and binding");
    assert_eq!(ta.1[0].0, FXR_FULL);
    for (country, year, _, canonical) in ROWS {
        assert_eq!(get_value(&a, FXR_FULL, country, year), *canonical, "{country} {year}");
    }
    // One instant, the publish's: every tx and asof, and the binding's start.
    let start: String =
        store(&a).query_row("SELECT tx FROM name_bindings WHERE fn_name = ?1", [FXR_FULL], |r| r.get(0)).unwrap();
    for r in stored_receipts(&a) {
        assert_eq!((str_of(&r, "tx"), str_of(&r, "asof")), (start.clone(), start.clone()), "tx = asof = the start");
    }
    // Publishing the same file again writes nothing.
    let (code, out, err) = dm(&a, &["publish", &path_str(&file)]);
    ok(code, &out, &err, "the same file again");
    assert_eq!(versions_count(&a), ROWS.len() as i64, "nothing more: {out}");
}

#[test]
fn out_leaves_times_left_to_the_run_to_the_publish_and_writes_given_times_as_given() {
    let dir = TempDir::new("f2-file");
    let home = fresh(dir.path(), "h");
    // Times left to the run: no bound, no tx, no asof.
    let lines = read_lines(&out_file(&home, dir.path(), "now.jsonl", &own_now(FXR_FULL)));
    let f = function_lines(&lines)[0];
    assert!(f.get("bound").is_none(), "no bound: the publish's clock starts the binding: {}", files_host::jcs(f));
    for c in cells(&lines) {
        assert!(c.get("tx").is_none() && c.get("asof").is_none(), "no tx, no asof: {}", files_host::jcs(c));
    }
    // Times given: written as given (a history import, for a folder).
    let mut given = trial_flags(FXR_FULL);
    set_flag(&mut given, "--retrieved", T0);
    let lines = read_lines(&out_file(&home, dir.path(), "given.jsonl", &given));
    assert_eq!(str_of(function_lines(&lines)[0], "bound"), T0);
    for c in cells(&lines) {
        assert_eq!((str_of(c, "tx"), str_of(c, "asof")), (T0.to_string(), T0.to_string()));
    }
}

#[test]
fn relayed_data_with_retrieved_now_takes_the_two_step_route_too() {
    let dir = TempDir::new("f2-relayed-now");
    let home = fresh(dir.path(), "h");
    let args = with_retrieved(trial_flags_now(FXR_FULL), "now");
    let file = out_file(&home, dir.path(), "relayed.jsonl", &args);
    let (code, out, err) = dm(&home, &["publish", &path_str(&file)]);
    ok(code, &out, &err, "publish of a relayed --out file");
    let rs = stored_receipts(&home);
    assert_eq!(rs.len(), ROWS.len());
    for r in &rs {
        let retrieved = str_of(r.get("source").unwrap(), "retrieved");
        let (tx, issued) = (str_of(r, "tx"), str_of(r, "issued"));
        assert!(retrieved <= tx && retrieved <= issued, "retrieved no later than tx and issued (SPEC 8.2): {r:?}");
    }
}

#[test]
fn rule_a_stays_an_earlier_start_hand_written_or_given_is_refused_and_nothing_is_written() {
    let dir = TempDir::new("f2-rule-a");
    let earlier = "2026-12-01T00:00:00.000000Z";
    // A hand-written start in the file.
    let home = fresh(dir.path(), "hand");
    let file = out_file(&home, dir.path(), "plain.jsonl", &own_now(FXR_FULL));
    let edited: Vec<String> = read_lines(&file)
        .into_iter()
        .map(|l| {
            let l = match (l.get("function").is_some(), l) {
                (true, Value::Object(mut m)) => {
                    m.retain(|(k, _)| k != "bound");
                    m.push(("bound".into(), Value::String(earlier.into())));
                    Value::Object(m)
                }
                (_, l) => l,
            };
            String::from_utf8(l.to_jcs()).unwrap()
        })
        .collect();
    let hand = dir.path().join("hand.jsonl");
    std::fs::write(&hand, edited.join("\n") + "\n").unwrap();
    // A start given with --bound (times otherwise left to the run): written as given.
    let mut args = own_now(FXR_FULL);
    args.extend(["--bound".into(), earlier.into()]);
    let given = out_file(&home, dir.path(), "given.jsonl", &args);
    assert_eq!(str_of(function_lines(&read_lines(&given))[0], "bound"), earlier);
    for (what, f) in [("hand-written", &hand), ("--bound", &given)] {
        let h = fresh(dir.path(), &format!("fresh-{}", what.trim_start_matches('-')));
        let (code, out, err) = dm(&h, &["publish", &path_str(f)]);
        assert_eq!(code, 1, "{what}: refused\nstdout: {out}\nstderr: {err}");
        assert!(err.contains("earlier than the mesh clock") && err.contains("(rule A)"), "{what}: {err}");
        assert!(err.contains(earlier) && err.contains(FXR_FULL), "{what}: names the start and the function: {err}");
        assert_eq!(versions_count(&h), 0, "{what}: nothing written");
    }
}

#[test]
fn out_then_publish_to_a_folder_keeps_working() {
    // The files route: `--out` (times left to the run), then `publish --to-folder`; the cells as the folder route gives.
    let dir = TempDir::new("f2-folder");
    let home = fresh(dir.path(), "h");
    let file = out_file(&home, dir.path(), "co2.jsonl", &own_now(CO2));
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let site = dir.path().join("site");
    let (code, out, err) = publish_to_folder(&home, &site, Some(&key), &[&file]);
    ok(code, &out, &err, "publish --to-folder of the --out file");
    let receipts: Vec<Value> = snapshot(&site)
        .into_iter()
        .filter(|(k, _)| k.starts_with("receipts/") && k.ends_with(".json"))
        .map(|(_, v)| json::parse(&v).unwrap())
        .collect();
    assert_eq!(receipts.len(), ROWS.len(), "one receipt a row");
    let mut txs = BTreeSet::new();
    for r in &receipts {
        assert_eq!(str_of(r, "tx"), str_of(r, "asof"), "asof = tx");
        txs.insert(str_of(r, "tx"));
    }
    assert_eq!(txs.len(), 1, "one instant: {txs:?}");
}
