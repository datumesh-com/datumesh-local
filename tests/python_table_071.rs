//! datumesh-local 0.7.1, item 3 (the test writer's): a Python function runs once for a table, and its memory does not
//! grow a row. Measured on the 0.7.0 release build: `datumesh run local/value` over 200 positions (a script reading
//! three slices and returning one row a position) took 182 s and 327M fuel, about 1.6M a row, even for a script that
//! only reads the slices and returns a constant; a job reading nothing costs 1.1M once. The script ran once a row:
//! after the first run each other row was asked "now" while the table's entry was tied to the time its slices were
//! read, so the reuse check failed. Peak memory grew about 16 MB a row.
//!
//! Gated as `python_p1.rs` is: the feature `python`, and the sandbox component by `DATUMESH_TEST_PY_COMPONENT`
//! (a test skips with a printed note when it is unset). Not `#[ignore]d`, as the other Python tests are not.
//!
//! The counters. (1) The fuel of `run` (`run <name>: <n> rows written in <secs> s, fuel used <fuel>`): the runtime's
//! report of the WebAssembly instructions the evaluation used, summed, so a script that runs N times costs about N
//! times one run; a one-row table is the baseline (one run of the same script and slices). (2) "No script run" is seen
//! as `python_p1.rs` sees it: the component is taken away from the home's cache, so any evaluation would fail.
//! Memory: no sound in-process signal exists (the test process's RSS is shared by every test thread and noisy; the
//! store/instance counts are not exposed), so no test pins it directly. Memory growing a row came from the script
//! running a row (one instance and its memory per run, kept until the command ended); the fuel ratio of the first test
//! is the proxy: an instance a row costs fuel a row.

#![cfg(all(unix, feature = "python"))]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use common::{s, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_local::Config;
use files_host::write_fixed_key;

const COMPONENT_SHA: &str = "8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c";
const T0: &str = "2026-11-01T10:00:00.000000Z";
const T1: &str = "2026-11-02T10:00:00.000000Z";
const T2: &str = "2026-11-03T10:00:00.000000Z";
const T3: &str = "2026-11-04T10:00:00.000000Z";
const N: u32 = 20;

const SIG: &str = r#"{"args": {"pos": {"type": "integer", "valid": false}}, "order": ["pos"], "returns": {"type": "number", "unit": "1"}}"#;

/// One row a position: the position's amount plus the sum of the curve plus the sum of the leg.
const SCRIPT: &str = r#"import datumesh
from decimal import Decimal


def total(name):
    df = datumesh.slice(name, d="*")
    return sum(df.iloc[:, -1], Decimal(0))


def f():
    pos = datumesh.slice("local/pos", id="*")
    extra = total("local/curve") + total("local/leg")
    return [
        {"pos": int(str(k)), "value": Decimal(v) + extra}
        for k, v in zip(pos.iloc[:, 0], pos.iloc[:, -1])
    ]
"#;

fn component() -> Option<PathBuf> {
    match std::env::var("DATUMESH_TEST_PY_COMPONENT") {
        Ok(p) if !p.is_empty() => Some(PathBuf::from(p)),
        _ => {
            eprintln!("note: DATUMESH_TEST_PY_COMPONENT is unset: this test is skipped");
            None
        }
    }
}

macro_rules! need_component {
    () => {
        match component() {
            Some(p) => p,
            None => return,
        }
    };
}

/// A clock that moves on as the machine's does: it says the instant it was set to, plus 20 microseconds for every time
/// it is read since. (A clock that stands still hides the fault: it needs the "now" of one row to differ from the
/// "now" of the next, as it does on a real machine.)
struct TickClock {
    base: Mutex<String>,
    reads: AtomicU64,
}

impl TickClock {
    fn new(now: &str) -> Arc<TickClock> {
        Arc::new(TickClock { base: Mutex::new(now.to_string()), reads: AtomicU64::new(0) })
    }
    fn set(&self, now: &str) {
        *self.base.lock().unwrap() = now.to_string();
        self.reads.store(0, Ordering::SeqCst);
    }
}

impl datumesh_engine::Clock for TickClock {
    fn now(&self) -> String {
        let micros = (self.reads.fetch_add(1, Ordering::SeqCst) * 20) % 1_000_000;
        let base = self.base.lock().unwrap();
        format!("{}.{micros:06}Z", &base[..base.len() - 8])
    }
}

struct World {
    _dir: TempDir,
    dir: PathBuf,
    home: PathBuf,
    clock: Arc<TickClock>,
}

impl World {
    fn new(name: &str) -> World {
        let dir = TempDir::new(name);
        let path = dir.path().to_path_buf();
        let home = path.join("home");
        Config::in_dir(&home).unwrap();
        write_fixed_key(&home.join("machine.key"));
        let w = World { _dir: dir, dir: path, home, clock: TickClock::new(T0) };
        w.link_component();
        w
    }

    fn cache_file(&self) -> PathBuf {
        self.home.join("components").join(format!("{COMPONENT_SHA}.wasm"))
    }

    fn link_component(&self) {
        std::fs::create_dir_all(self.home.join("components")).unwrap();
        std::os::unix::fs::symlink(component().expect("the component path"), self.cache_file()).unwrap();
    }

    fn unlink_component(&self) {
        std::fs::remove_file(self.cache_file()).unwrap();
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let mut all = vec!["--home".to_string(), self.home.to_string_lossy().into_owned()];
        all.extend(args.iter().map(|a| a.to_string()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let clock: Arc<dyn datumesh_engine::Clock + Send + Sync> = self.clock.clone();
        let code = datumesh_local::cli::run_with_clock(&all, &mut out, &mut err, clock);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, out, err) = self.run(args);
        assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
        out
    }

    fn file(&self, name: &str, text: &str) -> String {
        let p = self.dir.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }

    /// Imports `rows` ((id, value) pairs) as the table `function`, keyed by `id` (integer), values numbers.
    fn table(&self, function: &str, rows: &[(u32, u32)]) {
        let dated = function != "local/pos";
        let mut csv = String::from(if dated { "d,v\n" } else { "id,v\n" });
        for (id, v) in rows {
            if dated {
                csv.push_str(&format!("2026-01-{id:02},{v}\n"));
            } else {
                csv.push_str(&format!("{id},{v}\n"));
            }
        }
        let path = self.file(&format!("{}.csv", function.replace('/', "_")), &csv);
        self.ok(&[
            "import-table",
            &path,
            "--function",
            function,
            "--key",
            if dated { "d=d:date" } else { "id=id:integer" },
            "--value",
            "v:number",
            "--unit",
            "1",
            "--licence",
            "CC0-1.0",
            "--summary",
            "A test table.",
            "--own",
            "--publish",
        ]);
    }

    /// The three slices: `n` positions (amount 10 a position), a curve (1, 2, 3) and a leg (100, 200).
    fn slices(&self, n: u32) {
        let pos: Vec<(u32, u32)> = (1..=n).map(|i| (i, i * 10)).collect();
        self.table("local/pos", &pos);
        self.table("local/curve", &[(1, 1), (2, 2), (3, 3)]);
        self.table("local/leg", &[(1, 100), (2, 200)]);
    }

    fn define(&self) {
        let path = self.file("value.py", SCRIPT);
        self.ok(&[
            "define",
            "local/value",
            "--python",
            &path,
            "--signature",
            SIG,
            "--input",
            "local/pos",
            "--input",
            "local/curve",
            "--input",
            "local/leg",
        ]);
    }

    /// `run local/value`: (rows, fuel, seconds).
    fn run_value(&self) -> (u64, u64, f64) {
        let out = self.ok(&["run", "local/value"]);
        let line = out.lines().next().unwrap_or_default();
        let rest = line
            .strip_prefix("run local/value: ")
            .and_then(|r| r.split_once(" rows written in "))
            .unwrap_or_else(|| panic!("a written line: {out:?}"));
        let (secs, fuel) = rest.1.split_once(" s, fuel used ").unwrap_or_else(|| panic!("fuel: {out:?}"));
        let fuel: String = fuel.chars().take_while(char::is_ascii_digit).collect();
        (rest.0.parse().unwrap(), fuel.parse().unwrap(), secs.parse().unwrap())
    }

    /// The value `get local/value(pos: <i>)` answers, with its outcome.
    fn value_of(&self, i: u32) -> (String, String) {
        let (code, out, err) = self.run(&["get", &format!("local/value(pos: {i})")]);
        let env = match out.lines().next() {
            Some(l) if l.starts_with('{') => json::parse(l.as_bytes()).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        assert_eq!(code, 0, "get {i}\nstdout: {out}\nstderr: {err}");
        let receipt = env.get("receipt").cloned().unwrap_or_else(|| panic!("a receipt for {i}: {out}\n{err}"));
        (s(&env, "outcome"), s(&receipt, "value"))
    }
}

/// The value of position `i` in the table `slices(n)` made: 10 a position plus 6 plus 300.
fn want(i: u32) -> String {
    (i * 10 + 306).to_string()
}

/// The 0.7.1 world: `n` positions, the script defined, the clock at `T1`.
fn world(name: &str, n: u32) -> World {
    let w = World::new(name);
    w.slices(n);
    w.define();
    w.clock.set(T1);
    w
}

#[test]
fn p3_one_script_run_for_a_table() {
    let _c = need_component!();
    let one = world("py-t-one", 1);
    let (rows1, fuel1, _) = one.run_value();
    assert_eq!(rows1, 1);
    let many = world("py-t-many", N);
    let (rows, fuel, _) = many.run_value();
    assert_eq!(rows, u64::from(N));
    // The fuel of `run` is the instructions the script's evaluations used: one run of the script, whatever the rows
    // (a run costs the same reading three slices of this size; the rows add a little to the work of one run). A run a
    // row would cost about N times the one-row run.
    assert!(
        fuel < 2 * fuel1,
        "{N} rows used {fuel} fuel, one row {fuel1}: the script ran once a row ({:.1} times the one-row run)",
        fuel as f64 / fuel1 as f64
    );
    // And the run is good for later: a day on, asked again, the table is current and nothing is evaluated (a `run`
    // line says "written" only when the script was evaluated; with one run it covered every row's instant).
    many.clock.set(T2);
    let out = many.ok(&["run", "local/value"]);
    assert!(out.contains("rows are current") && out.contains("nothing to run"), "a second run evaluated again: {out}");
}

#[test]
fn p3_rows_answered_from_the_table() {
    let _c = need_component!();
    let w = world("py-t-rows", N);
    let (rows, _, _) = w.run_value();
    assert_eq!(rows, u64::from(N));
    // Nothing changed, a day later (each row is asked at that "now", the table's entry is tied to the time its slices
    // were read): every row comes from the table. With the component gone any evaluation would fail.
    w.clock.set(T2);
    w.unlink_component();
    for i in 1..=N {
        let (outcome, value) = w.value_of(i);
        assert_eq!((outcome.as_str(), value), ("ok", want(i)), "row {i}");
    }
    // A second `run` has nothing to do.
    let out = w.ok(&["run", "local/value"]);
    assert!(out.contains("rows are current") && out.contains("nothing to run"), "{out}");
}

#[test]
fn p3_after_one_input_changes_one_rerun() {
    let _c = need_component!();
    // The cost of one run of this script and these slices: a one-row table's `run`.
    let one = world("py-t-change-base", 1);
    let (_, _, secs1) = one.run_value();
    let w = world("py-t-change", N);
    w.run_value();
    // One cell of one slice changes (position 7: 70 becomes 1000).
    w.clock.set(T2);
    let pos: Vec<(u32, u32)> = (1..=N).map(|i| (i, if i == 7 { 1000 } else { i * 10 })).collect();
    w.table("local/pos", &pos);
    let began = std::time::Instant::now();
    let out = w.ok(&["calc", &format!("sum(local/value(pos: [1..{N}]))")]);
    let took = began.elapsed().as_secs_f64();
    let env = json::parse(out.trim_end().as_bytes()).unwrap();
    let base: u32 = (1..=N).map(want_n).sum();
    assert_eq!(s(&env, "value"), (base + 930).to_string(), "{out}");
    // One re-run is about the one-row run's time (slack: the calc also reads and sums, the clock is the machine's);
    // a run a row is about N times it.
    assert!(took < 4.0 * secs1 + 10.0, "calc took {took:.1} s, one run about {secs1:.1} s: the script ran once a row");
    // The new rows are in the table, a day later: with the component gone every row answers, with the changed one.
    w.clock.set(T3);
    w.unlink_component();
    for i in 1..=N {
        let (outcome, value) = w.value_of(i);
        let wanted = if i == 7 { 1306 } else { want_n(i) };
        assert_eq!((outcome.as_str(), value), ("ok", wanted.to_string()), "row {i}");
    }
}

fn want_n(i: u32) -> u32 {
    i * 10 + 306
}
