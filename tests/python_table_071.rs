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
//! The counters. (1) The seconds of `run` (`run <name>: <n> rows written in <secs> s, fuel used <fuel>`), against the
//! seconds of a one-row run over the same slices: the script's reads through pandas are the cost, so a table that
//! takes more than about twice a run ran the script more than once. The fuel on that line is the last evaluation's
//! only (it grows with the data, not with the number of runs), so it is not asserted. (2) "No script run" is seen as
//! `python_p1.rs` sees it: a second `run` says "nothing to run", and the component is taken away from the home's
//! cache, so any evaluation would fail.
//! Memory: no sound in-process signal exists (the test process's RSS is shared by every test thread and noisy; the
//! store/instance counts are not exposed), so no test pins it. It grew a row because the script ran a row (one
//! instance and its memory per run); the seconds of the first test are the proxy.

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
/// Positions. The smallest N where the 0.7.0 behaviour shows in `run`'s seconds (more than twice one run) was 20 on the
/// build machine; at 30 it is 5 times and at 50 over 10 times. 50 positions with 25 legs each: 1,250 leg rows.
const N: u32 = 50;

const SIG: &str = r#"{"args": {"pos": {"type": "integer", "valid": false}}, "order": ["pos"], "returns": {"type": "number", "unit": "1"}}"#;

/// One row a position, reading the three slices as the measured job did (positions, a curve of about 20 points, 25
/// legs a position): the position plus the sum of the curve plus the number of legs.
const SCRIPT: &str = r#"import datumesh
from decimal import Decimal


def f():
    pos = datumesh.slice("local/pos", pos="*")
    curve = datumesh.slice("local/curve", t="*")
    legs = datumesh.slice("local/leg", pos="*", leg="*")
    extra = sum(curve.iloc[:, -1], Decimal(0)) + Decimal(len(legs))
    return [{"pos": int(p), "value": Decimal(int(p)) + extra} for p in pos.iloc[:, 0]]
"#;

/// Legs a position and points of the curve.
const LEGS: u32 = 25;
const POINTS: u32 = 20;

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
        w.warm_up();
        w
    }

    /// A job that reads nothing, run once: the first Python run of the machine compiles the sandbox (about a minute)
    /// and the compiled form is kept for every home, so the timings below are of the scripts and not of the compile.
    /// One test at a time does it.
    fn warm_up(&self) {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
        let script = self.file(
            "warm.py",
            "from decimal import Decimal\n\n\ndef f():\n    return [{\"pos\": 1, \"value\": Decimal(1)}]\n",
        );
        self.ok(&["define", "local/warm", "--python", &script, "--signature", SIG]);
        self.ok(&["run", "local/warm"]);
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

    /// Imports `csv` as the table `function`, with the `--key` flags `keys` (`name=column:type`) and the value column.
    fn table(&self, function: &str, csv: &str, keys: &[&str], value: &str) {
        let path = self.file(&format!("{}.csv", function.replace('/', "_")), csv);
        let mut args = vec!["import-table", path.as_str(), "--function", function];
        for k in keys {
            args.extend(["--key", k]);
        }
        args.extend(["--value", value, "--unit", "1", "--licence", "CC0-1.0", "--summary", "Synthetic.", "--own"]);
        args.push("--publish");
        self.ok(&args);
    }

    fn curve(&self, changed: Option<(u32, u32)>) {
        let mut csv = String::from("t,rate\n");
        for t in 1..=POINTS {
            match changed {
                Some((at, _)) if at != t => continue,
                Some((_, v)) => csv.push_str(&format!("{t},{v}\n")),
                None => csv.push_str(&format!("{t},{t}\n")),
            }
        }
        self.table("local/curve", &csv, &["t=t:integer"], "rate:number");
    }

    /// The three slices: `n` positions, a curve of 20 points (value = t) and 25 legs a position.
    fn slices(&self, n: u32) {
        let mut pos = String::from("pos,qty\n");
        let mut leg = String::from("pos,leg,notional\n");
        for p in 1..=n {
            pos.push_str(&format!("{p},{}\n", p * 7 % 90 + 10));
            for l in 1..=LEGS {
                leg.push_str(&format!("{p},{l},{}\n", (p * 31 + l * 17) % 1000 + 1));
            }
        }
        self.table("local/pos", &pos, &["pos=pos:integer"], "qty:number");
        self.curve(None);
        self.table("local/leg", &leg, &["pos=pos:integer", "leg=leg:integer"], "notional:number");
    }

    /// Defines `local/value` with the script; `one_row` makes it return the first position only (the same reads).
    fn define(&self, one_row: bool) {
        let script = if one_row { SCRIPT.replace("pos.iloc[:, 0]]", "pos.iloc[:1, 0]]") } else { SCRIPT.to_string() };
        assert_ne!(script == SCRIPT, one_row, "the one-row script differs");
        let path = self.file("value.py", &script);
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

/// The value of position `i` of `n`: the position, plus the curve's sum (1 + .. + 20), plus the 25 legs of each of the
/// `n` positions (the script counts the legs of the whole slice).
fn want(i: u32, n: u32) -> u32 {
    i + POINTS * (POINTS + 1) / 2 + LEGS * n
}

/// The 0.7.1 world: `n` positions, the script defined, the clock at `T1`.
fn world(name: &str, n: u32) -> World {
    world_of(name, n, false)
}

/// The same data and the same reads; with `one_row` the script returns the first position's row only.
fn world_of(name: &str, n: u32, one_row: bool) -> World {
    let w = World::new(name);
    w.slices(n);
    w.define(one_row);
    w.clock.set(T1);
    w
}

#[test]
fn p3_one_script_run_for_a_table() {
    let _c = need_component!();
    // One run of the script over these slices: the same reads, one row returned.
    let one = world_of("py-t-one", N, true);
    let (rows1, fuel1, secs1) = one.run_value();
    assert_eq!(rows1, 1);
    let many = world("py-t-many", N);
    let (rows, fuel, secs) = many.run_value();
    assert_eq!(rows, u64::from(N));
    // The counter is the seconds of `run`: the script is the cost (a run reads 1,250 legs through pandas, over a second),
    // so a table that took more than about two runs' time ran the script more than once. The fuel the line reports is
    // the last evaluation's only (it grows with the data, not with the runs: 89M and 95M at 50 rows on 0.7.0), so it
    // is printed in the message but not asserted.
    assert!(
        secs < 2.0 * secs1 + 1.0,
        "{N} rows took {secs:.1} s, one run {secs1:.1} s: the script ran again and again (about {:.0} runs); fuel {fuel} against {fuel1}",
        secs / secs1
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
        assert_eq!((outcome.as_str(), value), ("ok", want(i, N).to_string()), "row {i}");
    }
    // A second `run` has nothing to do.
    let out = w.ok(&["run", "local/value"]);
    assert!(out.contains("rows are current") && out.contains("nothing to run"), "{out}");
}

#[test]
fn p3_after_one_input_changes_one_rerun() {
    let _c = need_component!();
    // The cost of one run of this script and these slices: the one-row script's `run`.
    let one = world_of("py-t-change-base", N, true);
    let (_, _, secs1) = one.run_value();
    let w = world("py-t-change", N);
    w.run_value();
    // One cell of one slice changes: the curve's point t=7 goes from 7 to 700 (+693 to every row).
    w.clock.set(T2);
    w.curve(Some((7, 700)));
    let began = std::time::Instant::now();
    let out = w.ok(&["calc", &format!("sum(local/value(pos: [1..{N}]))")]);
    let took = began.elapsed().as_secs_f64();
    let env = json::parse(out.trim_end().as_bytes()).unwrap();
    let base: u32 = (1..=N).map(|i| want(i, N) + 693).sum();
    assert_eq!(s(&env, "value"), base.to_string(), "{out}");
    // One re-run is about one run's time (slack: the calc also reads and sums 50 rows).
    assert!(
        took < 2.0 * secs1 + 2.0,
        "calc took {took:.1} s, one run about {secs1:.1} s: the script ran again and again"
    );
    // The new rows are in the table, a day later: with the component gone every row answers, with the changed one.
    w.clock.set(T3);
    w.unlink_component();
    for i in 1..=N {
        let (outcome, value) = w.value_of(i);
        assert_eq!((outcome.as_str(), value), ("ok", (want(i, N) + 693).to_string()), "row {i}");
    }
}
