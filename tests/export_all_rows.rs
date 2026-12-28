//! `export` leaves out no row: one that was published without a `tx` too. Until 0.7.2 such a row was recorded and not entered in the
//! index, the bundle was made from the index, and the home that imported it had a total that was too small, without a word. Written
//! beside the repair, NOT compiled or run here.
//!
//! (a) rows without a `tx`, alone and beside rows that have one, corrected and withdrawn, of functions with none, one and two
//!     arguments, published by the library, by the agents' tool and from the file that `import-table --out` writes: the bundle has every
//!     version of the store, and the other home has the right figures after a first import and after a second one;
//! (b) homes made by the RELEASED 0.7.2 with such rows (`data/home-072-rows/`, made by the script beside them): opened by this
//!     program, the bundle has every version of every row that has a value;
//! (c) a row of another host is in the bundle when the index has it, and only then; and the bundle of a home whose rows all have a
//!     `tx` is, byte for byte, the one that 0.7.2 itself exported of it;
//! (d) what `publish` says it published names the row too.
//!
//! (a), (b) and (d) fail on the source of 0.7.2.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;
#[path = "support/tools.rs"]
mod tools;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use common::{data, envelope, jsonl, resolver, s, upstream, ManualClock, TempDir, GBP, HOST, LAPTOP, USD};
use datumesh_core::json::{self, Value};
use datumesh_core::Receipt;
use datumesh_engine::{Clock, SystemClock};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, PublishedCells, Resolver};

const NUMBER: &str = r#"{"type": "number", "unit": "1"}"#;

// ---- two homes -----------------------------------------------------------------------------------------------------------

/// A home of the host `laptop.invalid` (a machine never trusts a key of its own host), offline, with the three recorded
/// functions and a figure over each.
fn laptop(dir: &TempDir) -> Resolver {
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    c.host = LAPTOP.to_string();
    let r = Resolver::open(c).unwrap();
    let sig = |args: &[&str]| {
        let a: Vec<String> = args.iter().map(|k| format!(r#""{k}": {{"type": "string", "valid": false}}"#)).collect();
        let o: Vec<String> = args.iter().map(|k| format!("\"{k}\"")).collect();
        let text = format!(r#"{{"args": {{{}}}, "order": [{}], "returns": {NUMBER}}}"#, a.join(", "), o.join(", "));
        json::parse(text.as_bytes()).unwrap()
    };
    r.define_stored("laptop.invalid/amount", &sig(&["id"])).unwrap();
    r.define_stored("laptop.invalid/line", &sig(&["doc", "no"])).unwrap();
    r.define_stored("laptop.invalid/level", &sig(&[])).unwrap();
    for (f, body) in [
        ("total", "sum(laptop.invalid/amount(id: *))"),
        ("lines", "sum(laptop.invalid/line(doc: *, no: *))"),
        ("twice", "laptop.invalid/level() * 2"),
    ] {
        r.define_formula(&format!("laptop.invalid/{f}"), body, &sig(&[])).unwrap();
    }
    r
}

/// Another home, offline, of the usual host.
fn other(dir: &TempDir) -> Resolver {
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    Resolver::open(c).unwrap()
}

/// A cell line of the laptop's function `f`; `timed`: with the `tx` and the asof of now, else with neither.
fn line(f: &str, args: &[(&str, &str)], outcome: &str, timed: bool) -> String {
    let a: Vec<String> = args.iter().map(|(k, v)| format!(r#""{k}": {{"type": "string", "value": "{v}"}}"#)).collect();
    let now = SystemClock.now();
    let time = if timed { format!(r#""tx": "{now}", "asof": "{now}", "#) } else { String::new() };
    format!(
        r#"{{{time}"cell": {{"fn": "laptop.invalid/{f}", "args": {{{}}}}}, {outcome}, "licence": "CC0-1.0", "summary": "Synthetic test data."}}"#,
        a.join(", ")
    )
}

fn number(v: i64) -> String {
    format!(r#""value": {{"type": "number", "value": "{v}"}}"#)
}

const GONE: &str = r#""withdrawn": "Recorded in error.""#;

fn amount(id: &str, v: i64, timed: bool) -> String {
    line("amount", &[("id", id)], &number(v), timed)
}

fn publish(r: &Resolver, dir: &TempDir, lines: &[String]) -> PublishedCells {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    r.publish_cells(&jsonl(dir, "rows.jsonl", &refs)).unwrap_or_else(|e| panic!("{e:?}: {lines:?}"))
}

fn figure(r: &Resolver, f: &str) -> String {
    let a = r.get(&format!("laptop.invalid/{f}()")).unwrap();
    let v = envelope(&a.body);
    s(v.get("receipt").unwrap_or_else(|| panic!("{f}: {}", tools::jcs(&v))), "value")
}

/// `total`, `lines` and `twice` as `r` has them.
fn figures(r: &Resolver) -> [String; 3] {
    ["total", "lines", "twice"].map(|f| figure(r, f))
}

// ---- a bundle against the store ---------------------------------------------------------------------------------------------

fn list<'a>(bundle: &'a Value, k: &str) -> &'a [Value] {
    match bundle.get(k) {
        Some(Value::Array(a)) => a,
        other => panic!("{k}: {other:?}"),
    }
}

/// The versions of a bundle: cell id, tx, receipt.
fn versions(bundle: &[u8]) -> BTreeSet<(String, String, String)> {
    let v = json::parse(bundle).unwrap();
    list(&v, "versions").iter().map(|x| (s(x, "cell_id"), s(x, "tx"), s(x, "receipt"))).collect()
}

/// Every version of the store of the home `dir`, read from its file.
fn recorded(dir: &Path) -> BTreeSet<(String, String, String)> {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let c = rusqlite::Connection::open_with_flags(dir.join("store.sqlite"), flags).unwrap();
    let mut st = c.prepare("SELECT cell_id, tx, receipt_hash FROM versions").unwrap();
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    let all: BTreeSet<(String, String, String)> = rows.map(Result::unwrap).collect();
    all
}

/// The bundle of a home that has rows of its own only: every version of the store, `n` of them.
fn whole(r: &Resolver, dir: &Path, n: usize) -> Vec<u8> {
    let b = r.export().unwrap();
    let (has, want) = (versions(&b), recorded(dir));
    assert_eq!(want.len(), n, "the versions of the store");
    let missing: Vec<_> = want.difference(&has).collect();
    assert!(missing.is_empty(), "the bundle leaves out {} of {n}: {missing:?}", missing.len());
    assert_eq!(has, want);
    b
}

fn import(to: &Resolver, bundle: &[u8], key: &str) {
    let im = to.import(bundle, &[key.to_string()]).unwrap();
    assert!(im.failed.is_empty(), "{:?}", im.failed);
}

// ---- (a) and (d) ---------------------------------------------------------------------------------------------------------------

#[test]
fn rows_without_a_tx_reach_the_other_home_at_the_first_import_and_at_the_second() {
    let (da, db) = (TempDir::new("exp-a"), TempDir::new("exp-b"));
    let (a, b) = (laptop(&da), other(&db));
    let key = a.key_id();
    publish(
        &a,
        &da,
        &[
            amount("a", 10, true),
            amount("b", 5, false),
            amount("c", 7, false),
            amount("f", 1, true),
            line("line", &[("doc", "x"), ("no", "1")], &number(4), false),
            line("line", &[("doc", "x"), ("no", "2")], &number(8), true),
            line("level", &[], &number(3), false),
        ],
    );
    assert_eq!(figures(&a), ["23", "12", "6"], "at home");
    import(&b, &whole(&a, da.path(), 7), &key);
    assert_eq!(figures(&b), ["23", "12", "6"], "after the first import");
    // Corrections without a tx, of a row that had none and of one that had; a new row; and one of each other function.
    publish(&a, &da, &[amount("b", 6, false), amount("f", 2, false), amount("g", 100, false)]);
    publish(
        &a,
        &da,
        &[
            line("line", &[("doc", "y"), ("no", "1")], &number(20), false),
            line("level", &[], &number(4), false),
            amount("a", 11, true),
        ],
    );
    assert_eq!(figures(&a), ["126", "32", "8"], "at home");
    import(&b, &whole(&a, da.path(), 13), &key);
    assert_eq!(figures(&b), ["126", "32", "8"], "after the second import");
}

#[test]
fn a_home_with_no_tx_at_all() {
    let (da, db) = (TempDir::new("exp-none-a"), TempDir::new("exp-none-b"));
    let (a, b) = (laptop(&da), other(&db));
    let mut rows: Vec<String> = (1..=20).map(|i| amount(&format!("r{i}"), i, false)).collect();
    rows.push(line("line", &[("doc", "x"), ("no", "1")], &number(4), false));
    rows.push(line("level", &[], &number(3), false));
    publish(&a, &da, &rows);
    // Nobody asked a figure at home: no list of one brings a row into the bundle.
    import(&b, &whole(&a, da.path(), 22), &a.key_id());
    assert_eq!(figures(&b), ["210", "4", "6"]);
}

#[test]
fn a_withdrawal_without_a_tx_is_in_the_bundle() {
    let dir = TempDir::new("exp-gone");
    let a = laptop(&dir);
    publish(&a, &dir, &[amount("a", 10, true), amount("b", 5, false), amount("c", 7, false)]);
    publish(&a, &dir, &[line("amount", &[("id", "a")], GONE, false), line("amount", &[("id", "b")], GONE, false)]);
    assert_eq!(figure(&a, "total"), "7");
    whole(&a, dir.path(), 5);
}

/// The other home, which has the rows, must learn that they are withdrawn. With a `tx` too this fails in 0.7.2: `import` refuses the
/// receipt of a withdrawal (`E_SCHEMA`: no `type`) and the other home keeps the old total.
#[test]
fn a_withdrawal_reaches_the_other_home() {
    for timed in [true, false] {
        let (da, db) = (TempDir::new("exp-gone-a"), TempDir::new("exp-gone-b"));
        let (a, b) = (laptop(&da), other(&db));
        publish(&a, &da, &[amount("a", 10, timed), amount("b", 5, timed)]);
        import(&b, &a.export().unwrap(), &a.key_id());
        assert_eq!(figure(&b, "total"), "15", "with a tx: {timed}");
        publish(&a, &da, &[line("amount", &[("id", "b")], GONE, timed)]);
        assert_eq!(figure(&a, "total"), "10", "with a tx: {timed}");
        import(&b, &a.export().unwrap(), &a.key_id());
        assert_eq!(figure(&b, "total"), "10", "with a tx: {timed}: the row is withdrawn at home");
    }
}

#[test]
fn what_is_published_names_the_rows_without_a_tx_in_the_order_of_the_file() {
    let dir = TempDir::new("exp-names");
    let a = laptop(&dir);
    let p = publish(
        &a,
        &dir,
        &[
            amount("b", 5, false),
            amount("a", 10, true),
            line("line", &[("doc", "x"), ("no", "1")], &number(4), false),
            line("level", &[], &number(3), false),
        ],
    );
    let calls: Vec<&str> = p.cells.iter().map(|c| c.call.as_str()).collect();
    let want = [
        r#"laptop.invalid/amount(id: "b")"#,
        r#"laptop.invalid/amount(id: "a")"#,
        r#"laptop.invalid/line(doc: "x", no: "1")"#,
        "laptop.invalid/level()",
    ];
    assert_eq!(calls, want);
    assert_eq!(p.cells[0].uri, "cell://laptop.invalid/amount?id=b");
    let hashes: BTreeSet<String> = p.cells.iter().map(|c| c.receipt_hash.clone()).collect();
    let stored: BTreeSet<String> = recorded(dir.path()).into_iter().map(|(_, _, r)| r).collect();
    assert_eq!(hashes, stored, "each with the receipt it was recorded by");
    // A correction and a withdrawal name their own receipts, not the ones before.
    let q = publish(&a, &dir, &[amount("b", 6, false), line("amount", &[("id", "a")], GONE, false)]);
    let calls: Vec<&str> = q.cells.iter().map(|c| c.call.as_str()).collect();
    assert_eq!(calls, want[..2]);
    assert!(q.cells.iter().all(|c| !hashes.contains(&c.receipt_hash)), "{:?}", q.cells);
}

#[test]
fn the_same_through_the_agents_tool() {
    let (da, db) = (TempDir::new("exp-mcp-a"), TempDir::new("exp-mcp-b"));
    let (a, b) = (Arc::new(laptop(&da)), other(&db));
    let srv = McpServer::new(a.clone());
    let lines = [amount("a", 10, false), amount("b", 5, true), line("level", &[], &number(3), false)];
    let v = tools::tool(&srv, "publish", &format!(r#"{{"lines": [{}]}}"#, lines.join(", ")));
    assert!(!tools::is_error(&v), "{}", tools::jcs(&v));
    let calls: Vec<String> = tools::arr(tools::structured(&v), "published").iter().map(|x| s(x, "call")).collect();
    assert_eq!(
        calls,
        [r#"laptop.invalid/amount(id: "a")"#, r#"laptop.invalid/amount(id: "b")"#, "laptop.invalid/level()"]
    );
    import(&b, &whole(&a, da.path(), 3), &a.key_id());
    assert_eq!([figure(&b, "total"), figure(&b, "twice")], ["15", "6"]);
}

/// `import-table --publish` and `import-file` write a `tx` in each line; the file of `import-table --out` has none, and leaves the time
/// to `publish`.
#[test]
fn the_rows_of_a_table_and_a_file_are_exported_by_every_way_in() {
    let dir = TempDir::new("exp-table");
    let mut flags = table_import::trial_flags_now("local/f");
    let at = flags.iter().position(|a| a == "--relayed-from").unwrap();
    flags.drain(at..at + 5);
    flags.push("--own".into());
    let csv = table_import::path_str(&table_import::data("co2.csv"));
    let rows = table_import::ROWS.len();
    for way in ["out", "publish"] {
        std::fs::create_dir_all(dir.path().join(way)).unwrap();
        let home = files_host::publisher_home(&dir.path().join(way));
        let ok = |(code, out, err): (i32, String, String)| assert_eq!(code, 0, "{way}: {out}\n{err}");
        if way == "out" {
            let file = dir.path().join("table.jsonl");
            ok(table_import::import(&home, &csv, &table_import::with_out(&flags, &file)));
            ok(files_host::dm(&home, &["publish", &file.to_string_lossy()]));
        } else {
            let mut flags = flags.clone();
            flags.push("--publish".into());
            ok(table_import::import(&home, &csv, &flags));
        }
        let file = dir.path().join("note.txt");
        std::fs::write(&file, "A note.\n").unwrap();
        let path = file.to_string_lossy().into_owned();
        let args = [
            "import-file",
            path.as_str(),
            "--function",
            "local/note",
            "--key",
            "no=1",
            "--media",
            "text/plain",
            "--own",
            "--licence",
            "CC0-1.0",
            "--summary",
            "A test file.",
        ];
        ok(files_host::dm(&home, &args));
        let mut c = Config::in_dir(&home).unwrap();
        c.offline = true;
        whole(&Resolver::open(c).unwrap(), &home, rows + 1);
    }
}

// ---- (b) homes of 0.7.2 --------------------------------------------------------------------------------------------------------

/// A copy of the home `name` that the released 0.7.2 made.
fn made_by_072(name: &str) -> TempDir {
    let dir = TempDir::new(&format!("exp-072-{name}"));
    for f in ["store.sqlite", "index.sqlite", "config.json", "aliases.json", "machine.key"] {
        let to = dir.path().join(f);
        std::fs::copy(data(&format!("home-072-rows/{name}/{f}")), &to).unwrap();
        let mode = if f == "machine.key" { 0o600 } else { 0o644 };
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    dir
}

fn cells_of_the_index(dir: &Path) -> i64 {
    let c = rusqlite::Connection::open(dir.join("index.sqlite")).unwrap();
    c.query_row("SELECT count(*) FROM cells", [], |r| r.get(0)).unwrap()
}

#[test]
fn a_home_of_0_7_2_exports_the_rows_that_0_7_2_left_out() {
    let (da, db) = (made_by_072("no-tx"), TempDir::new("exp-072-b"));
    assert_eq!(cells_of_the_index(da.path()), 3, "0.7.2 entered three of the eight cells in the index");
    // The home's own configuration says its host.
    let (a, b) = (other(&da), other(&db));
    let bundle = a.export().unwrap();
    assert_eq!(figures(&a), ["25", "12", "6"], "at home");
    b.import(&bundle, &[a.key_id()]).unwrap();
    assert_eq!(figures(&b), ["25", "12", "6"], "in the other home, which had no row before");
    // The home goes on under this program.
    publish(&a, &da, &[amount("b", 7, false), amount("h", 50, false)]);
    assert_eq!(figure(&a, "total"), "76");
    b.import(&a.export().unwrap(), &[a.key_id()]).unwrap();
    assert_eq!(figures(&b), ["76", "12", "6"], "after the second import");
}

/// Every version of every row that has a value, the corrected ones too. A known limit: `d`, which 0.7.2 recorded and then withdrew,
/// neither with a `tx`, is in no index and in no list of the store, so it may be left out: no total is affected, but as of between the
/// two it had a value, and the other home does not know that.
#[test]
fn a_home_of_0_7_2_exports_every_version_of_every_row_that_has_a_value() {
    let (da, db) = (made_by_072("no-tx"), TempDir::new("exp-072-versions-b"));
    let (a, b) = (other(&da), other(&db));
    let bundle = a.export().unwrap();
    let (has, want) = (versions(&bundle), recorded(da.path()));
    assert_eq!(want.len(), 11, "the versions of the store");
    assert!(has.is_subset(&want), "nothing that is not recorded");
    let c = rusqlite::Connection::open(da.path().join("store.sqlite")).unwrap();
    // A withdrawal's receipt has no value type.
    let withdrawn = |cell: &str| -> bool {
        let sql = "SELECT r.value_type = '' FROM versions v JOIN receipts r ON r.hash = v.receipt_hash
                   WHERE v.cell_id = ?1 ORDER BY v.tx DESC LIMIT 1";
        c.query_row(sql, [cell], |r| r.get(0)).unwrap()
    };
    let missing: Vec<_> = want.difference(&has).filter(|(cell, _, _)| !withdrawn(cell)).collect();
    assert!(missing.is_empty(), "rows that have a value are left out: {missing:?}");
    import(&b, &bundle, &a.key_id());
    assert_eq!(figures(&b), ["25", "12", "6"]);
}

/// Rows under a definition that the name had before, which the index does not know (its rows are taken out, as 0.7.2 left them).
#[test]
fn rows_under_an_earlier_definition_of_a_name_are_exported() {
    let dir = TempDir::new("exp-redefined");
    let a = laptop(&dir);
    publish(&a, &dir, &[amount("a", 10, false), amount("b", 5, false)]);
    let kg = r#"{"args": {"id": {"type": "string", "valid": false}}, "order": ["id"], "returns": {"type": "number", "unit": "kg"}}"#;
    a.define_stored("laptop.invalid/amount", &json::parse(kg.as_bytes()).unwrap()).unwrap();
    publish(&a, &dir, &[amount("a", 11, false)]);
    let c = rusqlite::Connection::open(dir.path().join("index.sqlite")).unwrap();
    c.execute("DELETE FROM cells", []).unwrap();
    whole(&a, dir.path(), 3);
}

// ---- (c) what must not change -----------------------------------------------------------------------------------------------------

#[test]
fn the_bundle_of_a_home_whose_rows_all_have_a_tx_is_the_one_0_7_2_made() {
    let dir = made_by_072("tx");
    let kept = std::fs::read(data("home-072-rows/tx/bundle.json")).unwrap();
    let at = s(&json::parse(&kept).unwrap(), "exported_at");
    let mut c = Config::in_dir(dir.path()).unwrap();
    c.offline = true;
    let now = Resolver::open_with_clock(c, ManualClock::new(&at)).unwrap().export().unwrap();
    assert!(now == kept, "not the same bytes:\n{}\n{}", String::from_utf8_lossy(&now), String::from_utf8_lossy(&kept));
}

/// The functions of the cells a bundle has versions of, and their arguments.
fn cells(bundle: &[u8]) -> BTreeSet<String> {
    let v = json::parse(bundle).unwrap();
    let versions: BTreeSet<String> = versions(bundle).into_iter().map(|(_, _, r)| r).collect();
    list(&v, "receipts")
        .iter()
        .map(|t| Receipt::from_json(t.as_str().unwrap().as_bytes()).unwrap())
        .filter(|r| versions.contains(r.hash()))
        .map(|r| {
            format!(
                "{} {}",
                r.cell().function_name(),
                if r.cell().ns.starts_with(HOST) { quote(&r) } else { "own".into() }
            )
        })
        .collect()
}

fn quote(r: &Receipt) -> String {
    r.cell().args["quote"].scalar().unwrap().lexical().to_string()
}

#[test]
fn a_row_of_another_host_is_exported_when_the_index_has_it_and_only_then() {
    let (up, dir) = (upstream(), TempDir::new("exp-hosts"));
    let r = resolver(&dir, &up);
    let sig =
        format!(r#"{{"args": {{"id": {{"type": "string", "valid": false}}}}, "order": ["id"], "returns": {NUMBER}}}"#);
    r.define_stored("local/amount", &json::parse(sig.as_bytes()).unwrap()).unwrap();
    let own = amount("a", 10, false).replace("laptop.invalid/", "local/");
    r.publish(&jsonl(&dir, "own.jsonl", &[&own])).unwrap();
    for request in [USD, GBP] {
        assert_eq!(r.get(request).unwrap().status, 200, "{request}");
    }
    let rate = "mesh-test.datumesh.com/ecb/fx_rate";
    let [usd, gbp] = ["USD", "GBP"].map(|q| format!("{rate} {q}"));
    let mine = "local.invalid/amount own".to_string();
    assert_eq!(cells(&r.export().unwrap()), BTreeSet::from([mine.clone(), usd.clone(), gbp]));
    drop(r);
    // A cell of the other host that the store has and the index does not: not this home's to hand on, as before.
    let c = rusqlite::Connection::open(dir.path().join("index.sqlite")).unwrap();
    assert_eq!(c.execute("DELETE FROM cells WHERE rest LIKE '%GBP%'", []).unwrap(), 1);
    drop(c);
    assert_eq!(cells(&resolver(&dir, &up).export().unwrap()), BTreeSet::from([mine, usd]));
}
