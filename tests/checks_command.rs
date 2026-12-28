//! `get --checks`, `calc --checks` and `whatif --checks` (SPEC 16.10; provisional; BRIEF-checks.md "What a person reads"). Written from the
//! specification and the brief before the source, NOT compiled or run here. The books, and what each account says, are
//! `support/checks_books.rs`. The lines are looked for in both streams, as the brief says only "under the figure".
//!
//! 1. the words of the contract, in each of its cases; more than ten that do not agree; several figures of one command;
//! 2. without `--checks` nothing of it is printed; a figure without a value has no line about checks;
//! 3. an explanation that fits, a difference that changes, a correction that mends it, a statement that is taken back; as of before
//!    each, what was said then;
//! 4. a class that corrects a movement agrees where its parent does not;
//! 5. a home whose classes name no check.

#![cfg(unix)]

#[path = "support/checks_books.rs"]
mod checks_books;
mod common;
#[path = "support/files_host.rs"]
mod files_host;

use checks_books::*;
use datumesh_core::json::Value;
use datumesh_engine::{Clock, SystemClock};

fn balance(account: &str) -> String {
    of(NS, "ledger/balance", account)
}

fn third() -> String {
    day_call(NS, "ledger/bank_agrees", "1200", 2)
}

// ---- 1. the words -----------------------------------------------------------------------------------------------------------------

/// Word for word, once by hand: what [`Said::exact`] makes is held against these.
#[test]
fn the_words_of_the_contract() {
    let h = Home::new("lck-words");
    let lines = |call: &str| {
        let (out, err) = h.ok(&["get", "--checks", call]);
        words(&out, &err)
    };
    let want = [
        "Not agreed: 1 of 4. 1 not checked, 1 explained.".to_string(),
        r#"  not agreed: local.invalid/ledger/bank_agrees(account: "1200", day: 2026-03-03)"#.to_string(),
    ];
    assert_eq!(lines(&balance("1200")), want);
    assert_eq!(of_1200(NS).exact(), want, "the tests' own words");
    assert_eq!(lines(&balance("1000")), ["Checked: 4 agreed."]);
    assert_eq!(lines(&of(NS, "ledger/turnover", "1200")), ["No check on its way."]);
    assert_eq!(lines(&balance("2000")), ["Explained: 1 of 4."]);
    assert_eq!(lines(&balance("3000")), ["Not checked: 4 of 4."]);
    let day = day_call(NS, "ledger/movement", "1200", 2);
    assert_eq!(lines(&day), ["Not agreed: 1 of 1.".to_string(), want[1].clone()], "nothing else to say");
}

#[test]
fn get_says_what_the_checks_say_in_each_case() {
    let h = Home::new("lck-get");
    for turn in ["first", "again"] {
        h.says(&balance("1200"), "1557", &of_1200(NS), turn);
        h.says(&balance("1000"), "30", &agreed(4), turn);
        h.says(&balance("2000"), "15", &said([3, 1, 0, 0], &[]), turn);
        h.says(&balance("3000"), "8", &said([0, 0, 0, 4], &[]), turn);
        h.says(&of(NS, "year", "1200"), "1599", &said([2, 1, 1, 1], &[third()]), turn);
        h.says(&of(NS, "year", "1000"), "35", &agreed(5), turn);
        h.says(&of(NS, "ledger/turnover", "1200"), "1557", &none(), turn);
        h.says(&day_call(NS, "ledger/bank", "1200", 2), "1250", &none(), turn);
        h.says(&day_call(NS, "ledger/movement", "1200", 0), "100", &agreed(1), turn);
        h.says(&day_call(NS, "ledger/movement", "1200", 1), "250", &said([0, 1, 0, 0], &[]), turn);
        h.says(&day_call(NS, "ledger/movement", "1200", 3), "7", &said([0, 0, 0, 1], &[]), turn);
    }
    // The short names of this machine, and the option after the request.
    let (out, err) = h.ok(&["get", r#"local/ledger("1200").balance()"#, "--checks"]);
    assert_eq!(value_of(&asked(&out)), "1557");
    of_1200(NS).told(&words(&out, &err), "an object's method");
}

/// Twelve do not agree: all are counted, ten are named, ascending.
#[test]
fn ten_are_named_and_all_are_counted() {
    let h = Home::new("lck-ten");
    let accounts = ["x1", "x2", "x3"];
    let mut lines = Vec::new();
    for a in accounts {
        for d in 0..4 {
            lines.push(row(NS, a, d, 1, Some(1)));
            lines.push(bank(NS, a, d, 2));
        }
    }
    h.publish(&lines);
    let source = accounts.map(|a| of(NS, "ledger/balance", a)).join(" + ");
    let sig = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
    h.ok(&["define", "local/three", "--formula", &source, "--signature", sig]);
    let calls: Vec<String> =
        accounts.iter().flat_map(|a| (0..4).map(move |d| day_call(NS, "ledger/bank_agrees", a, d))).collect();
    let want = said([0, 0, 12, 0], &calls);
    assert_eq!(want.exact().len(), 11, "a line and ten calls");
    h.says("local.invalid/three()", "12", &want, "twelve");
}

/// A list has one line for all its members together, and a check that several of them pass counts once.
#[test]
fn a_list_says_once_what_the_checks_of_its_members_say() {
    let h = Home::new("lck-list");
    h.ok(&["define", "local/upto", "--formula", UPTO, "--signature", &upto_sig()]);
    for (list, said) in lists() {
        let (out, err) = h.ok(&["get", "--checks", &list]);
        said.told(&words(&out, &err), &list);
        let (out, err) = h.ok(&["get", &list]);
        silent(&out, &err, &list);
    }
}

/// Several figures of one command: each its own lines, in their order.
#[test]
fn several_figures_each_have_their_own_lines() {
    let h = Home::new("lck-several");
    let calls = [balance("1200"), balance("1000"), of(NS, "ledger/turnover", "1200")];
    let (out, err) = h.ok(&["get", "--checks", &calls[0], &calls[1], &calls[2]]);
    let mut want = of_1200(NS).exact();
    want.extend(agreed(4).exact());
    want.extend(none().exact());
    assert_eq!(words(&out, &err), want, "{out}\n{err}");
}

#[test]
fn calc_says_what_the_checks_of_what_it_reads_say() {
    let h = Home::new("lck-calc");
    let cases = [
        (format!("{} * 2", balance("1200")), "3114", of_1200(NS)),
        (format!("{} + {}", balance("1200"), balance("1000")), "1587", said([5, 1, 1, 1], &[third()])),
        (format!("{} + 0", balance("1000")), "30", agreed(4)),
        (format!("{} + 0", balance("3000")), "8", said([0, 0, 0, 4], &[])),
        (format!("{} + 0", balance("2000")), "15", said([3, 1, 0, 0], &[])),
        (format!("{} + 0", of(NS, "ledger/turnover", "1200")), "1557", none()),
        ("1 + 1".to_string(), "2", none()),
    ];
    let value = |out: &str| {
        let line = out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"));
        common::s(&parse(line), "value")
    };
    for (formula, want, said) in &cases {
        for turn in ["first", "again"] {
            let (out, err) = h.ok(&["calc", "--checks", formula]);
            assert_eq!(value(&out), *want, "{formula}, {turn}: {out}");
            said.told(&words(&out, &err), &format!("{formula}, {turn}"));
        }
        let (out, err) = h.ok(&["calc", formula]);
        assert_eq!(value(&out), *want, "{formula}: {out}");
        silent(&out, &err, formula);
    }
}

#[test]
fn whatif_says_what_the_checks_say_with_its_changes() {
    let h = Home::new("lck-whatif");
    let set_row = |day: usize, v: i64| format!(r#"{NS}/ledger/row(account: "1200", day: {}, n: 1)={v}"#, DAYS[day]);
    let set_bank = |day: usize, v: i64| format!("{}={v}", day_call(NS, "ledger/bank", "1200", day));
    let first = day_call(NS, "ledger/bank_agrees", "1200", 0);
    let second = day_call(NS, "ledger/bank_agrees", "1200", 1);
    let cases = [
        ("a day is mended", vec![set_row(2, 1250)], "1607", said([2, 1, 0, 1], &[])),
        ("a day is broken", vec![set_row(0, 61)], "1558", said([0, 1, 2, 1], &[first, third()])),
        ("an explanation fits no more", vec![set_row(1, 270)], "1577", said([1, 0, 2, 1], &[second, third()])),
        (
            "all is mended",
            vec![set_row(2, 1250), set_row(1, 200), set_bank(3, 7)],
            "1557",
            // 200 - 200 = 0: the second day agrees, whatever was noted.
            agreed(4),
        ),
    ];
    for (what, sets, value, said) in &cases {
        let mut args = vec!["whatif".to_string(), balance("1200")];
        args.extend(sets.iter().flat_map(|s| ["--set".to_string(), s.clone()]));
        let plain: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut asked = plain.clone();
        asked.push("--checks");
        let (out, err) = h.ok(&asked);
        assert!(out.contains(&format!("= {value} as of")), "{what}: {out}");
        said.told(&words(&out, &err), what);
        let (out, err) = h.ok(&plain);
        silent(&out, &err, what);
        h.says(&balance("1200"), "1557", &of_1200(NS), "a scenario is never a fact");
    }
    // Several figures under one change, each with its own.
    let (one, two) = (balance("1200"), balance("1000"));
    let set = set_row(2, 1250);
    let (out, err) = h.ok(&["whatif", &two, &one, &of(NS, "ledger/turnover", "1200"), "--set", &set, "--checks"]);
    let got = words(&out, &err);
    assert_eq!(got.len(), 3, "a line for each: {out}\n{err}");
    agreed(4).told(&got[..1], "the first of several");
    said([2, 1, 0, 1], &[]).told(&got[1..2], "the second of several");
    none().told(&got[2..], "the third of several");
}

/// Without the option a what-if is what it was, to the last line: the label, the change, the closing words, and nothing in the other
/// stream (the released form of the text, `scenario_text`, as `local_052_whatif.rs` reads it). Before the checks were asked and after.
#[test]
fn whatif_without_the_option_gives_exactly_its_old_answer() {
    let h = Home::new("lck-whatif-old");
    let row = format!(r#"{NS}/ledger/row(account: "1200", day: {}, n: 1)"#, DAYS[2]);
    let (set, asof) = (format!("{row}=1250"), SystemClock.now());
    let text = |call: &str, value: &str| {
        format!(
            "Scenario (not a fact): {call} = {value} as of {asof}.\n  with {row} = 1250\nA scenario is labelled: it is never signed or stored.\n"
        )
    };
    let (one, two) = (balance("1200"), balance("1000"));
    let single: [&str; 6] = ["whatif", &one, "--set", &set, "--asof", &asof];
    let several: [&str; 7] = ["whatif", &one, &two, "--set", &set, "--asof", &asof];
    for turn in ["before", "after"] {
        assert_eq!(h.ok(&single), (text(&one, "1607"), String::new()), "{turn}");
        let both = format!("{}{}", text(&one, "1607"), text(&two, "30"));
        assert_eq!(h.ok(&several), (both, String::new()), "{turn}: several");
        let json = [&single[..], &["--json"][..]].concat();
        let (out, err) = h.ok(&json);
        silent(&out, &err, turn);
        assert_eq!((out.lines().count(), err.as_str()), (1, ""), "{turn}: one line of JSON: {out}");
        h.ok(&[&single[..], &["--checks"][..]].concat());
    }
}

/// In JSON the checks stand beside what is printed without them, one for each figure in their order, and nothing else changes. `get`
/// prints the two side by side, the envelope byte for byte as without the option.
#[test]
fn in_json_the_checks_stand_beside_the_answer() {
    let h = Home::new("lck-json");
    let line = |args: &[&str]| -> Vec<Value> {
        let (out, _) = h.ok(args);
        out.lines().filter(|l| l.starts_with('{')).map(parse).collect()
    };
    let (one, two) = (balance("1200"), balance("1000"));
    for call in [&one, &two] {
        let (plain, _) = h.ok(&["get", call]);
        let (out, _) = h.ok(&["get", "--checks", call]);
        assert_eq!(out.lines().count(), 1, "{call}: one line for the request: {out}");
        assert_eq!(asked(&out), plain.trim_end(), "{call}: the envelope is the line without the option");
        let said = if call == &one { of_1200(NS) } else { agreed(4) };
        said.is_member(beside(&parse(out.trim_end()), call), call);
    }
    let formula = format!("{one} * 2");
    let (plain, asked) = (line(&["calc", &formula]), line(&["calc", "--checks", &formula]));
    assert_eq!((plain.len(), asked.len()), (1, 1), "a calculation");
    of_1200(NS).is_member(beside(&asked[0], "a calculation"), "a calculation");
    assert_eq!(less(&asked[0], &["asof", "checks"]), less(&plain[0], &["asof"]), "a calculation");
    let set = format!(r#"{NS}/ledger/row(account: "1200", day: {}, n: 1)=1250"#, DAYS[2]);
    let asof = SystemClock.now();
    let end: [&str; 5] = ["--set", &set, "--asof", &asof, "--json"];
    let mended = said([2, 1, 0, 1], &[]);
    let cases: [(Vec<&str>, Vec<Said>); 2] =
        [(vec![one.as_str()], vec![mended.clone()]), (vec![two.as_str(), one.as_str()], vec![agreed(4), mended])];
    for (calls, want) in &cases {
        let mut args: Vec<&str> = vec!["whatif"];
        args.extend(calls);
        args.extend(end);
        let plain = line(&args);
        args.push("--checks");
        let asked = line(&args);
        assert_eq!((plain.len(), asked.len()), (want.len(), want.len()), "{calls:?}: a line for each");
        for ((plain, asked), want) in plain.iter().zip(&asked).zip(want) {
            want.is_member(beside(asked, "a what-if"), "a what-if");
            assert_eq!(less(asked, &["checks"]), jcs(plain), "{calls:?}: beside it, and nothing else");
        }
    }
}

// ---- 2. nothing without the asking ---------------------------------------------------------------------------------------------------

#[test]
fn without_the_option_nothing_of_it_is_printed_before_and_after_it_was_asked() {
    let h = Home::new("lck-silent");
    let calls =
        [balance("1200"), balance("1000"), of(NS, "year", "1200"), day_call(NS, "ledger/bank_agrees", "1200", 2)];
    let plain = || {
        calls
            .iter()
            .map(|c| {
                let (out, err) = h.ok(&["get", c]);
                silent(&out, &err, c);
                assert_eq!(
                    (out.lines().count(), err.lines().count()),
                    (1, 1),
                    "{c}: the envelope and its line:\n{out}\n{err}"
                );
                (out, err)
            })
            .collect::<Vec<_>>()
    };
    let before = plain();
    for c in &calls {
        let (out, _) = h.ok(&["get", "--checks", c]);
        assert!(value_of(&asked(&out)).len() > 1);
    }
    assert_eq!(plain(), before, "the same words after the checks were asked");
}

#[test]
fn a_figure_without_a_value_has_no_line_about_checks() {
    let h = Home::new("lck-none");
    let source = r#"if local.invalid/ledger/balance(account: account) > 1000 then stop("The balance is too high: ask balance") else local.invalid/ledger/balance(account: account)"#;
    h.ok(&["define", "local/gated", "--formula", source, "--signature", &account_sig()]);
    let gated = of(NS, "gated", "1200");
    let calc = format!("{gated} + 1");
    let set = format!(r#"{NS}/ledger/row(account: "1200", day: {}, n: 1)=1250"#, DAYS[2]);
    let cases: [Vec<&str>; 4] = [
        vec!["get", "--checks", gated.as_str()],
        vec!["calc", "--checks", calc.as_str()],
        vec!["whatif", "--checks", gated.as_str(), "--set", set.as_str()],
        vec!["get", "--checks", r#"local.invalid/ledger/bank(account: "1200", day: 2026-03-04)"#],
    ];
    for args in &cases {
        let (code, out, err) = h.run(args);
        let without: Vec<&str> = args.iter().copied().filter(|a| *a != "--checks").collect();
        let (plain_code, plain_out, plain_err) = h.run(&without);
        assert_ne!(code, 0, "{args:?}: {out}");
        // `get` prints the envelope in its place, alone.
        let want = match args[0] {
            "get" => format!("{{\"envelope\":{}}}\n", plain_out.trim_end()),
            _ => plain_out,
        };
        assert_eq!((code, &out, &err), (plain_code, &want, &plain_err), "{args:?}: as without the option");
        silent(&out, &err, "no figure");
    }
    let (_, out, err) = h.run(&cases[0]);
    assert!(format!("{out}{err}").contains("No figure. The balance is too high: ask balance"), "{out}\n{err}");
    h.says(&of(NS, "gated", "1000"), "30", &agreed(4), "the same formula where it does not stop");
}

// ---- 3. the two sources change ------------------------------------------------------------------------------------------------------------

#[test]
fn an_explanation_holds_for_its_amount_and_a_correction_mends_the_day() {
    let h = Home::new("lck-story");
    let second = day_call(NS, "ledger/movement", "1200", 1);
    let check = day_call(NS, "ledger/bank_agrees", "1200", 1);
    let mut past: Vec<(String, &str, Said)> = Vec::new();
    let mut now = |value: &'static str, said: Said, what: &str| {
        h.says(&second, value, &said, what);
        for (t, value, said) in &past {
            h.says(&format!("{second}?asof={t}"), value, said, &format!("{what}: as of then"));
        }
        past.push((SystemClock.now(), value, said));
    };
    now("250", said([0, 1, 0, 0], &[]), "50 are explained");
    // A row more: 70 differ, and 50 are explained.
    h.publish(&[row(NS, "1200", 1, 2, Some(20))]);
    now("270", said([0, 0, 1, 0], std::slice::from_ref(&check)), "the difference is another");
    h.publish(&[noted(NS, "1200", 1, 70)]);
    now("270", said([0, 1, 0, 0], &[]), "and is explained again");
    // The other source moves, and the figure does not.
    h.publish(&[bank(NS, "1200", 1, 210)]);
    now("270", said([0, 0, 1, 0], std::slice::from_ref(&check)), "60 differ, 70 are explained");
    // Mended, whatever was explained.
    h.publish(&[bank(NS, "1200", 1, 270)]);
    now("270", agreed(1), "the bank was corrected");
    h.publish(&[of_day(NS, "ledger/bank", "1200", 1, None)]);
    now("270", said([0, 0, 0, 1], &[]), "the statement was taken back");
    h.publish(&[bank(NS, "1200", 1, 200), row(NS, "1200", 1, 2, None), noted(NS, "1200", 1, 50)]);
    now("250", said([0, 1, 0, 0], &[]), "as at the beginning");
    h.publish(&[of_day(NS, "ledger/noted", "1200", 1, None)]);
    now("250", said([0, 0, 1, 0], &[check]), "the explanation was taken back");
}

/// Only the checks change, and the figure above is asked: it is held, and what it says is today's.
#[test]
fn a_figure_that_is_held_says_what_its_checks_say_today() {
    let h = Home::new("lck-held");
    let year = of(NS, "year", "1000");
    h.says(&year, "35", &agreed(5), "all agree");
    h.publish(&[bank(NS, "1000", 3, 1)]);
    let last = day_call(NS, "ledger/bank_agrees", "1000", 3);
    h.says(&year, "35", &said([4, 0, 1, 0], std::slice::from_ref(&last)), "a statement of a day without a row");
    h.publish(&[row(NS, "1000", 3, 1, Some(1)), row(NS, "1000", 0, 1, Some(9))]);
    let first = day_call(NS, "ledger/bank_agrees", "1000", 0);
    h.says(&year, "35", &said([4, 0, 1, 0], &[first]), "the sum is 35 as ever, and another day differs");
}

// ---- 4. a class that corrects -----------------------------------------------------------------------------------------------------------------

#[test]
fn a_correction_in_a_class_agrees_where_its_parent_does_not() {
    let h = Home::new("lck-sub");
    let (tax, ledger) = (of(NS, "tax_ledger/balance", "1200"), balance("1200"));
    let own = |d: usize| day_call(NS, "tax_ledger/bank_agrees", "1200", d);
    h.says(&tax, "1557", &said([1, 1, 1, 1], &[own(2)]), "nothing is corrected yet: the class's own check");
    h.publish(&[of_day(NS, "tax_ledger/correction", "1200", 2, Some(50))]);
    h.says(&day_call(NS, "tax_ledger/movement", "1200", 2), "1250", &agreed(1), "corrected");
    h.says(&day_call(NS, "ledger/movement", "1200", 2), "1200", &said([0, 0, 1, 0], &[third()]), "the parent's");
    h.says(&tax, "1607", &said([2, 1, 0, 1], &[]), "the balance");
    h.says(&ledger, "1557", &of_1200(NS), "the parent's balance");
    h.publish(&[of_day(NS, "tax_ledger/correction", "1200", 2, Some(49))]);
    h.says(&tax, "1606", &said([1, 1, 1, 1], &[own(2)]), "a wrong correction");
}

// ---- 5. no check in the home --------------------------------------------------------------------------------------------------------------------

#[test]
fn a_home_without_any_check_answers_as_before() {
    let h = Home::empty("lck-bare", false);
    h.publish(&cells(NS));
    for (call, value) in [(balance("1200"), "1557"), (of(NS, "year", "1000"), "35")] {
        let (out, err) = h.ok(&["get", &call]);
        silent(&out, &err, &call);
        assert_eq!(value_of(&out), value);
        h.says(&call, value, &none(), "asked: there is none");
    }
    let (out, err) = h.ok(&["calc", "--checks", &format!("{} + 0", balance("1200"))]);
    none().told(&words(&out, &err), "a calculation");
    // A check that comes later is on the way from then on, and changes no receipt.
    let receipt = |out: &str| jcs(parse(out.lines().next().unwrap()).get("receipt").unwrap());
    let (before, _) = h.ok(&["get", &balance("1200")]);
    let file = h.dir.path().join("ledger.json");
    std::fs::write(&file, ledger(NS, true)).unwrap();
    let then = SystemClock.now();
    h.ok(&["define", "local/ledger", "--class", &file.to_string_lossy()]);
    h.says(&balance("1200"), "1557", &of_1200(NS), "the class has a check now");
    h.says(&format!("{}?asof={then}", balance("1200")), "1557", &none(), "as of before it had none");
    assert_eq!(receipt(&h.ok(&["get", &balance("1200")]).0), receipt(&before), "the receipt is the one it was");
}

/// A class whose check is not one is refused, by its code, and the class stays as it was.
#[test]
fn a_class_with_a_check_that_is_none_is_refused() {
    let h = Home::empty("lck-define", true);
    let good = ledger(NS, true);
    for (by, code) in [
        (r#"{"movement": ["bank"]}"#, "E_CLASS_MEMBER"),
        (r#"{"balance": ["bank_agrees"]}"#, "E_CLASS_MEMBER"),
        (r#"{"movement": ["nobody"]}"#, "E_CLASS_MEMBER"),
        ("{}", "E_SCHEMA"),
    ] {
        let file = h.dir.path().join("bad.json");
        std::fs::write(&file, good.replace(r#"{"movement": ["bank_agrees"]}"#, by)).unwrap();
        let (code_, out, err) = h.run(&["define", "local/ledger", "--class", &file.to_string_lossy()]);
        assert_ne!(code_, 0, "{by}: {out}");
        assert!(err.contains(code), "{by}: {code}: {err}");
    }
    let (out, _) = h.ok(&["describe", "local/ledger"]);
    assert!(out.contains(r#""checked_by":{"movement":["bank_agrees"]}"#), "describe shows them: {out}");
    let (out, _) = h.ok(&["describe", "local/tax_ledger"]);
    assert!(out.contains(r#""checked_by":{"movement":["bank_agrees"]}"#), "and what a class inherits: {out}");
}
