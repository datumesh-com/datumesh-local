//! `datumesh warm <file> --day <date> --dry-run`: the expander (BRIEF-warm-up-stage1.md, section 3, cases 1 to 12; no network, a home
//! with a few recorded cells; written from the brief before the source). The brief gives the file's members and what the
//! command prints, but not every form; each test marks what it had to choose as OPEN. Common OPEN points:
//! * `back` is written as a string, "2 years", "400 days", "3 months" (the design says "2 years", "400 days");
//! * the range of `back` counted from `--day` D is the half-open (D - back, D]: so back "2 years" from 2024-12-31 is 731 days
//!   (the leap day in it) and back "1 year" has 12 month ends (case 2). An inclusive start would give 732 and 13;
//! * the answer of `--dry-run` is the last JSON line of standard output, `{"figures": [{"name", "method", "objects": [last keys],
//!   "dates": [days ascending], "args": {...}}]}`, the export's form (tools/README-export.md) with everything written out; an entry
//!   with no day left has `"dates": []`;
//! * an entry's `dates` is a day rule name (or an object, argument name to day rule name); `objects` is "all", {"has_value": m},
//!   {"where": m, "is": v}, or a list of last keys;
//! * period rules fill the arguments named in the rule's `args` (default "from" and "to"): ONE ENTRY for each period, named
//!   `<name>, <from> to <to>`, with `from` and `to` in its `args` as lists of one; a view argument fixed once (`fixed`) is an
//!   `args` list of one;
//! * an error (bad file, unknown member, unknown name, a cycle, a missing --day) is exit 2 with the names in standard error.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "warm_support/mod.rs"]
mod support;

use support::*;

const D: &str = "2024-12-31";

fn accounts() -> Vec<(&'static str, &'static str, bool, i64)> {
    vec![("a1", "x", true, 5), ("a2", "y", false, 7), ("a3", "x", false, 0)]
}

fn bal(extra: &str) -> String {
    format!(r#"{{"form": "warm-up/1", {extra}}}"#)
}

fn one_entry(days: &str, dates: &str, rest: &str) -> String {
    bal(&format!(
        r#""days": {{{days}}}, "figures": [{{"name": "e", "method": "{ACCT}/balance", "objects": ["a1"], "dates": {dates}{rest}}}]"#
    ))
}

fn dates_of(h: &Home, file: &str, day: &str) -> Vec<String> {
    let (code, list, err) = h.list(file, day, &[]);
    assert_eq!(code, 0, "{err}");
    strings(entry(&entries(&list), "e").get("dates"))
}

// 1 --------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_1_every_day_back_two_years_is_731_days_ascending_ending_at_the_day() {
    let h = home("warm-c1", &accounts(), 0);
    let f = one_entry(r#""daily": {"every": "day", "back": "2 years"}"#, r#""daily""#, "");
    let ds = dates_of(&h, &f, D);
    assert_eq!(ds.len(), 731, "OPEN: half-open range, the leap day of 2024 is in it");
    assert_eq!(ds.last().map(String::as_str), Some(D));
    assert_eq!(ds.first().map(String::as_str), Some("2023-01-01"));
    let mut sorted = ds.clone();
    sorted.sort();
    assert_eq!(ds, sorted);
}

// 2 --------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_2_the_last_day_of_each_month_back_a_year_includes_29_february() {
    let h = home("warm-c2", &accounts(), 0);
    let f = one_entry(r#""ends": {"day_of_month": "last", "back": "1 year"}"#, r#""ends""#, "");
    let ds = dates_of(&h, &f, D);
    let want: Vec<String> = [
        "2024-01-31",
        "2024-02-29",
        "2024-03-31",
        "2024-04-30",
        "2024-05-31",
        "2024-06-30",
        "2024-07-31",
        "2024-08-31",
        "2024-09-30",
        "2024-10-31",
        "2024-11-30",
        "2024-12-31",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(ds, want);
}

// 3 --------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_3_the_fifth_of_march_june_september_and_december() {
    let h = home("warm-c3", &accounts(), 0);
    let f = one_entry(r#""q": {"day_of_month": 5, "month_of_year": [3, 6, 9, 12], "back": "1 year"}"#, r#""q""#, "");
    assert_eq!(dates_of(&h, &f, D), ["2024-03-05", "2024-06-05", "2024-09-05", "2024-12-05"]);
    // a short month uses its last day: the 31st of every month of 2024 H1 (February has 29)
    let g = one_entry(r#""r": {"day_of_month": 31, "month_of_year": [2, 4], "back": "1 year"}"#, r#""r""#, "");
    assert_eq!(dates_of(&h, &g, D), ["2024-02-29", "2024-04-30"]);
}

// 4 --------------------------------------------------------------------------------------------------------------------------

/// OPEN: which periods a range holds: here, those whose last day lies in the range. Quarters of 3 months from February are
/// Feb to Apr, May to Jul, Aug to Oct, Nov to Jan; back 1 year from 2024-12-31 holds the ones ending 2024-01-31 (Nov 2023 to
/// Jan 2024), 2024-04-30, 2024-07-31 and 2024-10-31. `--dry-run` is in the export's existing form: ONE ENTRY for each period, named
/// `<name>, <from> to <to>`, with `from` and `to` in its `args` as lists of one (no pairing is needed).
#[test]
fn case_4_periods_of_three_months_from_february() {
    let h = home("warm-c4", &accounts(), 0);
    let f = bal(&format!(
        r#""periods": {{"qtr": {{"every_months": 3, "from_month": 2, "back": "1 year"}}}}, "figures": [{{"name": "e", "method": "{ACCT}/span", "objects": ["a1"], "args": {{"p": {{"periods": "qtr"}}}}}}]"#
    ));
    let (code, list, err) = h.list(&f, D, &[]);
    assert_eq!(code, 0, "{err}");
    let es = entries(&list);
    let names: Vec<String> = es.iter().map(|e| text_of(e.get("name"))).collect();
    assert_eq!(
        names,
        [
            "e, 2023-11-01 to 2024-01-31",
            "e, 2024-02-01 to 2024-04-30",
            "e, 2024-05-01 to 2024-07-31",
            "e, 2024-08-01 to 2024-10-31"
        ],
        "{}",
        jcs(&list)
    );
    for (e, (from, to)) in es.iter().zip([
        ("2023-11-01", "2024-01-31"),
        ("2024-02-01", "2024-04-30"),
        ("2024-05-01", "2024-07-31"),
        ("2024-08-01", "2024-10-31"),
    ]) {
        let args = e.get("args").cloned().unwrap_or(json_null());
        assert_eq!(strings(args.get("from")), [from], "{}", jcs(&list));
        assert_eq!(strings(args.get("to")), [to], "{}", jcs(&list));
    }
}

/// A period rule with no period in the range gives no entry and the note "entry X: nothing to ask: no period of its rule ends in
/// the range": a rule of 12 months from December ends on 30 November, outside (2024-11-30, 2024-12-31].
#[test]
fn case_4b_a_period_rule_with_no_period_in_the_range_gives_no_entry_and_a_note() {
    let h = home("warm-c4b", &accounts(), 0);
    let f = bal(&format!(
        r#""periods": {{"yr": {{"every_months": 12, "from_month": 12, "back": "1 month"}}}}, "figures": [{{"name": "e", "method": "{ACCT}/span", "objects": ["a1"], "args": {{"p": {{"periods": "yr"}}}}}}]"#
    ));
    let (code, list, err) = h.list(&f, D, &[]);
    assert_eq!(code, 0, "{err}");
    assert!(entries(&list).is_empty(), "{}", jcs(&list));
    assert!(err.contains("entry e: nothing to ask: no period of its rule ends in the range"), "{err}");
}

fn json_null() -> datumesh_core::json::Value {
    datumesh_core::json::Value::Null
}

fn jcs(v: &datumesh_core::json::Value) -> String {
    String::from_utf8_lossy(&v.to_jcs()).into_owned()
}

// 5 --------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_5_given_by_a_method_sorted_unique_and_in_range_only() {
    let h = home("warm-c5", &accounts(), 0);
    // `local/fy` records 2023-06-30, 2024-06-30, 2025-06-30 (ids 3, 1, 2): back 2 years from 2025-12-31 is (2023-12-31, ...]
    let f = one_entry(r#""fy": {"given_by": "local.invalid/fy", "back": "2 years"}"#, r#""fy""#, "");
    assert_eq!(dates_of(&h, &f, "2025-12-31"), ["2024-06-30", "2025-06-30"]);
}

// 6 --------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_6_not_before_leaves_earlier_days_out_and_an_empty_entry_is_listed_empty() {
    let h = home("warm-c6", &accounts(), 0);
    // `local/begin` is 2024-12-01
    let f = bal(&format!(
        r#""not_before": "local.invalid/begin", "days": {{"all": {{"every": "day", "back": "2 years"}}, "feb": {{"day_of_month": "last", "month_of_year": [2], "back": "1 year"}}}},
        "figures": [{{"name": "e", "method": "{ACCT}/balance", "objects": ["a1"], "dates": "all"}},
                    {{"name": "empty", "method": "{ACCT}/balance", "objects": ["a1"], "dates": "feb"}}]"#
    ));
    let (code, list, err) = h.list(&f, D, &[]);
    assert_eq!(code, 0, "an entry with no day left is not an error: {err}");
    let es = entries(&list);
    let ds = strings(entry(&es, "e").get("dates"));
    assert_eq!((ds.first().map(String::as_str), ds.len()), (Some("2024-12-01"), 31));
    assert!(strings(entry(&es, "empty").get("dates")).is_empty(), "listed empty: {}", jcs(&list));
}

// 7 --------------------------------------------------------------------------------------------------------------------------

fn objects_of(h: &Home, objects: &str) -> (i32, Vec<String>, String) {
    let f = bal(&format!(
        r#""days": {{"d": {{"every": "day", "back": "1 day"}}}}, "figures": [{{"name": "e", "method": "{ACCT}/balance", "objects": {objects}, "dates": "d"}}]"#
    ));
    let (code, list, err) = h.list(&f, D, &[]);
    // an error (exit 2) has no list: no objects, and the caller asserts the code and the text
    let es = entries(&list);
    let objects = if code == 0 && !es.is_empty() { strings(entry(&es, "e").get("objects")) } else { Vec::new() };
    (code, objects, err)
}

/// The accounts: a1 (cat x, flag true, size 5), a2 (y, false, 7), a3 (x, false, no size cell).
#[test]
fn case_7_objects_all_has_where_and_a_list() {
    let h = home("warm-c7", &accounts(), 0);
    assert_eq!(objects_of(&h, r#""all""#).1, ["a1", "a2", "a3"]);
    assert_eq!(objects_of(&h, &format!(r#"{{"has_value": "{ACCT}/size"}}"#)).1, ["a1", "a2"]);
    assert_eq!(objects_of(&h, &format!(r#"{{"where": "{ACCT}/cat", "is": "x"}}"#)).1, ["a1", "a3"], "a string");
    assert_eq!(objects_of(&h, &format!(r#"{{"where": "{ACCT}/size", "is": 7}}"#)).1, ["a2"], "a number");
    assert_eq!(objects_of(&h, &format!(r#"{{"where": "{ACCT}/flag", "is": true}}"#)).1, ["a1"], "a boolean");
    assert_eq!(objects_of(&h, r#"["a3", "a1"]"#).1, ["a1", "a3"], "OPEN: a list of last keys, listed in key order");
    let (code, _, err) = objects_of(&h, &format!(r#"{{"has_value": "{ACCT}/nope"}}"#));
    assert_eq!(code, 2, "an unknown method is an error");
    assert!(err.contains("nope"), "naming it: {err}");
}

// 8 --------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_8_args_make_the_product_of_the_lists_and_periods_fill_from_and_to() {
    let h = home("warm-c8", &accounts(), 0);
    let f = bal(&format!(
        r#""days": {{"d": {{"every": "day", "back": "1 day"}}}}, "figures": [{{"name": "e", "method": "{ACCT}/scaled", "objects": ["a1"], "dates": "d", "args": {{"factor": [2, 3], "offset": [0, 10]}}}}]"#
    ));
    let (code, list, err) = h.list(&f, D, &[]);
    assert_eq!(code, 0, "{err}");
    let e = entries(&list);
    let args = entry(&e, "e").get("args").cloned().unwrap();
    // the product keeps its meaning: the two lists as written in the file (names sorted), not expanded into columns
    assert_eq!(strings(args.get("factor")), ["2", "3"], "{}", jcs(&list));
    assert_eq!(strings(args.get("offset")), ["0", "10"], "{}", jcs(&list));
}

// 9 --------------------------------------------------------------------------------------------------------------------------

fn two_entries(after_a: &str, after_b: &str) -> String {
    bal(&format!(
        r#""days": {{"d": {{"every": "day", "back": "1 day"}}}}, "figures": [
        {{"name": "a", "method": "{ACCT}/moves", "objects": ["a1"], "dates": "d"{after_a}}},
        {{"name": "b", "method": "{ACCT}/moves", "objects": ["a1"], "dates": "d"{after_b}}}]"#
    ))
}

#[test]
fn case_9_after_orders_a_cycle_and_an_unknown_name_are_errors() {
    let h = home("warm-c9", &accounts(), 0);
    // a after b: b is listed first
    let (code, list, err) = h.list(&two_entries(r#", "after": ["b"]"#, ""), D, &[]);
    assert_eq!(code, 0, "{err}");
    let names: Vec<String> = entries(&list).iter().map(|e| text_of(e.get("name"))).collect();
    assert_eq!(names, ["b", "a"]);
    // a cycle: both names in the error
    let (code, _, err) = h.list(&two_entries(r#", "after": ["b"]"#, r#", "after": ["a"]"#), D, &[]);
    assert_eq!(code, 2);
    assert!(err.contains('a') && err.contains('b') && err.to_lowercase().contains("cycle"), "{err}");
    // an unknown name
    let (code, _, err) = h.list(&two_entries(r#", "after": ["zz"]"#, ""), D, &[]);
    assert_eq!(code, 2);
    assert!(err.contains("zz"), "{err}");
}

// 10 -------------------------------------------------------------------------------------------------------------------------

/// `snap` reads `balance`; written first in the file, it is listed after the entry of `balance`, without "after".
#[test]
fn case_10_an_entry_whose_method_reads_another_entrys_method_comes_after_it() {
    let h = home("warm-c10", &accounts(), 0);
    let f = bal(&format!(
        r#""fixed": {{"stood": "2099-12-31"}}, "days": {{"d": {{"every": "day", "back": "1 day"}}}}, "figures": [
        {{"name": "snapshot", "method": "{ACCT}/snap", "objects": ["a1"], "dates": "d"}},
        {{"name": "balance", "method": "{ACCT}/balance", "objects": ["a1"], "dates": "d"}}]"#
    ));
    let (code, list, err) = h.list(&f, D, &[]);
    assert_eq!(code, 0, "{err}");
    let names: Vec<String> = entries(&list).iter().map(|e| text_of(e.get("name"))).collect();
    assert_eq!(names, ["balance", "snapshot"]);
    // the argument fixed once is an `args` list of one
    let args = entry(&entries(&list), "snapshot").get("args").cloned().unwrap_or(json_null());
    assert_eq!(strings(args.get("stood")), ["2099-12-31"], "{}", jcs(&list));
}

// 11 -------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_11_an_unknown_member_a_wrong_form_and_a_missing_day_are_exit_2() {
    let h = home("warm-c11", &accounts(), 0);
    let ok = one_entry(r#""d": {"every": "day", "back": "1 day"}"#, r#""d""#, "");
    let (code, _, err) = h.warm(&ok.replace("warm-up/1", "warm-up/2"), D, &["--dry-run"]);
    assert_eq!(code, 2, "a wrong form: {err}");
    let (code, _, err) = h.warm(&ok.replacen("\"days\"", "\"daze\": 1, \"days\"", 1), D, &["--dry-run"]);
    assert_eq!(code, 2, "an unknown member: {err}");
    assert!(err.contains("daze"), "names it: {err}");
    let (code, _, err) = h.warm(&ok, "", &["--dry-run"]);
    assert_eq!(code, 2, "a missing --day: {err}");
    // an unknown member inside an entry and inside a day rule
    let (code, _, _) = h.warm(&ok.replace("\"objects\"", "\"objekts\""), D, &["--dry-run"]);
    assert_eq!(code, 2);
    let (code, _, _) = h.warm(&ok.replace("\"every\": \"day\"", "\"every\": \"day\", \"extra\": 1"), D, &["--dry-run"]);
    assert_eq!(code, 2);
}

// 12 -------------------------------------------------------------------------------------------------------------------------

/// `--dry-run` equals a golden file (tests/warm_golden/list_basic.json: the form chosen above; the implementer's form wins and the
/// file is then regenerated by the implementer, with the reviewer's approval), and the export script's reader accepts it (the
/// other half is in the browser worktree: tests/warm_list.test.py).
#[test]
fn case_12_list_output_equals_the_golden_file() {
    let h = home("warm-c12", &accounts(), 0);
    let f = bal(&format!(
        r#""days": {{"q": {{"day_of_month": 5, "month_of_year": [3, 6, 9, 12], "back": "1 year"}}}}, "figures": [{{"name": "bal", "method": "{ACCT}/balance", "objects": "all", "dates": "q"}}]"#
    ));
    let (code, out, err) = h.warm(&f, D, &["--dry-run"]);
    assert_eq!(code, 0, "{err}");
    let last = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/warm_golden/list_basic.json"),
    )
    .expect("the golden file");
    assert_eq!(last.trim(), golden.trim(), "--dry-run output");
}

/// The number of questions of a `--dry-run`: for each entry the objects times the days (one when it has no day argument) times the
/// product of the lengths of its `args` lists. The browser worktree's `warm_list.test.py` counts a list the same way; here the
/// periods file of case 4 asks 4 questions (4 entries, one object, no day, lists of one).
#[test]
fn case_4c_the_questions_of_a_list_with_periods_are_counted_as_the_export_counts_them() {
    let h = home("warm-c4c", &accounts(), 0);
    let f = bal(&format!(
        r#""periods": {{"qtr": {{"every_months": 3, "from_month": 2, "back": "1 year"}}}}, "figures": [{{"name": "e", "method": "{ACCT}/span", "objects": ["a1"], "args": {{"p": {{"periods": "qtr"}}}}}}]"#
    ));
    let (code, list, err) = h.list(&f, D, &[]);
    assert_eq!(code, 0, "{err}");
    let total: usize = entries(&list)
        .iter()
        .map(|e| {
            let objects = array(e.get("objects")).len();
            let days = array(e.get("dates")).len().max(1);
            let product: usize = match e.get("args") {
                Some(datumesh_core::json::Value::Object(m)) => {
                    m.iter().map(|(_, v)| array(Some(v)).len().max(1)).product()
                }
                _ => 1,
            };
            objects * days * product
        })
        .sum();
    assert_eq!(total, 4, "{}", jcs(&list));
}
