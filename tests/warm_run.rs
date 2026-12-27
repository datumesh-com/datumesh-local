//! `datumesh warm <file> --day <date>`: the run (BRIEF-warm-up-stage1.md, section 3, cases 13 to 25; a small home, a few hundred
//! cells; written from the brief before the source). The brief fixes the command, the end line on standard output
//! (`{"warm": {"entries", "asked", "made", "found", "failed", "hit_step_limit", "parts", "seconds", "peak_memory_mb"},
//! "failures": [{"entry", "cell", "reason"}]}`) and the exit codes (0 nothing failed and no entry hit the limit, 1 some figure
//! failed or hit it, 2 a bad file or usage). Forms the brief leaves open are marked OPEN in the test that needs them; the same
//! OPEN points as `warm_expander.rs` hold for the file's forms (`back` as "30 days", the half-open range, `dates`, `objects`).
//! The FUEL numbers are guesses (what a figure costs in steps is the engine's): they are meant to be tuned once by running; the
//! test says what each number must achieve. The configuration member `fuel` is written to the home's config.json (OPEN: the brief
//! also names the environment variable DATUMESH_FUEL).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "warm_support/mod.rs"]
mod support;

use datumesh_core::json::Value;
use support::*;

const DAY: &str = "2026-01-30";

fn accounts() -> Vec<(&'static str, &'static str, bool, i64)> {
    vec![("a1", "x", true, 5), ("a2", "y", false, 7)]
}

/// An entry asking `method` for the accounts `objects` over `back` (counted from --day).
fn file(entries: &[(&str, &str, &str, &str)], back: &str) -> String {
    let es: Vec<String> = entries
        .iter()
        .map(|(name, method, objects, extra)| {
            format!(r#"{{"name": "{name}", "method": "{ACCT}/{method}", "objects": {objects}, "dates": "d"{extra}}}"#)
        })
        .collect();
    format!(
        r#"{{"form": "warm-up/1", "days": {{"d": {{"every": "day", "back": "{back}"}}}}, "figures": [{}]}}"#,
        es.join(", ")
    )
}

fn failures(end: &Value) -> Vec<Value> {
    array(end.get("failures"))
}

/// The balance of an account on the (n+1)th day of 2026: the sum of the moves `i % 7 + 1` (times 1 or 2) for i in 0..=n.
fn balance_at(n: usize, k: i64) -> i64 {
    (0..=n as i64).map(|i| (i % 7 + 1) * k).sum()
}

fn balance_request(account: &str, day: &str) -> String {
    format!("{ACCT}({account}).balance({day})")
}

// 13 -------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_13_a_cold_run_makes_every_figure_and_the_same_run_again_finds_them_all() {
    let h = home("warm-c13", &accounts(), 40);
    let f = file(&[("bal", "balance", r#""all""#, "")], "30 days");
    let (code, out, err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    let end = end_line(&out);
    assert_eq!(
        (num(&end, "asked"), num(&end, "made"), num(&end, "found"), num(&end, "failed")),
        (60, 60, 0, 0),
        "{out}"
    );
    let (code, out, err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    let end = end_line(&out);
    assert_eq!((num(&end, "made"), num(&end, "found")), (0, 60), "no new stored version: {out}");
    // and the figures are right
    assert_eq!(h.get_value(&balance_request("a1", DAY)), Some(balance_at(29, 1).to_string()));
    assert_eq!(h.get_value(&balance_request("a2", DAY)), Some(balance_at(29, 2).to_string()));
}

// 14 -------------------------------------------------------------------------------------------------------------------------

/// A small test limit: a range is halved until it fits (`parts` is more than one), every figure is made, nothing hit the limit,
/// and the values equal those of one unbounded ask (computed here in integers). FUEL: must be small enough that the 30 days of a
/// chain asked as one question reach it, and large enough that one day alone fits; tune once. "A part that stopped stored
/// nothing" is not observable from outside and is not tested.
#[cfg(feature = "test-switches")]
#[test]
fn case_14_a_small_limit_halves_the_range_and_the_values_are_the_same() {
    let h = home("warm-c14", &accounts(), 40);
    h.set_fuel(3_000);
    let f = file(&[("bal", "balance", r#""all""#, "")], "30 days");
    let (code, out, err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    let end = end_line(&out);
    assert!(num(&end, "parts") > 1, "halved: {out}");
    assert_eq!((num(&end, "made"), num(&end, "failed")), (60, 0), "{out}");
    assert!(array(end.get("warm").and_then(|w| w.get("hit_step_limit"))).is_empty(), "{out}");
    for n in [0usize, 9, 29] {
        let day = day_n(n);
        assert_eq!(h.get_value(&balance_request("a1", &day)), Some(balance_at(n, 1).to_string()), "{day}");
    }
}

// 15 -------------------------------------------------------------------------------------------------------------------------

/// One figure over the limit even alone: listed under `hit_step_limit`, with the text that says to ask it in parts (OPEN: the words; the
/// test looks for "parts"); the rest goes on; exit 1. FUEL 5: too small for any computed figure; `moves` (stored) needs none.
#[cfg(feature = "test-switches")]
#[test]
fn case_15_a_figure_over_the_limit_even_alone_is_listed_and_the_rest_goes_on() {
    let h = home("warm-c15", &accounts(), 40);
    h.set_fuel(5);
    let f = file(&[("bal", "balance", r#"["a1"]"#, ""), ("light", "moves", r#"["a1"]"#, "")], "3 days");
    let (code, out, _err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 1, "{out}");
    let end = end_line(&out);
    let hits: Vec<String> =
        array(end.get("warm").and_then(|w| w.get("hit_step_limit"))).iter().map(|x| text_of(Some(x))).collect();
    assert!(hits.iter().any(|h| h.contains("bal")), "the entry is listed: {out}");
    assert!(out.contains("parts"), "the text says to ask it in parts: {out}");
    assert!(num(&end, "made") + num(&end, "found") >= 3, "the rest (light) went on: {out}");
}

// 16 -------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_16_a_faulting_figure_is_listed_with_its_reason_and_the_rest_goes_on() {
    let h = home("warm-c16", &accounts(), 40);
    let f = file(&[("bad", "divz", r#"["a1"]"#, ""), ("good", "balance", r#"["a1"]"#, "")], "3 days");
    let (code, out, _err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 1, "{out}");
    let end = end_line(&out);
    let fs = failures(&end);
    assert_eq!(fs.len(), 3, "{out}");
    for x in &fs {
        assert_eq!(text_of(x.get("entry")), "bad");
        assert!(text_of(x.get("reason")).contains("DIV_ZERO"), "{out}");
        assert!(text_of(x.get("cell")).contains("divz"), "the full call: {out}");
    }
    assert_eq!(num(&end, "made"), 3, "the good entry went on: {out}");
}

// 17 -------------------------------------------------------------------------------------------------------------------------

/// A chain of 400 days completes under a limit that stops one single ask of its last day. FUEL 3000: the balance of day 400 asked
/// cold reads 400 days (far over); asked in ascending order each day reads the one before, which is found. Tune once.
#[cfg(feature = "test-switches")]
#[test]
fn case_17_a_chain_of_400_days_completes_under_a_limit_that_stops_one_ask_of_its_last_day() {
    let h = home("warm-c17", &[("a1", "x", true, 5)], 400);
    h.set_fuel(3_000);
    // the single ask of the last day alone is stopped
    assert_eq!(h.get_value(&balance_request("a1", &day_n(399))), None, "one ask of the last day reaches the limit");
    let f = file(&[("bal", "balance", r#"["a1"]"#, "")], "400 days");
    let (code, out, err) = h.warm(&f, "2027-02-04", &[]);
    assert_eq!(code, 0, "{err}{out}");
    let end = end_line(&out);
    assert_eq!((num(&end, "asked"), num(&end, "failed")), (400, 0), "{out}");
    assert_eq!(h.get_value(&balance_request("a1", &day_n(399))), Some(balance_at(399, 1).to_string()));
}

// 18 -------------------------------------------------------------------------------------------------------------------------

/// After one recorded change (the move of 2026-01-20 of a1 gets a new version): the values are correct, and figures that did not
/// change are found, not made (OPEN: "where the form allows it": the days before the change are asked in ascending order and the
/// store keeps them; days after are made again).
#[test]
fn case_18_after_one_recorded_change_the_values_are_right_and_the_earlier_days_are_found() {
    let h = home("warm-c18", &[("a1", "x", true, 5)], 40);
    let f = file(&[("bal", "balance", r#"["a1"]"#, "")], "30 days");
    let (code, _, err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    // record a changed move for 2026-01-20 (index 19: was 19 % 7 + 1 = 6, now 106) at a later instant
    let later = "2026-12-02T10:00:00.000000Z";
    let line = cell(
        "local/acct/moves",
        &[("account", "string", "a1"), ("day", "date", "2026-01-20")],
        "number",
        "106",
        "CC0-1.0",
    )
    .replace(T_PUB, later);
    let mut c = datumesh_local::Config::in_dir(&h.path).unwrap();
    c.offline = true;
    let clock = common::ManualClock::new(later);
    let r = datumesh_local::Resolver::open_with_clock(c, clock).unwrap();
    r.publish(&common::jsonl(&h.tmp, "change.jsonl", &[&line])).unwrap_or_else(|e| panic!("{e:?}"));
    drop(r);
    let (code, out, err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    let end = end_line(&out);
    assert!(num(&end, "found") >= 19, "the days before the change are found: {out}");
    assert!(num(&end, "made") >= 1 && num(&end, "made") <= 11, "the days from the change are made: {out}");
    assert_eq!(h.get_value(&balance_request("a1", DAY)), Some((balance_at(29, 1) + 100).to_string()));
}

/// Without the cargo feature `test-switches` (the default and release builds) the member `fuel` does not exist: a home whose
/// config.json has it is refused, by any command (here `warm` and `get`), non-zero, the message naming the member.
#[cfg(not(feature = "test-switches"))]
#[test]
fn the_fuel_member_is_refused_without_the_test_switches_feature() {
    let h = home("warm-nofuel", &accounts(), 3);
    h.set_fuel(10);
    let f = file(&[("bal", "balance", r#"["a1"]"#, "")], "2 days");
    let (code, _out, err) = h.warm(&f, DAY, &[]);
    assert_ne!(code, 0, "{err}");
    assert!(err.contains("fuel"), "the message names the member: {err}");
    assert_eq!(h.get_value(&balance_request("a1", "2026-01-02")), None, "any command refuses");
}

/// A view argument left out takes its declared default (the planner's rule of 25 Dec). (a) A literal default (a far date written in
/// the signature) is one fixed value, recorded in the canonical call: the entry does not name `stood`, and the figures are found
/// with that value in their canonical call. (b) A default of the asof is a new name every day: warm refuses the entry, exit 2,
/// with the argument's name in the error.
#[test]
fn a_view_argument_left_out_takes_its_literal_default_and_an_asof_default_is_refused() {
    let h = home_with_defaults("warm-default", &accounts(), 10);
    let d = "local.invalid/dflts";
    let entry = |name: &str, m: &str| {
        format!(
            r#"{{"form": "warm-up/1", "days": {{"d": {{"every": "day", "back": "3 days"}}}}, "figures": [{{"name": "{name}", "method": "{d}/{m}", "objects": ["a1"], "dates": "d"}}]}}"#
        )
    };
    let lit = entry("lit", "dflt");
    let (code, out, err) = h.warm(&lit, "2026-01-05", &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(num(&end_line(&out), "made"), 3, "{out}");
    let (code, out, _) = h.warm(&lit, "2026-01-05", &[]);
    assert_eq!(code, 0);
    assert_eq!((num(&end_line(&out), "made"), num(&end_line(&out), "found")), (0, 3), "{out}");
    // the canonical call holds the default value: asked with it, the figure is the kept one
    assert!(h.get_value(&format!("{d}(a1).dflt(2026-01-05, 2099-12-31)")).is_some());
    let (code, _, err) = h.warm(&entry("asofd", "asofd"), "2026-01-05", &[]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("stood"), "names the argument: {err}");
}

// 19 and 20 ------------------------------------------------------------------------------------------------------------------

fn peer_home(label: &str, up: &common::Upstream) -> Home {
    let h = home(label, &[], 0);
    let p = h.path.join("config.json");
    let mut v = read_config(&p);
    if let Value::Object(m) = &mut v {
        m.retain(|(k, _)| k != "peers" && k != "offline");
        m.push((
            "peers".to_string(),
            datumesh_core::json::parse(format!(r#"{{"{}": "{}"}}"#, common::HOST, up.origin).as_bytes()).unwrap(),
        ));
    }
    std::fs::write(&p, v.to_jcs()).unwrap();
    h
}

/// OPEN: `date` of the test mesh's `fx_pair/rate` is a valid-time date argument, not marked `view`: whether `dates` applies to
/// it is not said by the brief; this test assumes it does. The keys: `keys` fixes `base`, `objects` lists the `quote`.
fn fx_file(quotes: &str) -> String {
    format!(
        r#"{{"form": "warm-up/1", "keys": {{"base": "EUR"}}, "days": {{"d": {{"every": "day", "back": "1 day"}}}},
        "figures": [{{"name": "fx", "method": "{}", "objects": {quotes}, "dates": "d"}}]}}"#,
        common::PAIR_CLASS.to_string() + "/rate"
    )
}

/// A restricted-licence input: the entry is reported failed with the licence reason, the rest goes on. A STORED restricted cell is
/// delivered and held ("the licence binds computation, not delivery": the config's own comment), so asking it succeeds; what is
/// refused is a COMPUTATION over it. So the entry asks a COMPUTED local method, `local/fxc/r`, `if rate > 0 then 1 else 0` over the foreign (unit-free, since the foreign rate's unit is per-base-in-quote and the method returns 1)
/// `fx_pair/rate(base, date, quote)`; EUR/NOK is restricted (`common::RESTRICTED`), EUR/GBP is open. The gate refuses NOK's figure
/// (unlicensed, or not accepted: the reason names the licence: the test looks for "licen"); GBP's is made; exit 1.
#[test]
fn case_19_a_restricted_licence_input_fails_its_entry_and_the_rest_goes_on() {
    let up = common::upstream_classes();
    up.publish_lines(&[datumesh_core::json::parse(
        format!(
            r#"{{"cell": {{"fn": "{}/rate", "args": {{"base": {{"type": "string", "value": "EUR"}}, "date": {{"type": "date", "value": "{}"}}, "quote": {{"type": "string", "value": "NOK"}}}}}}, "value": {{"type": "number", "value": "11.5"}}, "tx": "{}", "asof": "{}", "licence": "{}", "summary": "A restricted test cell."}}"#,
            common::PAIR_CLASS,
            common::DAY,
            common::TV,
            common::TV,
            common::RESTRICTED
        )
        .as_bytes(),
    )
    .unwrap()]);
    let h = peer_home("warm-c19", &up);
    // a local class of the keys base and quote, one computed method reading the foreign stored cell
    let ks = r#"{"type": "string", "valid": false}"#;
    let class = format!(
        r#"{{"keys": {{"base": {{"key_normalisation": "none", "type": "string"}}, "quote": {{"key_normalisation": "none", "type": "string"}}}}, "methods": {{"r": {{"formula": {}, "signature": {{"args": {{"base": {ks}, "quote": {ks}, "date": {{"type": "date", "valid": true, "view": true}}}}, "order": ["base", "quote", "date"], "returns": {{"type": "number", "unit": "1"}}}}}}}}, "order": ["base", "quote"], "steward": {STEWARD}}}"#,
        q(&format!("if {}/rate(base: base, quote: quote, date: date) > 0 then 1 else 0", common::PAIR_CLASS))
    );
    let mut c = datumesh_local::Config::in_dir(&h.path).unwrap();
    c.peers.insert(common::HOST.to_string(), up.origin.clone());
    let clock = common::ManualClock::new("2026-03-01T00:00:00.000000Z");
    let r = datumesh_local::Resolver::open_with_clock(c, clock).unwrap();
    // define_class with inline methods reads only the store: hold the foreign function (its binding and descriptor) first, by
    // one plain read of an open rate cell, through the same Resolver and its peer
    let held = r
        .get(&format!(
            r#"{}/rate(base: "EUR", quote: "GBP", date: {})?asof={}"#,
            common::PAIR_CLASS,
            common::DAY,
            common::ASOF
        ))
        .unwrap();
    assert_eq!(held.status, 200, "{}", String::from_utf8_lossy(&held.body));
    r.define_class("local/fxc", class.as_bytes())
        .unwrap_or_else(|e| panic!("a local class over a foreign cell: {e:?}"));
    drop(r);
    let f = r#"{"form": "warm-up/1", "keys": {"base": "EUR"}, "days": {"d": {"every": "day", "back": "1 day"}}, "figures": [{"name": "fx", "method": "local.invalid/fxc/r", "objects": ["NOK", "GBP"], "dates": "d"}]}"#;
    // ONLINE: the cells are fetched from the test upstream through the `peers` of the home's config
    let (code, out, err) = h.warm_online(f, common::DAY, &[]);
    assert_eq!(code, 1, "{out}{err}");
    let end = end_line(&out);
    let fs = failures(&end);
    assert_eq!(fs.len(), 1, "only NOK's figure fails: {out}");
    assert!(text_of(fs[0].get("cell")).contains("NOK"), "{out}");
    assert!(text_of(fs[0].get("reason")).to_lowercase().contains("licen"), "the reason names the licence: {out}");
    assert_eq!(num(&end, "made"), 1, "GBP's figure went on: {out}");
}

/// An offline home with a foreign figure it does not hold: reported unavailable, not a crash (exit 1, a failure with a reason).
#[test]
fn case_20_an_offline_home_with_a_foreign_figure_reports_it_unavailable() {
    let up = common::upstream_classes();
    let h = peer_home("warm-c20", &up);
    let (code, out, _err) = h.warm(&fx_file(r#"["GBP"]"#), common::DAY, &[]);
    assert_eq!(code, 1, "reported, not a crash: {out}");
    let end = end_line(&out);
    let fs = failures(&end);
    assert_eq!(fs.len(), 1, "{out}");
    assert!(
        text_of(fs[0].get("reason")).starts_with("unavailable:"),
        "one failure whose reason begins \"unavailable:\": {out}"
    );
}

// 21 -------------------------------------------------------------------------------------------------------------------------

#[test]
fn case_21_the_end_line_has_the_shape_and_the_exit_codes_are_0_1_and_2() {
    let h = home("warm-c21", &accounts(), 40);
    let f = file(&[("bal", "balance", r#"["a1"]"#, "")], "5 days");
    let (code, out, err) = h.warm(&f, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    let end = end_line(&out);
    let w = end.get("warm").unwrap_or_else(|| panic!("a `warm` object on the last line: {out}"));
    // `steps` is gone from the end line; `peak_memory_mb` is null where there is no /proc, so only its presence is asserted
    for k in ["entries", "asked", "made", "found", "failed", "hit_step_limit", "parts", "seconds", "peak_memory_mb"] {
        assert!(w.get(k).is_some(), "member {k}: {out}");
    }
    assert!(end.get("failures").is_some(), "{out}");
    // progress lines on standard error: one for each entry, naming it
    assert!(err.contains("bal"), "a progress line on standard error: {err}");
    // exit 1: a failure; exit 2: a bad file
    let (code, _, _) = h.warm(&file(&[("bad", "divz", r#"["a1"]"#, "")], "2 days"), DAY, &[]);
    assert_eq!(code, 1);
    let (code, _, _) = h.warm("{not json", DAY, &[]);
    assert_eq!(code, 2);
}

// 22 -------------------------------------------------------------------------------------------------------------------------

/// Two runs with different --day agree on the days they share: after a run to 2026-01-20 and one to 2026-01-30 the shared
/// days have the same values (and the second finds them).
#[test]
fn case_22_two_runs_with_different_days_agree_on_the_days_they_share() {
    let h = home("warm-c22", &accounts(), 40);
    let f = file(&[("bal", "balance", r#"["a1"]"#, "")], "20 days");
    let (code, out1, err) = h.warm(&f, "2026-01-20", &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(num(&end_line(&out1), "made"), 20);
    let v20 = h.get_value(&balance_request("a1", "2026-01-20"));
    let (code, out2, err) = h.warm(&f, "2026-01-30", &[]);
    assert_eq!(code, 0, "{err}");
    let end = end_line(&out2);
    // the first run covered Jan 1 to Jan 20, the second Jan 11 to Jan 30: ten shared days, found; the other ten are made
    assert_eq!(
        (num(&end, "found"), num(&end, "made")),
        (10, 10),
        "the days 2026-01-11 to 2026-01-20 are shared: {out2}"
    );
    assert_eq!(h.get_value(&balance_request("a1", "2026-01-20")), v20);
}

// 23 -------------------------------------------------------------------------------------------------------------------------

/// A view argument fixed once in the top-level `fixed` (the "stood on" date) is part of every figure's key, for every entry; an
/// entry's own dates or args may not contradict it (exit 2). `snap(account, day, stood)` has two view arguments.
#[test]
fn case_23_a_fixed_view_argument_is_part_of_every_figures_key_and_may_not_be_contradicted() {
    let h = home("warm-c23", &accounts(), 40);
    let f = |extra: &str| {
        format!(
            r#"{{"form": "warm-up/1", "fixed": {{"stood": "2099-12-31"}}, "days": {{"d": {{"every": "day", "back": "3 days"}}}},
            "figures": [{{"name": "s", "method": "{ACCT}/snap", "objects": ["a1"], "dates": "d"{extra}}}]}}"#
        )
    };
    let (code, out, err) = h.warm(&f(""), DAY, &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(num(&end_line(&out), "made"), 3, "{out}");
    // the figure is kept under the fixed date: asking it with that date finds it, another date is not the same figure
    assert!(h.get_value(&format!("{ACCT}(a1).snap(2026-01-30, 2099-12-31)")).is_some());
    // a contradiction: the entry gives its own value for `stood`
    let (code, _, err) = h.warm(&f(r#", "args": {"stood": ["2030-01-01"]}"#), DAY, &[]);
    assert_eq!(code, 2, "{err}");
    let (code, _, err) = h.warm(&f("").replace(r#""dates": "d""#, r#""dates": {"day": "d", "stood": "d"}"#), DAY, &[]);
    assert_eq!(code, 2, "{err}");
}

// 24 and 25 ------------------------------------------------------------------------------------------------------------------

/// `ask: "last"` on a chain by day: one question for each object makes every earlier day (they are found by a later run, made 0);
/// the list given by `--dry-run` names only the last day.
#[test]
fn case_24_ask_last_makes_every_earlier_day_and_the_list_names_only_the_last() {
    let h = home("warm-c24", &[("a1", "x", true, 5)], 40);
    let last = file(&[("bal", "balance", r#"["a1"]"#, r#", "ask": "last""#)], "30 days");
    let (code, list, err) = h.list(&last, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    let es = entries(&list);
    assert_eq!(strings(entry(&es, "bal").get("dates")), [DAY], "only the last day");
    let (code, out, err) = h.warm(&last, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(num(&end_line(&out), "asked"), 1, "{out}");
    // a later run asking every day finds them all
    let all = file(&[("bal", "balance", r#"["a1"]"#, "")], "30 days");
    let (code, out, err) = h.warm(&all, DAY, &[]);
    assert_eq!(code, 0, "{err}");
    let end = end_line(&out);
    assert_eq!((num(&end, "made"), num(&end, "found")), (0, 30), "{out}");
}

/// `ask: "last"` under a small test limit: the chain is asked in ascending pieces (the last day of each piece, so each reads the
/// one before) and ends with the same values as one unbounded question. FUEL 3000, as in case 17.
#[cfg(feature = "test-switches")]
#[test]
fn case_25_ask_last_under_a_small_limit_is_asked_in_ascending_pieces() {
    let h = home("warm-c25", &[("a1", "x", true, 5)], 400);
    h.set_fuel(3_000);
    let f = file(&[("bal", "balance", r#"["a1"]"#, r#", "ask": "last""#)], "400 days");
    let (code, out, err) = h.warm(&f, "2027-02-04", &[]);
    assert_eq!(code, 0, "{err}{out}");
    let end = end_line(&out);
    assert!(num(&end, "parts") > 1, "asked in pieces: {out}");
    assert!(array(end.get("warm").and_then(|w| w.get("hit_step_limit"))).is_empty(), "{out}");
    assert_eq!(h.get_value(&balance_request("a1", &day_n(399))), Some(balance_at(399, 1).to_string()));
}

// 26 -------------------------------------------------------------------------------------------------------------------------

/// A single figure (no `ask: last`, one period) that is over the limit but goes on when asked again is made by `warm` in several
/// asks (the same question, each from where the one before stopped): it is not listed under `hit_step_limit`, `parts` is more than
/// `asked`, exit 0, and the value is that of one unbounded ask. The figure is `highest(a1, 2026-01-01, 2026-06-30)`, the greatest
/// balance over 181 days, each day's balance a finished figure of its own, so every stop keeps figures to go on from (the last day
/// of a plain chain descends to day 1 before it finishes any, and keeps nothing: case 15). FUEL 3000, one day about 50 steps, so
/// one plain ask is stopped. The period rule gives exactly one period (Jan to Jun) in the range of the one day `--day`. The
/// balance only grows (positive moves), so the greatest is the last day's, the sum of all moves: not the first day's.
#[cfg(feature = "test-switches")]
#[test]
fn case_26_a_single_figure_over_the_limit_that_goes_on_is_made_in_several_asks() {
    let request = format!("{ACCT}(a1).highest(2026-01-01, 2026-06-30)");
    // on a separate fresh home with the same limit, one plain ask gives no value
    let fresh = home_with_range("warm-c26-fresh", &[("a1", "x", true, 5)], 181);
    fresh.set_fuel(3_000);
    assert_eq!(fresh.get_value(&request), None, "one plain ask reaches the limit");
    let h = home_with_range("warm-c26", &[("a1", "x", true, 5)], 181);
    h.set_fuel(3_000);
    let f = format!(
        r#"{{"form": "warm-up/1", "periods": {{"half": {{"every_months": 6, "from_month": 1, "back": "1 day"}}}}, "figures": [{{"name": "hi", "method": "{ACCT}/highest", "objects": ["a1"], "args": {{"p": {{"periods": "half"}}}}}}]}}"#
    );
    let (code, out, err) = h.warm(&f, "2026-06-30", &[]);
    assert_eq!(code, 0, "{err}{out}");
    let end = end_line(&out);
    assert_eq!((num(&end, "asked"), num(&end, "made"), num(&end, "failed")), (1, 1, 0), "one figure: {out}");
    assert!(
        array(end.get("warm").and_then(|w| w.get("hit_step_limit"))).is_empty(),
        "it went on, so it is not listed as over the limit: {out}"
    );
    assert!(num(&end, "parts") > num(&end, "asked"), "asked again, more than once: {out}");
    let expected: i64 = (0..181i64).map(|i| i % 7 + 1).sum();
    assert_eq!(h.get_value(&request), Some(expected.to_string()), "{out}");
}
