//! The agents' tools and the checks beside a figure (SPEC 16.10; provisional; BRIEF-checks.md: "The agents' tools always ask, and say it
//! in the text and in the structured content"). Written from the specification and the brief before the source, NOT compiled or run
//! here. The books are `support/checks_books.rs`.
//!
//! 1. `get`, `calc` and `whatif`, of one figure and of several: the member `checks` with its counts, and the words in the text;
//! 2. a server that lives while the two sources change, through it and past it;
//! 3. a figure without a value; `describe`; a home whose classes name no check.
//!
//! The member stands beside `envelope`, or beside the scenario or the calculation, never inside; the envelope is byte for byte what
//! `get` without the checks and the resource of the cell give.

#![cfg(unix)]

#[path = "support/checks_books.rs"]
mod checks_books;
mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/tools.rs"]
mod tools;

use std::sync::Arc;

use checks_books::*;
use datumesh_core::json::Value;
use datumesh_local::mcp::{McpServer, Transport};
use tools::{everything, is_error, items, structured, tool};

fn server(h: &Home) -> McpServer {
    McpServer::new(Arc::new(open(&h.path)))
}

fn balance(account: &str) -> String {
    of(NS, "ledger/balance", account)
}

fn third() -> String {
    day_call(NS, "ledger/bank_agrees", "1200", 2)
}

/// The tool's answer says `said`, once in the structure and in the text.
fn tells(v: &Value, said: &Said, what: &str) {
    assert!(!is_error(v), "{what}: {}", jcs(v));
    said.is_member(beside(structured(v), what), what);
    said.in_text(&items(v).join("\n"), what);
}

fn get(srv: &McpServer, call: &str) -> Value {
    tool(srv, "get", &format!(r#"{{"request":{}}}"#, q(call)))
}

fn value(v: &Value) -> String {
    let env = structured(v).get("envelope").unwrap_or_else(|| panic!("the envelope: {}", jcs(structured(v))));
    common::s(env.get("receipt").unwrap(), "value")
}

fn whatif(srv: &McpServer, requests: &str, overrides: &[(String, i64)]) -> Value {
    let o: Vec<String> = overrides.iter().map(|(c, v)| format!(r#"{{"cell":{},"value":{v}}}"#, q(c))).collect();
    tool(srv, "whatif", &format!(r#"{{"request":{requests},"overrides":[{}]}}"#, o.join(",")))
}

fn first_row(day: usize) -> String {
    format!(r#"{NS}/ledger/row(account: "1200", day: {}, n: 1)"#, DAYS[day])
}

// ---- 1. the three tools ---------------------------------------------------------------------------------------------------------------

#[test]
fn get_always_says_what_the_checks_say() {
    let h = Home::new("lct-get");
    let srv = server(&h);
    for turn in ["first", "again"] {
        for (call, want, said) in [
            (balance("1200"), "1557", of_1200(NS)),
            (balance("1000"), "30", agreed(4)),
            (balance("2000"), "15", said([3, 1, 0, 0], &[])),
            (balance("3000"), "8", said([0, 0, 0, 4], &[])),
            (of(NS, "year", "1200"), "1599", said([2, 1, 1, 1], &[third()])),
            (of(NS, "ledger/turnover", "1200"), "1557", none()),
            (day_call(NS, "ledger/bank", "1200", 2), "1250", none()),
        ] {
            let v = get(&srv, &call);
            assert_eq!(value(&v), want, "{turn}: {call}");
            tells(&v, &said, &format!("{turn}: {call}"));
        }
    }
}

/// The envelope says nothing of them: it is what the command without `--checks` prints, and what the resource of the cell is.
#[test]
fn the_envelope_is_what_it_is_without_the_checks() {
    let h = Home::new("lct-envelope");
    let srv = server(&h);
    for call in
        [balance("1200"), balance("1000"), of(NS, "ledger/turnover", "1200"), day_call(NS, "ledger/bank", "1200", 2)]
    {
        let answer = get(&srv, &call);
        let content = structured(&answer);
        beside(content, &call);
        let envelope = jcs(content.get("envelope").unwrap_or_else(|| panic!("{call}: {}", jcs(content))));
        let (out, _) = h.ok(&["get", &call]);
        assert_eq!(out.trim_end(), envelope, "{call}: the command");
        let uri = common::s(content, "uri");
        let read = tools::rpc_on(&srv, Transport::Stdio, "resources/read", &format!(r#""uri":{}"#, q(&uri)));
        let contents = tools::arr(tools::result(&read), "contents");
        assert_eq!(common::s(&contents[0], "text"), envelope, "{call}: the resource {uri}");
    }
}

/// A list has one member `checks`, for all its members together.
#[test]
fn a_list_says_once_what_the_checks_of_its_members_say() {
    let h = Home::new("lct-list");
    h.ok(&["define", "local/upto", "--formula", UPTO, "--signature", &upto_sig()]);
    let srv = server(&h);
    for (list, said) in lists() {
        tells(&get(&srv, &list), &said, &list);
    }
}

#[test]
fn calc_always_says_what_the_checks_of_what_it_reads_say() {
    let h = Home::new("lct-calc");
    let srv = server(&h);
    for (formula, want, said) in [
        (format!("{} * 2", balance("1200")), "3114", of_1200(NS)),
        (format!("{} + 0", balance("1000")), "30", agreed(4)),
        (format!("{} + 0", balance("3000")), "8", said([0, 0, 0, 4], &[])),
        (format!("{} + 0", of(NS, "ledger/turnover", "1200")), "1557", none()),
    ] {
        let v = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, q(&formula)));
        assert_eq!(common::s(structured(&v), "value"), want, "{formula}");
        tells(&v, &said, &formula);
    }
}

#[test]
fn whatif_always_says_what_the_checks_say_with_its_changes() {
    let h = Home::new("lct-whatif");
    let srv = server(&h);
    let one = q(&balance("1200"));
    let first = day_call(NS, "ledger/bank_agrees", "1200", 0);
    tells(&whatif(&srv, &one, &[(first_row(2), 1250)]), &said([2, 1, 0, 1], &[]), "a day is mended");
    let broken = whatif(&srv, &one, &[(first_row(0), 61)]);
    tells(&broken, &said([0, 1, 2, 1], &[first, third()]), "a day is broken");
    let all = [(first_row(2), 1250), (first_row(1), 200), (day_call(NS, "ledger/bank", "1200", 3), 7)];
    tells(&whatif(&srv, &one, &all), &agreed(4), "all is mended");
    // Several figures: each its own, in the structure and in its text.
    let calls = [balance("1200"), balance("1000"), of(NS, "ledger/turnover", "1200")];
    let list = format!("[{}]", calls.iter().map(|c| q(c)).collect::<Vec<_>>().join(","));
    let v = whatif(&srv, &list, &[(first_row(2), 1250)]);
    let want = [said([2, 1, 0, 1], &[]), agreed(4), none()];
    let answers = tools::arr(structured(&v), "answers");
    assert_eq!(answers.len(), 3);
    for (i, want) in want.iter().enumerate() {
        let what = format!("item {i}");
        assert!(answers[i].get("scenario").is_some(), "{what}: {}", jcs(&answers[i]));
        want.is_member(beside(&answers[i], &what), &what);
        want.in_text(&items(&v)[i], &what);
    }
    tells(&get(&srv, &balance("1200")), &of_1200(NS), "a scenario is never a fact");
}

// ---- 2. a server that lives ----------------------------------------------------------------------------------------------------------------

#[test]
fn a_server_that_lives_says_what_the_checks_say_today() {
    let h = Home::new("lct-lives");
    let srv = server(&h);
    let call = of(NS, "year", "1000");
    let ask = |want: Said, what: &str| {
        let v = get(&srv, &call);
        assert_eq!(value(&v), "35", "{what}");
        tells(&v, &want, what);
    };
    ask(agreed(5), "all agree");
    let last = day_call(NS, "ledger/bank_agrees", "1000", 3);
    let v = tool(&srv, "publish", &format!(r#"{{"lines":[{}]}}"#, bank(NS, "1000", 3, 4)));
    assert!(!is_error(&v), "{}", jcs(&v));
    ask(said([4, 0, 1, 0], std::slice::from_ref(&last)), "a statement through the tool");
    // Past it, by another process's command: the difference is -4.
    h.publish(&[noted(NS, "1000", 3, -4)]);
    ask(said([4, 1, 0, 0], &[]), "explained past the server");
    h.publish(&[bank(NS, "1000", 3, 5)]);
    ask(said([4, 0, 1, 0], &[last]), "the explanation fits no more");
    h.publish(&[bank(NS, "1000", 3, 0)]);
    ask(agreed(5), "mended");
    h.publish(&[of_day(NS, "ledger/bank", "1000", 3, None)]);
    ask(said([4, 0, 0, 1], &[]), "no statement");
}

// ---- 3. no value, describe, no check ----------------------------------------------------------------------------------------------------------

#[test]
fn a_figure_without_a_value_says_nothing_of_checks() {
    let h = Home::new("lct-none");
    let source =
        r#"if local.invalid/ledger/balance(account: account) > 1000 then stop("The balance is too high") else 1"#;
    h.ok(&["define", "local/gated", "--formula", source, "--signature", &account_sig()]);
    let srv = server(&h);
    let gated = of(NS, "gated", "1200");
    for v in [
        get(&srv, &gated),
        tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, q(&format!("{gated} + 1")))),
        whatif(&srv, &q(&gated), &[(first_row(2), 1250)]),
        get(&srv, &day_call(NS, "ledger/bank", "1200", 3)),
    ] {
        assert!(members(structured(&v)).is_empty(), "{}", jcs(structured(&v)));
        let said = items(&v).join("\n");
        assert!(!said.contains("No check on its way") && !said.contains("agreed"), "{said}");
    }
    assert!(everything(&get(&srv, &gated)).contains("The balance is too high"));
}

#[test]
fn describe_shows_the_checks_of_a_class() {
    let h = Home::empty("lct-describe", true);
    let srv = server(&h);
    for class in ["ledger", "tax_ledger"] {
        let v = tool(&srv, "describe", &format!(r#"{{"id":"local/{class}"}}"#));
        let all = jcs(structured(&v));
        assert!(all.contains(r#""checked_by":{"movement":["bank_agrees"]}"#), "{class}: {all}");
    }
}

/// Where no class has a check the tools say that there is none on the way.
#[test]
fn a_home_without_any_check_is_told_that_there_is_none() {
    let h = Home::empty("lct-bare", false);
    h.publish(&cells(NS));
    let srv = server(&h);
    let v = get(&srv, &balance("1000"));
    assert_eq!(value(&v), "30");
    let calc = tool(&srv, "calc", &format!(r#"{{"formula":{}}}"#, q(&format!("{} + 0", balance("1000")))));
    assert_eq!(common::s(structured(&calc), "value"), "30");
    let set = [(format!(r#"{NS}/ledger/row(account: "1000", day: {}, n: 1)"#, DAYS[0]), 11)];
    let scenario = whatif(&srv, &q(&balance("1000")), &set);
    for v in [v, calc, scenario] {
        tells(&v, &none(), "no check in the home");
    }
    let list = format!(r#"{NS}/ledger/movement(account: "1200", day: *)"#);
    tells(&get(&srv, &list), &none(), "a list of the home");
}
