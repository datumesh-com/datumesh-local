//! A random walk at the level of the command over the checks beside a figure (SPEC 16.10; provisional; BRIEF-checks.md). Written from the
//! specification before the source, NOT compiled or run here. The books are `support/checks_books.rs`, with nothing recorded at the start but the box of the
//! year, filed as it is.
//!
//! Forty steps on one home. Each publishes one change (a row, a statement, an explanation or a correction, recorded, corrected or taken
//! back; a difference explained exactly, or by an amount that does not fit; a change that leaves the sum as it was) by `datumesh
//! publish`. After each, figures at every height are asked by new runs of `get --checks` and by a server of the tools that lives
//! through the walk. The value, the four counts, the calls and the words must be what the test's own list of the records says: the
//! oracle knows no way and no receipt, it works each day out from the records. Every eighth step the past is asked too. The steps
//! are the same at every run; the message of a failure names the seed and the step.
//!
//! What it is to catch above all: a figure shown as agreed that is not. So each account is brought back to agreeing again and again.

#![cfg(unix)]

#[path = "support/checks_books.rs"]
mod checks_books;
mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::collections::BTreeMap;
use std::sync::Arc;

use checks_books::*;
use datumesh_engine::{Clock, SystemClock};
use datumesh_local::mcp::McpServer;

const STEPS: usize = 40;
const ACCOUNTS: [&str; 2] = ["a1", "a2"];

type Day = (usize, usize);

/// The records: of each account (its place in [`ACCOUNTS`]) and day.
#[derive(Clone, Default)]
struct Records {
    /// By account, day and number of the row.
    rows: BTreeMap<(usize, usize, usize), i64>,
    bank: BTreeMap<Day, i64>,
    noted: BTreeMap<Day, i64>,
    corrections: BTreeMap<Day, i64>,
}

/// The figures of an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Figure {
    Year,
    Balance,
    TaxBalance,
    Turnover,
    Movement(usize),
    TaxMovement(usize),
}

impl Records {
    fn movement(&self, at: Day, tax: bool) -> i64 {
        let rows: i64 = self.rows.iter().filter(|((a, d, _), _)| (*a, *d) == at).map(|(_, v)| v).sum();
        rows + if tax { self.corrections.get(&at).copied().unwrap_or(0) } else { 0 }
    }

    /// What the check of one day says, added to `said`.
    fn check(&self, at: Day, tax: bool, said: &mut Said) {
        let movement = self.movement(at, tax);
        match self.bank.get(&at) {
            None => said.not_checked += 1,
            Some(bank) if *bank == movement => said.agreed += 1,
            Some(bank) if self.noted.get(&at) == Some(&(movement - bank)) => said.explained += 1,
            Some(_) => {
                said.not_agreed += 1;
                let class = if tax { "tax_ledger" } else { "ledger" };
                said.calls.push(day_call(NS, &format!("{class}/bank_agrees"), ACCOUNTS[at.0], at.1));
            }
        }
    }

    /// The value of a figure and what the checks on its way say. The box of the year is 0, as it was filed.
    fn truth(&self, figure: Figure, account: usize) -> (i64, Said) {
        let mut said = Said::default();
        let mut value = 0;
        let (days, tax): (Vec<usize>, bool) = match figure {
            Figure::Movement(d) => (vec![d], false),
            Figure::TaxMovement(d) => (vec![d], true),
            Figure::TaxBalance => ((0..4).collect(), true),
            _ => ((0..4).collect(), false),
        };
        for d in days {
            value += self.movement((account, d), tax);
            if figure != Figure::Turnover {
                self.check((account, d), tax, &mut said);
            }
        }
        if figure == Figure::Year {
            said.agreed += 1;
        }
        said.calls.sort();
        (value, said)
    }
}

fn call(figure: Figure, account: usize) -> String {
    let a = ACCOUNTS[account];
    match figure {
        Figure::Year => of(NS, "year", a),
        Figure::Balance => of(NS, "ledger/balance", a),
        Figure::TaxBalance => of(NS, "tax_ledger/balance", a),
        Figure::Turnover => of(NS, "ledger/turnover", a),
        Figure::Movement(d) => day_call(NS, "ledger/movement", a, d),
        Figure::TaxMovement(d) => day_call(NS, "tax_ledger/movement", a, d),
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

/// Puts a value into the records, or takes it out, and says so in a line.
fn set(m: &mut BTreeMap<Day, i64>, f: &str, at: Day, v: Option<i64>) -> String {
    match v {
        Some(v) => m.insert(at, v),
        None => m.remove(&at),
    };
    of_day(NS, f, ACCOUNTS[at.0], at.1, v)
}

fn set_row(r: &mut Records, at: Day, n: usize, v: Option<i64>) -> String {
    match v {
        Some(v) => r.rows.insert((at.0, at.1, n), v),
        None => r.rows.remove(&(at.0, at.1, n)),
    };
    row(NS, ACCOUNTS[at.0], at.1, n, v)
}

/// One change of the records: what it is called, and its lines.
fn change(r: &mut Records, dice: &mut Dice) -> (String, Vec<String>) {
    let at = (dice.below(ACCOUNTS.len()), dice.below(DAYS.len()));
    let (a, d) = (ACCOUNTS[at.0], at.1);
    let movement = r.movement(at, false);
    let small = dice.below(9) as i64 + 1;
    let has_bank = r.bank.get(&at).copied();
    match (dice.below(14), has_bank) {
        // The bank takes the books' word: the day agrees, whatever it said before.
        (0 | 1, _) => (
            format!("the bank of {a}, day {d} is the movement"),
            vec![set(&mut r.bank, "ledger/bank", at, Some(movement))],
        ),
        (2, _) => {
            let v = movement + small;
            (
                format!("the bank of {a}, day {d} is {v}, {small} too much"),
                vec![set(&mut r.bank, "ledger/bank", at, Some(v))],
            )
        }
        (3, Some(_)) => {
            (format!("the statement of {a}, day {d} is taken back"), vec![set(&mut r.bank, "ledger/bank", at, None)])
        }
        // The difference of now is explained exactly; and one that does not fit.
        (4 | 5, Some(bank)) => {
            let v = movement - bank;
            (format!("{v} of {a}, day {d} is explained"), vec![set(&mut r.noted, "ledger/noted", at, Some(v))])
        }
        (6, _) => {
            (format!("{small} of {a}, day {d} is explained"), vec![set(&mut r.noted, "ledger/noted", at, Some(small))])
        }
        (7, _) if r.noted.contains_key(&at) => (
            format!("the explanation of {a}, day {d} is taken back"),
            vec![set(&mut r.noted, "ledger/noted", at, None)],
        ),
        // The subclass corrects the day to what the bank says, or by something.
        (8, Some(bank)) => {
            let v = bank - movement;
            (
                format!("{a}, day {d} is corrected by {v}"),
                vec![set(&mut r.corrections, "tax_ledger/correction", at, Some(v))],
            )
        }
        (9, _) => {
            let v = (dice.below(3) > 0).then_some(small);
            let v = if r.corrections.contains_key(&at) { v } else { Some(small) };
            (
                format!("the correction of {a}, day {d} is {v:?}"),
                vec![set(&mut r.corrections, "tax_ledger/correction", at, v)],
            )
        }
        // Two days change by amounts that leave every sum as it was: the figures above keep their receipts.
        (10, _) => {
            let other = (at.0, (d + 1) % DAYS.len());
            let (x, y) = (r.rows.get(&(at.0, d, 1)).copied(), r.rows.get(&(other.0, other.1, 1)).copied());
            let one = set_row(r, at, 1, Some(x.unwrap_or(0) + small));
            let two = set_row(r, other, 1, Some(y.unwrap_or(0) - small));
            (format!("{small} of {a} goes from day {} to day {d}", other.1), vec![one, two])
        }
        (11, _) if r.rows.contains_key(&(at.0, d, 2)) => {
            (format!("the second row of {a}, day {d} is taken back"), vec![set_row(r, at, 2, None)])
        }
        // All of an account agrees: from here on the least change must be seen.
        (12, _) => {
            let lines = (0..DAYS.len())
                .map(|d| {
                    let v = r.movement((at.0, d), false);
                    set(&mut r.bank, "ledger/bank", (at.0, d), Some(v))
                })
                .collect();
            (format!("the bank of {a} is the movement on every day"), lines)
        }
        _ => {
            let n = dice.below(2) + 1;
            (format!("row {n} of {a}, day {d} is {small}"), vec![set_row(r, at, n, Some(small))])
        }
    }
}

struct Walk {
    h: Home,
    srv: McpServer,
}

impl Walk {
    /// By a new run of the command.
    fn by_command(&self, figure: Figure, account: usize, asof: Option<&str>, truth: &Records, what: &str) {
        let (value, said) = truth.truth(figure, account);
        let mut call = call(figure, account);
        if let Some(t) = asof {
            call.push_str(&format!("?asof={t}"));
        }
        self.h.says(&call, &value.to_string(), &said, what);
    }

    /// By the server that lives on.
    fn by_tool(&self, figure: Figure, account: usize, truth: &Records, what: &str) {
        let (value, said) = truth.truth(figure, account);
        let call = call(figure, account);
        let what = format!("{what}: {call}, by the server");
        let v = tools::tool(&self.srv, "get", &format!(r#"{{"request":{}}}"#, q(&call)));
        assert!(!tools::is_error(&v), "{what}: {}", jcs(&v));
        let structured = tools::structured(&v);
        let receipt = structured.get("envelope").and_then(|e| e.get("receipt"));
        let receipt = receipt.unwrap_or_else(|| panic!("{what}: {}", jcs(structured)));
        assert_eq!(common::s(receipt, "value"), value.to_string(), "{what}");
        let found = members(structured);
        assert_eq!(found.len(), 1, "{what}: {}", jcs(structured));
        said.is_member(found[0], &what);
        said.in_text(&tools::items(&v).join("\n"), &what);
    }
}

fn walk(label: &str, seed: u64) {
    let h = Home::empty(label, true);
    h.publish(&ACCOUNTS.map(|a| filed(NS, a, "1", 0)));
    let srv = McpServer::new(Arc::new(open(&h.path)));
    let w = Walk { h, srv };
    let mut dice = Dice(seed);
    let mut r = Records::default();
    let mut story: Vec<String> = Vec::new();
    let mut past: Vec<(String, Records)> = Vec::new();
    // How often each word was the status of a figure: a walk in which nothing ever agreed has shown nothing.
    let mut words: BTreeMap<&'static str, usize> = BTreeMap::new();
    for step in 0..STEPS {
        let (what, lines) = change(&mut r, &mut dice);
        w.h.publish(&lines);
        story.push(format!("  {step}: {what}"));
        let what =
            format!("seed {seed}, step {step}; the last steps:\n{}\n", story[step.saturating_sub(8)..].join("\n"));
        // Which figure is asked first, and by whom, differs: the first may mend what the next would get wrong.
        let mut figures = [
            Figure::Year,
            Figure::TaxBalance,
            Figure::Balance,
            Figure::Turnover,
            Figure::Movement(0),
            Figure::TaxMovement(0),
        ];
        figures[4] = Figure::Movement(dice.below(DAYS.len()));
        figures[5] = Figure::TaxMovement(dice.below(DAYS.len()));
        figures.rotate_left(dice.below(figures.len()));
        let by_tool = || {
            for account in 0..ACCOUNTS.len() {
                for f in figures {
                    w.by_tool(f, account, &r, &what);
                }
            }
        };
        let two = [figures[0], figures[dice.below(5) + 1]];
        let by_command = || {
            for account in 0..ACCOUNTS.len() {
                for f in two {
                    w.by_command(f, account, None, &r, &what);
                }
            }
        };
        if step % 2 == 0 {
            by_tool();
            by_command();
        } else {
            by_command();
            by_tool();
        }
        for account in 0..ACCOUNTS.len() {
            for f in figures {
                *words.entry(r.truth(f, account).1.status()).or_default() += 1;
            }
        }
        past.push((SystemClock.now(), r.clone()));
        if step % 8 == 7 {
            for (t, then) in [&past[step / 2], &past[step - 1], &past[dice.below(step)]] {
                let f = [Figure::Year, Figure::Balance, Figure::TaxBalance][dice.below(3)];
                let account = dice.below(ACCOUNTS.len());
                w.by_command(f, account, Some(t), then, &format!("{what}as of {t}"));
            }
        }
    }
    for word in ["agreed", "explained", "not_agreed", "not_checked", "no_check"] {
        assert!(words.get(word).copied().unwrap_or(0) > 0, "seed {seed}: no figure was ever {word}: {words:?}");
    }
    // Asking for checks has left nothing behind that is not what the records say.
    let (out, _) = w.h.ok(&["recheck", "--all", "--json"]);
    assert!(out.contains(r#""differences":[]"#), "seed {seed}: {out}\n{}", story.join("\n"));
}

#[test]
fn forty_steps() {
    walk("lcw-1", 41);
}
