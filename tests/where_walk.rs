//! A random walk at the level of the command over the rows by value (SPEC 15.13; provisional; BRIEF-where.md). Written from the
//! specification before the source, NOT compiled or run here.
//!
//! Sixty steps on one home. Each publishes one change (a row comes to a day, a new row, a date or an amount withdrawn, an amount
//! corrected, the same date recorded again, two rows that change places) through a resolver of its own; after each, every figure by `where`
//! is asked beside the one by `filter` by another resolver that lives through the walk, at every third step by one opened for that step,
//! and at every tenth by a run of `datumesh get`; each must be what the test's own list of the rows says. (A thread of each resolver
//! opened sleeps on for minutes, and a Mac has room for few: so not a run for each question.) Every tenth step the past is asked too. The steps are the same at every run; the message
//! of a failure names the seed and the step.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/where_rows.rs"]
mod where_rows;

use std::collections::BTreeMap;

use common::jsonl;
use datumesh_engine::{Clock, SystemClock};
use where_rows::{amount, call, date, held, open, said, withdrawn, Home, DAYS};

const STEPS: usize = 60;
const IDS: [&str; 7] = ["r0", "r1", "r2", "r3", "r4", "r5", "r6"];

/// The rows: a date (the number of its day) and an amount, each there or not.
#[derive(Clone, Default)]
struct Rows {
    dates: BTreeMap<&'static str, usize>,
    amounts: BTreeMap<&'static str, i64>,
}

impl Rows {
    /// What figure `f` of day `d` is; none: a row of the day has no amount.
    fn truth(&self, f: &str, d: usize) -> Option<String> {
        let ids: Vec<&str> = self.dates.iter().filter(|(_, x)| **x == d).map(|(id, _)| *id).collect();
        let total: Option<i64> = ids.iter().map(|id| self.amounts.get(id).copied()).sum();
        match f {
            "n" | "n_all" => Some(ids.len() as i64),
            "above" => total.map(|t| t + 1),
            _ => total,
        }
        .map(|v| v.to_string())
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

/// One change of the rows: what it is called, and its lines.
fn change(rows: &mut Rows, dice: &mut Dice) -> (String, Vec<String>) {
    let id = IDS[dice.below(IDS.len())];
    let to = dice.below(DAYS.len());
    match dice.below(10) {
        // A date taken back, when the row has one.
        0 if rows.dates.contains_key(id) => {
            rows.dates.remove(id);
            (format!("the date of {id} is withdrawn"), vec![withdrawn("date", id)])
        }
        // An amount taken back: the row is still listed.
        1 if rows.amounts.contains_key(id) => {
            rows.amounts.remove(id);
            (format!("the amount of {id} is withdrawn"), vec![withdrawn("amount", id)])
        }
        2 | 3 => {
            let v = dice.below(1000) as i64;
            rows.amounts.insert(id, v);
            (format!("the amount of {id} is {v}"), vec![amount(id, v)])
        }
        // The same date, recorded again.
        4 if rows.dates.contains_key(id) => {
            let d = rows.dates[id];
            (format!("{id} is recorded again on day {d}"), vec![date(id, DAYS[d])])
        }
        // Two rows change places.
        5 if rows.dates.len() >= 2 => {
            let (a, b) = (dice.below(rows.dates.len()), dice.below(rows.dates.len()));
            let all: Vec<(&'static str, usize)> = rows.dates.iter().map(|(i, d)| (*i, *d)).collect();
            let ((x, dx), (y, dy)) = (all[a], all[b]);
            if x == y {
                return (format!("{x} is recorded again on day {dx}"), vec![date(x, DAYS[dx])]);
            }
            rows.dates.insert(x, dy);
            rows.dates.insert(y, dx);
            (format!("{x} and {y} change places"), vec![date(x, DAYS[dy]), date(y, DAYS[dx])])
        }
        _ => {
            rows.dates.insert(id, to);
            let mut lines = vec![date(id, DAYS[to])];
            if !rows.amounts.contains_key(id) && dice.below(4) > 0 {
                let v = dice.below(1000) as i64;
                rows.amounts.insert(id, v);
                lines.push(amount(id, v));
            }
            (format!("{id} comes to day {to}"), lines)
        }
    }
}

fn walk(label: &str, seed: u64) {
    let h = Home::new(label);
    let (long, writer) = (open(&h.path), open(&h.path));
    let mut dice = Dice(seed);
    let mut rows = Rows::default();
    let mut story: Vec<String> = Vec::new();
    let mut past: Vec<(String, Rows)> = Vec::new();
    for step in 0..STEPS {
        let (what, lines) = change(&mut rows, &mut dice);
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        writer.publish(&jsonl(&h.dir, "step.jsonl", &refs)).unwrap_or_else(|e| panic!("step {step}: {what}: {e:?}"));
        story.push(format!("  {step}: {what}"));
        let tell = |f: &str, d: usize, who: &str| {
            format!(
                "seed {seed}, step {step}: {f} of day {d}, {who}\nthe last steps:\n{}",
                story[step.saturating_sub(8)..].join("\n")
            )
        };
        // Which figure is asked first, and by whom, differs from step to step: the first may mend what the next would get wrong.
        let mut figures = ["above", "total", "n", "total_all", "n_all"];
        let first = dice.below(figures.len());
        figures.rotate_left(first);
        let ask_long = || {
            for f in figures {
                for (d, day) in DAYS.iter().enumerate() {
                    assert_eq!(held(&long, f, day), rows.truth(f, d), "{}", tell(f, d, "the resolver that lives on"));
                }
            }
        };
        let ask_new = || {
            if step % 3 != 0 {
                return;
            }
            let new = open(&h.path);
            for f in figures {
                for (d, day) in DAYS.iter().enumerate() {
                    assert_eq!(held(&new, f, day), rows.truth(f, d), "{}", tell(f, d, "a resolver opened now"));
                }
            }
        };
        if step % 2 == 0 {
            ask_long();
            ask_new();
        } else {
            ask_new();
            ask_long();
        }
        past.push((SystemClock.now(), rows.clone()));
        if step % 10 == 9 {
            for (t, then) in [&past[step / 2], &past[step - 1], &past[dice.below(step)]] {
                for f in ["total", "n", "total_all", "above"] {
                    let d = dice.below(DAYS.len());
                    let got = said(&long.get(&call(f, DAYS[d], Some(t))).unwrap().body);
                    assert_eq!(got, then.truth(f, d), "as of {t}: {}", tell(f, d, "the past"));
                }
            }
            let d = dice.below(DAYS.len());
            for f in ["total", "n"] {
                assert_eq!(h.get(f, DAYS[d]), rows.truth(f, d), "{}", tell(f, d, "a run of get"));
            }
        }
    }
    // The whole home against a new calculation.
    let out = h.ok(&["recheck", "--all", "--json"]);
    assert!(out.contains(r#""differences":[]"#), "seed {seed}: {out}\n{}", story.join("\n"));
}

#[test]
fn sixty_steps_seed_1() {
    walk("lww-1", 20_261_228);
}

#[test]
fn sixty_steps_seed_2() {
    walk("lww-2", 7_777);
}
