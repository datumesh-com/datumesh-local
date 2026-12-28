//! A fault of the released program (0.7.0 to 0.7.2): `datumesh publish --to-folder` run a second time leaves old
//! figures in the folder. Two worlds were tried with the released program:
//!
//! (a) `total(g) = sum(amount(g: g, id: *))`; the first publish has ONE row (g = a, id = 1, 10), total 10; the second
//!     adds (g = a, id = 9, 5): the total stayed 10, 15 is right. With two rows first it worked.
//! (b) `total(g)` over an extent [a, b], `all() = sum(total(g: *))`: the first publish has two rows of 10 each for a and
//!     b (all = 40); the second adds 5 to a: total a became 25, `all` stayed 40, 45 is right.
//!
//! Every test below compares the NEWEST receipt of every computed cell in the folder (by `tx`, `asof`, `issued`) with a
//! value the test works out itself from the rows it has published, and runs `check-folder`. A publish with nothing
//! changed (the same cell lines again) must write nothing. Written without compiling or running anywhere.
//!
//! Chosen here (told in the report): a group with no row may have no computed receipt, or one of value 0 (nothing
//! else); the second and later publishes carry cell lines only, as the Python forms do.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use datumesh_core::Cell;
use files_host::*;

const AMOUNT: &str = "example.org/amount";
const AMOUNT3: &str = "example.org/amount3";
const TOTAL: &str = "example.org/total";
const ALL: &str = "example.org/all";
const TOP: &str = "example.org/top";
const TOTAL2: &str = "example.org/total2";
const BY_G: &str = "example.org/by_g";

const TOTAL_SRC: &str = "sum(example.org/amount(g: g, id: *))";
const ALL_SRC: &str = "sum(example.org/total(g: *))";
const TOP_SRC: &str = "example.org/all() * 2";
/// The same totals under another source: a function bound again under the same name.
const TOTAL_SRC_AGAIN: &str = "sum(example.org/amount(g: g, id: *)) * 1";
/// The rebind's start: after the first binding (`BOUND`), before the first run that follows it and before the clock.
const REBOUND: &str = "2026-10-31T00:00:00.000000Z";

// ---------------------------------------------------------------------------------------------------------------------
// Lines

/// A signature: every argument a string (open), some with an extent; the result a number.
fn sig(args: &[(&str, Option<&[&str]>)]) -> String {
    let body: Vec<String> = args
        .iter()
        .map(|(n, ext)| {
            let extent = match ext {
                Some(e) => format!(r#", "extent": [{}]"#, e.iter().map(|x| q(x)).collect::<Vec<_>>().join(", ")),
                None => String::new(),
            };
            format!(r#"{}: {{"type": "string", "valid": false{extent}}}"#, q(n))
        })
        .collect();
    let order: Vec<String> = args.iter().map(|(n, _)| q(n)).collect();
    format!(
        r#"{{"args": {{{}}}, "order": [{}], "returns": {{"type": "number", "unit": "1"}}}}"#,
        body.join(", "),
        order.join(", ")
    )
}

/// The typed arguments of a cell (names in ascending order).
fn args_json(pairs: &[(&str, &str)]) -> String {
    let body: Vec<String> =
        pairs.iter().map(|(n, v)| format!(r#"{}: {{"type": "string", "value": {}}}"#, q(n), q(v))).collect();
    format!("{{{}}}", body.join(", "))
}

fn formula_at(bound: &str, name: &str, source: &str, sg: &str) -> String {
    format!(r#"{{"bound": "{bound}", "formula": {}, "signature": {sg}, "source": {}}}"#, q(name), q(source))
}

fn formula_line(name: &str, source: &str, sg: &str) -> String {
    formula_at(BOUND, name, source, sg)
}

fn amount(g: &str, id: &str, v: i64, tx: &str) -> String {
    cell_line(AMOUNT, &args_json(&[("g", g), ("id", id)]), &number(&v.to_string()), tx, tx)
}

/// The tx of publish `k`: the first at the first day, the later ones a day each from 1 November.
fn tx(k: usize) -> String {
    if k == 0 {
        first_tx(&day(0))
    } else {
        assert!(k < 28);
        format!("2026-11-{k:02}T10:00:00.000000Z")
    }
}

/// The first publish: the stored function, `cells`, then `layers` computed functions (1 = total, 2 = + all, 3 = + top).
fn first(cells: &[String], extent: Option<&[&str]>, layers: usize) -> Vec<String> {
    let mut lines = vec![function_line(AMOUNT, &sig(&[("g", None), ("id", None)]))];
    lines.extend(cells.iter().cloned());
    lines.push(formula_line(TOTAL, TOTAL_SRC, &sig(&[("g", extent)])));
    if layers >= 2 {
        lines.push(formula_line(ALL, ALL_SRC, &sig(&[])));
    }
    if layers >= 3 {
        lines.push(formula_line(TOP, TOP_SRC, &sig(&[])));
    }
    lines
}

// ---------------------------------------------------------------------------------------------------------------------
// The folder, and what it must say

struct W {
    dir: TempDir,
    home: PathBuf,
    key: PathBuf,
    folder: PathBuf,
    n: usize,
}

impl W {
    fn new(what: &str) -> W {
        let dir = TempDir::new(what);
        let home = publisher_home(dir.path());
        let key = dir.path().join("example.org.key");
        write_fixed_key(&key);
        let folder = dir.path().join("site");
        W { dir, home, key, folder, n: 0 }
    }

    fn publish(&mut self, lines: &[String]) -> Value {
        self.n += 1;
        let file = write_lines(self.dir.path(), &format!("run{}.jsonl", self.n), lines);
        let (code, out, err) = publish_to_folder(&self.home, &self.folder, Some(&self.key), &[&file]);
        assert_eq!(code, 0, "publish {}\nstdout: {out}\nstderr: {err}", self.n);
        report(&out)
    }

    fn check_ok(&self, what: &str) {
        let home = self.dir.path().join("checker-home");
        datumesh_local::Config::in_dir(&home).unwrap();
        let (code, out, err) = dm(&home, &["check-folder", &self.folder.to_string_lossy()]);
        assert_eq!(code, 0, "{what}: check-folder finds nothing wrong\nstdout: {out}\nstderr: {err}");
    }

    /// The same cell lines twice more: nothing is added or changed, and no file of the folder differs.
    fn settle(&mut self, cells: &[String], what: &str) {
        let before = snapshot(&self.folder);
        for round in 1..=2 {
            let rep = self.publish(cells);
            assert!(
                strings(&rep, "added").is_empty() && strings(&rep, "changed").is_empty(),
                "{what}: run {round} with nothing changed reports {}",
                jcs(&rep)
            );
            let after = snapshot(&self.folder);
            assert_eq!(diff(&before, &after), Vec::<String>::new(), "{what}: run {round} with nothing changed writes");
        }
    }
}

fn diff(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut out: Vec<String> = a.keys().chain(b.keys()).filter(|k| a.get(*k) != b.get(*k)).cloned().collect();
    out.sort();
    out.dedup();
    out
}

/// Every receipt of the folder: (path, parsed receipt).
fn receipts(folder: &Path) -> BTreeMap<String, Value> {
    snapshot(folder)
        .into_iter()
        .filter(|(p, _)| p.starts_with("receipts/"))
        .map(|(p, b)| (p, json::parse(&b).unwrap()))
        .collect()
}

fn cell_id(r: &Value) -> String {
    Cell::from_value(r.get("cell").unwrap()).unwrap().id()
}

/// The newest receipt (by `tx`, `asof`, `issued`) of every cell of function `name`: its value by the cell's argument
/// values joined with `,` (the empty text for a function with no argument).
fn newest(folder: &Path, name: &str) -> BTreeMap<String, String> {
    let (ns, f) = name.rsplit_once('/').unwrap();
    let mut best: BTreeMap<String, ((String, String, String), String)> = BTreeMap::new();
    for (_, r) in receipts(folder) {
        let cell = r.get("cell").unwrap();
        if cell.get("ns").and_then(Value::as_str) != Some(ns) || cell.get("fn").and_then(Value::as_str) != Some(f) {
            continue;
        }
        let key = cell
            .get("args")
            .unwrap()
            .as_object()
            .unwrap()
            .iter()
            .map(|(_, v)| st(v, "value"))
            .collect::<Vec<_>>()
            .join(",");
        let order = (st(&r, "tx"), st(&r, "asof"), st(&r, "issued"));
        let value = st(&r, "value");
        match best.get(&key) {
            Some((o, _)) if *o >= order => {}
            _ => {
                best.insert(key, (order, value));
            }
        }
    }
    best.into_iter().map(|(k, (_, v))| (k, v)).collect()
}

/// The newest figure of every cell of `name` is the one worked out; a cell of the folder that the test has no figure for
/// (a group with no row) is allowed only with the value 0.
fn expect(folder: &Path, name: &str, want: &BTreeMap<String, i64>, what: &str) {
    let got = newest(folder, name);
    for (k, v) in want {
        let w = v.to_string();
        assert_eq!(got.get(k), Some(&w), "{what}: the newest {name}({k}) in the folder (all: {got:?})");
    }
    for (k, v) in &got {
        if !want.contains_key(k) {
            assert_eq!(v, "0", "{what}: {name}({k}) is held for a list with no row (all: {got:?})");
        }
    }
}

#[derive(Default, Clone)]
struct Rows {
    v: BTreeMap<(String, String), i64>,
}

impl Rows {
    fn put(&mut self, g: &str, id: &str, v: i64) {
        self.v.insert((g.to_string(), id.to_string()), v);
    }

    fn totals(&self) -> BTreeMap<String, i64> {
        let mut t = BTreeMap::new();
        for ((g, _), v) in &self.v {
            *t.entry(g.clone()).or_insert(0) += v;
        }
        t
    }

    fn grand(&self) -> i64 {
        self.v.values().sum()
    }
}

fn expect_all(folder: &Path, rows: &Rows, layers: usize, what: &str) {
    expect(folder, TOTAL, &rows.totals(), what);
    if layers >= 2 {
        let m = BTreeMap::from([(String::new(), rows.grand())]);
        expect(folder, ALL, &m, what);
    }
    if layers >= 3 {
        let m = BTreeMap::from([(String::new(), rows.grand() * 2)]);
        expect(folder, TOP, &m, what);
    }
}

/// Publishes `steps` one after the other (publish `k` at `tx(k)`; a row already there is corrected), and after each:
/// the newest figures are the worked-out ones, `check-folder` is quiet, and the same cell lines again write nothing.
fn walk(label: &str, extent: Option<&[&str]>, layers: usize, steps: &[&[(&str, &str, i64)]]) {
    let mut w = W::new(label);
    let mut rows = Rows::default();
    for (k, step) in steps.iter().enumerate() {
        let cells: Vec<String> = step.iter().map(|(g, id, v)| amount(g, id, *v, &tx(k))).collect();
        for (g, id, v) in step.iter() {
            rows.put(g, id, *v);
        }
        if k == 0 {
            w.publish(&first(&cells, extent, layers));
        } else {
            w.publish(&cells);
        }
        let what = format!("{label}, publish {k}");
        expect_all(&w.folder, &rows, layers, &what);
        w.check_ok(&what);
        w.settle(&cells, &what);
        expect_all(&w.folder, &rows, layers, &format!("{what}, after the runs with nothing changed"));
    }
}

const AB: Option<&[&str]> = Some(&["a", "b"]);

// ---------------------------------------------------------------------------------------------------------------------
// The two worlds of the fault

#[test]
fn a_second_row_after_two_rows_first_is_summed() {
    walk("old-totals-control", None, 1, &[&[("a", "1", 10), ("a", "2", 10)], &[("a", "9", 5)]]);
}

#[test]
fn a_second_row_after_one_row_first_is_summed() {
    // (a): total 10, then 15.
    walk("old-totals-a", None, 1, &[&[("a", "1", 10)], &[("a", "9", 5)]]);
}

#[test]
fn a_total_and_a_grand_total_over_an_extent_follow_a_second_publish() {
    // (b): all = 40, then total a = 25 and all = 45.
    walk("old-totals-b", AB, 2, &[&[("a", "1", 10), ("a", "2", 10), ("b", "1", 10), ("b", "2", 10)], &[("a", "9", 5)]]);
}

#[test]
fn a_third_layer_above_the_grand_total_follows_a_second_publish() {
    walk(
        "old-totals-three-layers",
        AB,
        3,
        &[&[("a", "1", 10), ("a", "2", 10), ("b", "1", 10), ("b", "2", 10)], &[("a", "9", 5)], &[("b", "9", 1)]],
    );
}

#[test]
fn a_third_layer_after_one_row_in_each_group_follows_a_second_publish() {
    walk("old-totals-three-layers-one-each", AB, 3, &[&[("a", "1", 10), ("b", "1", 10)], &[("a", "9", 5)]]);
}

#[test]
fn a_corrected_amount_below_a_list_of_computed_figures_changes_every_figure_above_it() {
    walk(
        "old-totals-corrected",
        AB,
        3,
        &[
            &[("a", "1", 10), ("a", "2", 20), ("b", "1", 7)],
            &[("a", "1", 12)],
            &[("b", "1", 9), ("a", "3", 1)],
            &[("a", "1", 2), ("a", "2", 3)],
        ],
    );
}

#[test]
fn a_list_that_was_empty_gets_its_first_row() {
    // b has no row in the first publish.
    walk("old-totals-empty-list", AB, 3, &[&[("a", "1", 10), ("a", "2", 20)], &[("b", "1", 5)], &[("b", "2", 6)]]);
}

#[test]
fn a_list_with_exactly_one_member_is_summed_corrected_and_left_alone() {
    walk("old-totals-one-member", Some(&["a"]), 3, &[&[("a", "1", 10)]]);
    walk("old-totals-one-member-corrected", Some(&["a"]), 3, &[&[("a", "1", 10)], &[("a", "1", 11)]]);
}

// ---------------------------------------------------------------------------------------------------------------------
// A function with two open arguments whose rows share one of them

#[test]
fn a_function_with_two_open_arguments_whose_rows_share_one_follows_a_second_publish() {
    const G: Option<&[&str]> = Some(&["a", "b"]);
    const H: Option<&[&str]> = Some(&["x", "y"]);
    let cell3 = |g: &str, h: &str, id: &str, v: i64, at: &str| {
        cell_line(AMOUNT3, &args_json(&[("g", g), ("h", h), ("id", id)]), &number(&v.to_string()), at, at)
    };
    // Each step: (g, h, id, value).
    let steps: [&[(&str, &str, &str, i64)]; 3] = [
        &[("a", "x", "1", 10), ("a", "y", "1", 20), ("b", "x", "1", 3)],
        &[("a", "x", "2", 5)],
        &[("a", "y", "1", 21), ("b", "y", "1", 4)],
    ];
    let mut w = W::new("old-totals-two-open");
    let mut rows: BTreeMap<(String, String, String), i64> = BTreeMap::new();
    for (k, step) in steps.iter().enumerate() {
        let cells: Vec<String> = step.iter().map(|(g, h, id, v)| cell3(*g, *h, *id, *v, &tx(k))).collect();
        for (g, h, id, v) in step.iter() {
            rows.insert((g.to_string(), h.to_string(), id.to_string()), *v);
        }
        if k == 0 {
            let mut lines = vec![function_line(AMOUNT3, &sig(&[("g", None), ("h", None), ("id", None)]))];
            lines.extend(cells.iter().cloned());
            lines.push(formula_line(
                TOTAL2,
                "sum(example.org/amount3(g: g, h: h, id: *))",
                &sig(&[("g", G), ("h", H)]),
            ));
            lines.push(formula_line(BY_G, "sum(example.org/total2(g: g, h: *))", &sig(&[("g", G)])));
            w.publish(&lines);
        } else {
            w.publish(&cells);
        }
        let mut t2: BTreeMap<String, i64> = BTreeMap::new();
        let mut by_g: BTreeMap<String, i64> = BTreeMap::new();
        for ((g, h, _), v) in &rows {
            *t2.entry(format!("{g},{h}")).or_insert(0) += v;
            *by_g.entry(g.clone()).or_insert(0) += v;
        }
        let what = format!("two open arguments, publish {k}");
        expect(&w.folder, TOTAL2, &t2, &what);
        expect(&w.folder, BY_G, &by_g, &what);
        w.check_ok(&what);
        w.settle(&cells, &what);
        expect(&w.folder, TOTAL2, &t2, &what);
        expect(&w.folder, BY_G, &by_g, &what);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The recorded function bound again to another function under the same name, with new rows

#[test]
fn after_a_function_is_bound_again_under_the_same_name_the_figures_follow_new_rows_and_nothing_changed_writes_nothing()
{
    let mut w = W::new("old-totals-rebind");
    let mut rows = Rows::default();
    let c0 = vec![amount("a", "1", 10, &tx(0)), amount("b", "1", 10, &tx(0))];
    for (g, id, v) in [("a", "1", 10), ("b", "1", 10)] {
        rows.put(g, id, v);
    }
    w.publish(&first(&c0, AB, 2));
    expect_all(&w.folder, &rows, 2, "first");
    // A second row (the fault's case), still the first function.
    let c1 = vec![amount("a", "9", 5, &tx(1))];
    rows.put("a", "9", 5);
    w.publish(&c1);
    expect_all(&w.folder, &rows, 2, "second");
    w.settle(&c1, "before the rebind");
    // The rebind: `total` is another function now (another source: another descriptor), and there are new rows.
    let c2 = vec![amount("a", "10", 7, &tx(2)), amount("b", "2", 1, &tx(2))];
    rows.put("a", "10", 7);
    rows.put("b", "2", 1);
    let mut lines = vec![formula_at(REBOUND, TOTAL, TOTAL_SRC_AGAIN, &sig(&[("g", AB)]))];
    lines.extend(c2.iter().cloned());
    w.publish(&lines);
    expect_all(&w.folder, &rows, 2, "after the rebind");
    w.check_ok("after the rebind");
    w.settle(&c2, "after the rebind");
    expect_all(&w.folder, &rows, 2, "after the rebind and the runs with nothing changed");
    // And a row after that.
    let c3 = vec![amount("a", "11", 100, &tx(3))];
    rows.put("a", "11", 100);
    w.publish(&c3);
    expect_all(&w.folder, &rows, 2, "a row after the rebind");
    w.check_ok("a row after the rebind");
}

// ---------------------------------------------------------------------------------------------------------------------
// A small random walk

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// 12 publishes into 3 groups (some starting with none or one row): each adds rows and corrects rows; after every
/// publish every total, the grand total and the figure above it are the test's own sums, and `check-folder` is quiet.
fn random_walk(seed: u64) {
    const GROUPS: [&str; 3] = ["a", "b", "c"];
    let ext: Option<&[&str]> = Some(&GROUPS);
    let mut rng = Rng(seed);
    let mut w = W::new(&format!("old-totals-walk-{seed}"));
    let mut rows = Rows::default();
    let mut next_id = 1usize;
    for k in 0..12 {
        let mut cells: Vec<String> = Vec::new();
        let mut touched: BTreeSet<(String, String)> = BTreeSet::new();
        if k == 0 {
            // Each group starts with none, one or two rows (at least one row in all).
            for g in GROUPS {
                for _ in 0..rng.below(3) {
                    let id = next_id.to_string();
                    next_id += 1;
                    let v = 1 + rng.below(50) as i64;
                    rows.put(g, &id, v);
                    cells.push(amount(g, &id, v, &tx(0)));
                }
            }
            if cells.is_empty() {
                rows.put("a", "1", 5);
                next_id = 2;
                cells.push(amount("a", "1", 5, &tx(0)));
            }
        } else {
            for _ in 0..1 + rng.below(3) {
                let keys: Vec<(String, String)> = rows.v.keys().cloned().collect();
                if !keys.is_empty() && rng.below(2) == 0 {
                    let (g, id) = keys[rng.below(keys.len())].clone();
                    if touched.contains(&(g.clone(), id.clone())) {
                        continue;
                    }
                    let v = rows.v[&(g.clone(), id.clone())] + 1 + rng.below(9) as i64;
                    rows.put(&g, &id, v);
                    cells.push(amount(&g, &id, v, &tx(k)));
                    touched.insert((g, id));
                } else {
                    let g = GROUPS[rng.below(3)];
                    let id = next_id.to_string();
                    next_id += 1;
                    let v = 1 + rng.below(50) as i64;
                    rows.put(g, &id, v);
                    cells.push(amount(g, &id, v, &tx(k)));
                    touched.insert((g.to_string(), id));
                }
            }
            if cells.is_empty() {
                let id = next_id.to_string();
                next_id += 1;
                rows.put("b", &id, 3);
                cells.push(amount("b", &id, 3, &tx(k)));
            }
        }
        if k == 0 {
            w.publish(&first(&cells, ext, 3));
        } else {
            w.publish(&cells);
        }
        let what = format!("seed {seed}, publish {k}");
        expect_all(&w.folder, &rows, 3, &what);
        w.check_ok(&what);
        if k == 11 {
            w.settle(&cells, &what);
            expect_all(&w.folder, &rows, 3, &format!("{what}, after the runs with nothing changed"));
        }
    }
}

#[test]
fn a_random_walk_of_twelve_publishes_seed_one() {
    random_walk(0x9E37_79B9_7F4A_7C15);
}

#[test]
fn a_random_walk_of_twelve_publishes_seed_two() {
    random_walk(0xD1B5_4A32_D192_ED03);
}

#[test]
fn a_random_walk_of_twelve_publishes_seed_three() {
    random_walk(0x2545_F491_4F6C_DD1D);
}

// ---------------------------------------------------------------------------------------------------------------------
// A folder left wrong by the released program comes right at the next publish

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        let t = to.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &t);
        } else {
            std::fs::copy(&p, &t).unwrap();
        }
    }
}

fn write_folder(dir: &Path, files: &BTreeMap<String, Vec<u8>>) {
    for (rel, bytes) in files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
}

/// The files of the computed function `total` in a folder: its receipts, the versions files of its cells, its
/// members file and its binding.
fn computed_paths(files: &BTreeMap<String, Vec<u8>>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (p, b) in files {
        if p.starts_with("receipts/") {
            let r = json::parse(b).unwrap();
            if r.get("cell").unwrap().get("fn").and_then(Value::as_str) == Some("total") {
                out.insert(p.clone());
                out.insert(format!("versions/{}.json", cell_id(&r)));
            }
        }
    }
    out.insert(format!("members/{TOTAL}.json"));
    out.insert(format!("bindings/{TOTAL}.json"));
    out
}

/// The state the released program left (built without it): the first publish's folder (one row), a COPY of it with the
/// second row published into it, and then in the copy's place a folder with the second publish's stored cells and the
/// first publish's computed receipts, versions files, members file, binding and manifests for `total`. The next
/// publish, with `next` rows more, must make the newest total right.
fn repair(label: &str, next: &[(&str, i64)]) {
    let mut w = W::new(label);
    let mut rows = Rows::default();
    rows.put("a", "1", 10);
    let c1 = vec![amount("a", "1", 10, &tx(0))];
    w.publish(&first(&c1, None, 1));
    let a_files = snapshot(&w.folder);
    let folder_b = w.dir.path().join("site-b");
    copy_dir(&w.folder, &folder_b);
    w.folder = folder_b.clone();
    let c2 = vec![amount("a", "9", 5, &tx(1))];
    rows.put("a", "9", 5);
    w.publish(&c2);
    expect_all(&w.folder, &rows, 1, "the second publish into the copy");
    let b_files = snapshot(&folder_b);

    let a_comp = computed_paths(&a_files);
    let b_comp = computed_paths(&b_files);
    let mut wrong: BTreeMap<String, Vec<u8>> =
        b_files.iter().filter(|(p, _)| !b_comp.contains(*p)).map(|(p, b)| (p.clone(), b.clone())).collect();
    for p in &a_comp {
        if let Some(b) = a_files.get(p) {
            wrong.insert(p.clone(), b.clone());
        }
    }
    for (p, b) in &a_files {
        if p.starts_with("manifest/") {
            wrong.insert(p.clone(), b.clone());
        }
    }
    std::fs::remove_dir_all(&folder_b).unwrap();
    write_folder(&folder_b, &wrong);
    // The premise: the stored cells are the second publish's, the newest total is the first publish's.
    assert_eq!(newest(&folder_b, AMOUNT).get("a,9"), Some(&"5".to_string()), "the second row is stored");
    assert_eq!(newest(&folder_b, TOTAL).get("a"), Some(&"10".to_string()), "the total is the old one");

    let mut cells = c2.clone();
    for (i, (id, v)) in next.iter().enumerate() {
        cells.push(amount("a", id, *v, &tx(2 + i)));
        rows.put("a", id, *v);
    }
    w.publish(&cells);
    expect_all(&w.folder, &rows, 1, "after the next publish");
    w.check_ok("after the next publish");
    let more: Vec<String> = cells.clone();
    w.settle(&more, "after the repair");
}

#[test]
fn a_folder_left_with_an_old_total_comes_right_at_the_next_publish_that_repeats_the_second_row() {
    repair("old-totals-repair-repeat", &[]);
}

#[test]
fn a_folder_left_with_an_old_total_comes_right_at_the_next_publish_that_adds_a_row() {
    repair("old-totals-repair-add", &[("10", 1)]);
}
