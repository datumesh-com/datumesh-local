//! Part D (/root/datumesh-libs/CONTRACT-part-d.md): the owner's items 22-28 of 6-7 Dec and the additions of 12 Dec.
//! Written before the code.
//!
//! * D22: one formula-language reference page, `docs/formula.md`, shipped as `datumesh help formula`: every built-in
//!   of the engine's table on it, the language's parts, and a worked monthly loan schedule that defines and evaluates.
//! * D23: every command answers `--help` (and `help <cmd>`).
//! * D24: one rule for names in define and calc (`local/f`, `@local/f`, `local.invalid/f`), with one error text.
//! * D26: two functions that call each other, by rebinding (what the engine allows), and the refusal before it.
//! * D27: the commands that need no network, listed in the help and on the page, and run with `--offline`.
//! * The example renames: the relay example's publisher host and the sqlite example's column.
//! * P6 notes (a) to (e): `--unit Ml`, `units --exact`, the dry run's partial count, midnight UTC, `licence list`,
//!   the DNS name of a body known on a code-hosting site by a short owner name.
//!
//! (Calc names the address it read: tests/files_read.rs, `calc_of_a_formula_over_the_files_cells_equals_the_mesh`.)

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::{dm, publisher_home, write_lines};

// =====================================================================================================================
// Helpers

fn manifest(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

/// `docs/formula.md`, the reference page (empty when it does not exist, so that each test fails on its own point).
fn formula_page() -> String {
    std::fs::read_to_string(manifest("docs/formula.md")).unwrap_or_default()
}

/// `docs/publish-to-folder.md`, the walkthrough.
fn walkthrough() -> String {
    std::fs::read_to_string(manifest("docs/publish-to-folder.md")).unwrap()
}

/// Text with every run of whitespace made one space.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A fresh home under `dir`.
fn home(dir: &Path, name: &str) -> PathBuf {
    let h = dir.join(name);
    datumesh_local::Config::in_dir(&h).unwrap();
    h
}

/// `datumesh --offline <args>` in `home`.
fn off(home: &Path, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--offline"];
    all.extend_from_slice(args);
    dm(home, &all)
}

fn ok(home: &Path, args: &[&str]) -> String {
    let (code, out, err) = off(home, args);
    assert_eq!(code, 0, "{args:?}\nstdout: {out}\nstderr: {err}");
    out
}

fn first_json(out: &str) -> Value {
    json::parse(out.lines().next().unwrap_or("").as_bytes()).unwrap_or_else(|e| panic!("{e}: {out}"))
}

fn st(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} in {}", String::from_utf8_lossy(&v.to_jcs()))).into()
}

/// A function of no arguments returning a number in `1`.
const C_SIG: &str = r#"{"args": {}, "order": [], "returns": {"type": "number", "unit": "1"}}"#;
/// One integer argument `n`, returning a number in `1`.
const N_SIG: &str = r#"{"args": {"n": {"type": "number", "unit": "1", "valid": false}}, "order": ["n"], "returns": {"type": "number", "unit": "1"}}"#;

fn define(home: &Path, name: &str, formula: &str, sig: &str) -> (i32, String, String) {
    off(home, &["define", name, "--formula", formula, "--signature", sig])
}

fn define_ok(home: &Path, name: &str, formula: &str, sig: &str) -> Value {
    let (code, out, err) = define(home, name, formula, sig);
    assert_eq!(code, 0, "define {name} {formula}\nstdout: {out}\nstderr: {err}");
    first_json(&out)
}

/// `calc <formula>`: its value (exit 0 required).
fn calc_value(home: &Path, formula: &str) -> String {
    st(&first_json(&ok(home, &["calc", formula])), "value")
}

/// The commands of the first line of `datumesh --help`: `<get|calc|...>`.
fn commands(top: &str) -> Vec<String> {
    let first = top.lines().next().unwrap_or("");
    let open = first.find("] <").map(|i| i + 3).unwrap_or_else(|| panic!("a command list in: {first}"));
    let close = open + first[open..].find('>').unwrap();
    first[open..close].split('|').map(str::to_string).collect()
}

fn top_help(home: &Path) -> String {
    ok(home, &["--help"])
}

/// A `## ` section of a page: from its heading (whose text contains `word`, case-insensitively) to the next `## `.
fn section(page: &str, word: &str) -> Option<String> {
    let w = word.to_lowercase();
    let lines: Vec<&str> = page.lines().collect();
    let start = lines.iter().position(|l| l.starts_with("## ") && l.to_lowercase().contains(&w))?;
    let end = lines[start + 1..].iter().position(|l| l.starts_with("## ")).map_or(lines.len(), |i| start + 1 + i);
    Some(lines[start..end].join("\n"))
}

/// Shell words of one command line: whitespace-separated, with '...' (literal) and "..." (`\"` and `\\` escapes).
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                for d in chars.by_ref() {
                    if d == '\'' {
                        break;
                    }
                    cur.push(d);
                }
            }
            '"' => {
                in_word = true;
                while let Some(d) = chars.next() {
                    match d {
                        '"' => break,
                        '\\' if matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) => cur.push(chars.next().unwrap()),
                        d => cur.push(d),
                    }
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    words
}

// =====================================================================================================================
// D22: the reference page

#[test]
fn d22_help_formula_prints_the_page() {
    let dir = TempDir::new("d22-help-formula");
    let h = home(dir.path(), "h");
    let page = std::fs::read_to_string(manifest("docs/formula.md")).expect("docs/formula.md exists");
    let out = ok(&h, &["help", "formula"]);
    assert_eq!(out.trim_end(), page.trim_end(), "`datumesh help formula` prints docs/formula.md");
}

#[test]
fn d22_every_builtin_the_engine_accepts_is_on_the_page() {
    let page = formula_page();
    let missing: Vec<&&str> =
        datumesh_formula::BUILTIN_NAMES.iter().filter(|b| !page.contains(&format!("`{b}("))).collect();
    assert!(missing.is_empty(), "built-ins not on docs/formula.md in their signature form `name(: {missing:?}");
}

#[test]
fn d22_the_page_covers_the_language() {
    let page = formula_page();
    for heading in ["grammar", "operators", "built-ins", "rounding", "recursion", "extent", "units", "names"] {
        assert!(section(&page, heading).is_some(), "a `## ` heading with \"{heading}\" on docs/formula.md");
    }
    for op in ["^", "*", "/", "+", "-", "&", "=", "<>", "<", "<=", ">", ">=", "not", "and", "or", "==", "!="] {
        assert!(page.contains(&format!("`{op}`")), "the operator `{op}` on the page");
    }
    let f = flat(&page);
    for want in [
        // grammar
        " then ",
        " else ",
        "let ",
        "->",
        "..]",
        "`*`",
        // faults
        "E_FORMULA_DIV_ZERO",
        "E_FORMULA_DOMAIN",
        "E_FORMULA_RANGE",
        "E_FORMULA_EMPTY",
        "E_FORMULA_ABSENT",
        "E_FORMULA_FUTURE",
        // the rounding rule
        "34 significant digits",
        "half-even",
        // recursion
        "E_FORMULA_CYCLE",
        "mutual",
        "E_FORMULA_UNRESOLVED",
        // an extent for a sum over a computed range
        "\"extent\"",
        "\"lo\"",
        "\"hi\"",
        "E_FORMULA_UNBOUNDED",
        // units, and a percent as a fraction
        "units.md",
        "datumesh units",
        "convert(",
        ", \"1\")",
        "/ 100 percent",
        // item 25
        "no inputs",
    ] {
        assert!(f.contains(want), "docs/formula.md says `{want}`");
    }
}

/// The worked example: the first ```sh block of the `## ` section whose heading has "loan schedule".
fn loan_example(page: &str) -> Vec<(Vec<String>, Option<String>)> {
    let sec = section(page, "loan schedule").expect("a `## ` section with \"loan schedule\" on docs/formula.md");
    let mut in_block = false;
    let mut cmds: Vec<(Vec<String>, Option<String>)> = Vec::new();
    for line in sec.lines() {
        let t = line.trim();
        if !in_block {
            in_block = t == "```sh";
            continue;
        }
        if t.starts_with("```") {
            break;
        }
        if let Some(v) = t.strip_prefix("# value:") {
            let last = cmds.last_mut().expect("a `# value:` line follows a command");
            last.1 = Some(v.trim().to_string());
        } else if t.starts_with("datumesh ") {
            cmds.push((shell_words(t), None));
        }
    }
    assert!(!cmds.is_empty(), "the loan schedule's ```sh block has `datumesh` lines:\n{sec}");
    cmds
}

#[test]
fn d22_the_loan_schedule_example_defines_and_evaluates() {
    let cmds = loan_example(&formula_page());
    let dir = TempDir::new("d22-loan");
    let h = home(dir.path(), "h");
    let (mut defines, mut self_reading, mut checked) = (0, 0, 0);
    for (words, want) in &cmds {
        let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
        let (code, out, err) = off(&h, &args);
        assert_eq!(code, 0, "{words:?}\nstdout: {out}\nstderr: {err}");
        match args.first().copied() {
            Some("define") => {
                defines += 1;
                let name = args[1].rsplit('/').next().unwrap();
                let at = args.iter().position(|a| *a == "--formula").expect("define --formula");
                if args[at + 1].contains(&format!("/{name}(")) {
                    self_reading += 1;
                }
            }
            Some("calc") => {
                let want = want.as_ref().unwrap_or_else(|| panic!("a `# value:` line after {words:?}"));
                assert_eq!(&st(&first_json(&out), "value"), want, "{words:?}");
                checked += 1;
            }
            _ => {}
        }
    }
    assert!(defines >= 2, "the example defines at least two functions");
    assert!(self_reading >= 1, "a schedule month by month: one define reads itself");
    assert!(checked >= 1, "at least one calc with its `# value:`");
}

#[test]
fn d22_a_declared_extent_allows_an_open_sum() {
    let dir = TempDir::new("d22-extent");
    let h = home(dir.path(), "h");
    let sq = r#"{"args": {"n": {"type": "integer", "valid": false}}, "order": ["n"], "returns": {"type": "number", "unit": "1"}}"#;
    define_ok(&h, "local/sq", "n * n", sq);
    let (code, _, err) = define(&h, "local/sumsq", "sum(@local/sq(n: *))", C_SIG);
    assert_eq!(code, 1);
    assert!(err.contains("E_FORMULA_UNBOUNDED"), "no extent, no open sum: {err}");
    let ext = r#"{"args": {"n": {"type": "integer", "valid": false, "extent": {"hi": "3", "lo": "1"}}}, "order": ["n"], "returns": {"type": "number", "unit": "1"}}"#;
    define_ok(&h, "local/sqx", "n * n", ext);
    assert_eq!(calc_value(&h, "sum(local/sqx(n: *))"), "14");
}

// =====================================================================================================================
// D23: --help everywhere

#[test]
fn d23_every_command_answers_help() {
    let dir = TempDir::new("d23-help");
    let h = home(dir.path(), "h");
    let cmds = commands(&top_help(&h));
    assert!(cmds.len() >= 20, "{cmds:?}");
    let mut bad = Vec::new();
    for c in &cmds {
        let (code, out, err) = off(&h, &[c, "--help"]);
        let first = out.lines().next().unwrap_or("");
        if code != 0 || !first.starts_with(&format!("usage: datumesh {c}")) {
            bad.push(format!("{c} --help: exit {code}, stdout {first:?}, stderr {:?}", err.lines().next()));
            continue;
        }
        let (code2, out2, _) = off(&h, &["help", c]);
        if code2 != 0 || out2 != out {
            bad.push(format!("help {c}: exit {code2}, not the same text as {c} --help"));
        }
    }
    assert!(bad.is_empty(), "commands without --help:\n{}", bad.join("\n"));
}

// =====================================================================================================================
// D24: one rule for names

#[test]
fn d24_define_body_takes_every_spelling_with_one_hash() {
    let dir = TempDir::new("d24-define-body");
    let h = home(dir.path(), "h");
    define_ok(&h, "local/a", "2", C_SIG);
    let mut hashes = Vec::new();
    for body in ["local/a() + 1", "@local/a() + 1", "local.invalid/a() + 1"] {
        let (code, out, err) = define(&h, "local/b", body, C_SIG);
        assert_eq!(code, 0, "define local/b --formula '{body}'\nstdout: {out}\nstderr: {err}");
        hashes.push(st(&first_json(&out), "fn_hash"));
    }
    assert!(hashes.windows(2).all(|w| w[0] == w[1]), "one canonical body, one hash: {hashes:?}");
}

#[test]
fn d24_calc_takes_every_spelling() {
    let dir = TempDir::new("d24-calc");
    let h = home(dir.path(), "h");
    define_ok(&h, "local/a", "2", C_SIG);
    for f in ["local/a() + 1", "@local/a() + 1", "local.invalid/a() + 1"] {
        let (code, out, err) = off(&h, &["calc", f]);
        assert_eq!(code, 0, "calc '{f}'\nstdout: {out}\nstderr: {err}");
        let v = first_json(&out);
        assert_eq!(st(&v, "value"), "3", "{f}");
        assert_eq!(st(&v, "canonical"), "local.invalid/a() + 1", "{f}");
    }
}

#[test]
fn d24_define_name_takes_every_spelling() {
    let dir = TempDir::new("d24-define-name");
    let h = home(dir.path(), "h");
    for name in ["local/n1", "@local/n2", "local.invalid/n3"] {
        let v = define_ok(&h, name, "2", C_SIG);
        let last = name.rsplit('/').next().unwrap();
        assert_eq!(st(&v, "name"), format!("local.invalid/{last}"), "{name}");
    }
}

/// The error line of a refused define or calc, without `datumesh: ` and define's `define: `.
fn refusal(code: i32, out: &str, err: &str) -> String {
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    let line = err.lines().next().unwrap_or("");
    line.trim_start_matches("datumesh: ").trim_start_matches("define: ").to_string()
}

#[test]
fn d24_unbound_names_say_the_same_in_define_and_calc() {
    let dir = TempDir::new("d24-unbound");
    let h = home(dir.path(), "h");
    let unresolved = "E_FORMULA_UNRESOLVED: local.invalid/nosuch has no binding";
    let alias = "E_FORMULA_ALIAS: the alias @local/nosuch resolves to nothing: the prefix entry local/ -> local.invalid/ expands it to local.invalid/nosuch, which has no binding";
    for (read, want) in
        [("local/nosuch()", unresolved), ("local.invalid/nosuch()", unresolved), ("@local/nosuch()", alias)]
    {
        let f = format!("{read} + 1");
        let (c, o, e) = define(&h, "local/z", &f, C_SIG);
        let in_define = refusal(c, &o, &e);
        let (c, o, e) = off(&h, &["calc", &f]);
        let in_calc = refusal(c, &o, &e);
        assert!(in_define.contains(want), "define '{f}': {in_define}\nwanted: {want}");
        assert!(in_calc.contains(want), "calc '{f}': {in_calc}\nwanted: {want}");
    }
}

#[test]
fn d24_a_bare_name_is_refused_alike() {
    let dir = TempDir::new("d24-bare");
    let h = home(dir.path(), "h");
    let (c, o, e) = define(&h, "local/z", "nosuch() + 1", C_SIG);
    let in_define = refusal(c, &o, &e);
    let (c, o, e) = off(&h, &["calc", "nosuch() + 1"]);
    let in_calc = refusal(c, &o, &e);
    for (what, text) in [("define", &in_define), ("calc", &in_calc)] {
        assert!(text.contains("E_FORMULA_UNKNOWN_FUNCTION"), "{what}: {text}");
        assert!(text.contains("nosuch is not a built-in"), "{what}: {text}");
        assert!(
            text.contains("local.invalid/nosuch"),
            "{what} names the way to write a function of this machine: {text}"
        );
    }
    let tail = |t: &str| t.rsplit("E_FORMULA_UNKNOWN_FUNCTION: ").next().unwrap_or("").to_string();
    assert_eq!(tail(&in_define), tail(&in_calc), "one text in define and calc");
    let (c, o, e) = define(&h, "a3", "2", C_SIG);
    let name = refusal(c, &o, &e);
    assert!(name.contains("E_CANON_NAME") && name.contains("local/a3"), "a bare define name: {name}");
}

#[test]
fn d24_the_page_states_the_rule_and_the_alias_answer() {
    let page = formula_page();
    let names = flat(&section(&page, "names").expect("a Names section on docs/formula.md"));
    for want in
        ["`local/", "`@local/", "`local.invalid/", "exact", "prefix", "datumesh-local extension", "E_FORMULA_ALIAS"]
    {
        assert!(names.contains(want), "the Names section says `{want}`:\n{names}");
    }
}

// =====================================================================================================================
// D26: two functions that call each other

// Checked against the spec's formula.py at 776dffb: same values; the reference has no rebinding step, so its final world was built by hand (REPORT-mutual-recursion.md).
#[test]
fn d26_mutual_recursion_by_rebinding() {
    let dir = TempDir::new("d26-mutual");
    let h = home(dir.path(), "h");
    // A stub with the final signature, the other function over it, then the first again over the second.
    define_ok(&h, "local/odd", "0", N_SIG);
    define_ok(&h, "local/even", "if(n = 0, 1, @local/odd(n: n - 1))", N_SIG);
    define_ok(&h, "local/odd", "if(n = 0, 0, @local/even(n: n - 1))", N_SIG);
    assert_eq!(calc_value(&h, "local/even(n: 4)"), "1");
    assert_eq!(calc_value(&h, "local/even(n: 3)"), "0");
    assert_eq!(calc_value(&h, "local/odd(n: 3)"), "1");
}

#[test]
fn d26_the_callee_must_be_bound_at_define() {
    let dir = TempDir::new("d26-unbound");
    let h = home(dir.path(), "h");
    let (c, o, e) = define(&h, "local/even", "if(n = 0, 1, local.invalid/odd(n: n - 1))", N_SIG);
    assert!(refusal(c, &o, &e).starts_with("E_FORMULA_UNRESOLVED"), "{e}");
    let (c, o, e) = define(&h, "local/even", "if(n = 0, 1, @local/odd(n: n - 1))", N_SIG);
    assert!(refusal(c, &o, &e).starts_with("E_FORMULA_ALIAS"), "{e}");
}

#[test]
fn d26_self_recursion_needs_no_stub() {
    let dir = TempDir::new("d26-self");
    let h = home(dir.path(), "h");
    define_ok(&h, "local/fact", "if(n <= 1, 1, n * @local/fact(n: n - 1))", N_SIG);
    assert_eq!(calc_value(&h, "local/fact(n: 5)"), "120");
    // A cell that reappears on the stack is a cycle: the mesh's failure, not a value.
    define_ok(&h, "local/selfloop", "@local/selfloop(n: n)", N_SIG);
    let (code, _, err) = off(&h, &["calc", "local/selfloop(n: 1)"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("E_EVAL_UNAVAILABLE") || err.contains("E_FORMULA_CYCLE"), "{err}");
}

// =====================================================================================================================
// D27: the commands that need no network

const OFFLINE_LINE: &str = "offline (no network needed):";
const OFFLINE_AT_LEAST: &[&str] = &[
    "units",
    "define",
    "calc",
    "get",
    "describe",
    "explain",
    "export",
    "import",
    "verify",
    "key",
    "publish",
    "check-folder",
    "licence",
    "trust",
    "allow",
    "peers",
];

/// The commands of the `offline (no network needed): a, b, ...` line of a text.
fn offline_list(what: &str, text: &str) -> Vec<String> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with(OFFLINE_LINE))
        .unwrap_or_else(|| panic!("{what} has a line `{OFFLINE_LINE} ...`"));
    let mut v: Vec<String> = line[OFFLINE_LINE.len()..]
        .split([',', ' '])
        .map(|w| w.trim_matches(|c: char| c == '.' || c == '`'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    v.sort();
    v
}

#[test]
fn d27_help_and_page_list_the_offline_commands() {
    let dir = TempDir::new("d27-list");
    let h = home(dir.path(), "h");
    let top = top_help(&h);
    let cmds = commands(&top);
    let in_help = offline_list("datumesh --help", &top);
    for c in &in_help {
        assert!(cmds.contains(c), "`{c}` (offline line) is a command: {cmds:?}");
    }
    for c in OFFLINE_AT_LEAST {
        assert!(in_help.iter().any(|x| x == c), "`{c}` is on the offline line: {in_help:?}");
    }
    assert_eq!(offline_list("docs/formula.md", &formula_page()), in_help, "the page lists the same commands");
}

#[test]
fn d27_the_offline_commands_run_offline() {
    let dir = TempDir::new("d27-run");
    let d = dir.path();
    let h = home(d, "h");
    ok(&h, &["units", "ML"]);
    define_ok(&h, "local/a", "2", C_SIG);
    calc_value(&h, "local/a() + 1");
    let env = ok(&h, &["get", "local/a()"]);
    ok(&h, &["describe", "local/a"]);
    ok(&h, &["explain", "local/a()"]);
    let env_file = d.join("env.json");
    std::fs::write(&env_file, env.trim()).unwrap();
    ok(&h, &["verify", env_file.to_str().unwrap()]);
    ok(&h, &["key"]);
    let bundle = d.join("bundle.json");
    ok(&h, &["export", "--out", bundle.to_str().unwrap()]);
    ok(&home(d, "h2"), &["import", bundle.to_str().unwrap()]);
    for c in [&["licence", "list"][..], &["trust", "list"], &["allow", "list"], &["peers", "list"]] {
        ok(&h, c);
    }
    // publish --to-folder and check-folder: the files of a folder, made and checked on this machine.
    let p = publisher_home(d);
    let lines = write_lines(d, "lines.jsonl", &files_host::first_lines());
    let folder = d.join("site");
    let mut all = vec!["--offline".to_string()];
    all.extend(
        ["publish", "--to-folder", folder.to_str().unwrap(), "--host", files_host::FILES_HOST, "--own"]
            .map(String::from),
    );
    all.push(lines.to_str().unwrap().into());
    let a: Vec<&str> = all.iter().map(String::as_str).collect();
    let (code, out, err) = dm(&p, &a);
    assert_eq!(code, 0, "publish --to-folder --offline\nstdout: {out}\nstderr: {err}");
    ok(&p, &["check-folder", folder.to_str().unwrap()]);
}

// =====================================================================================================================
// The example renames

const NEW_HOST: &str = "quayside.example";
const NEW_FUNCTION: &str = "quayside.example/harbour/mean_level";
const NEW_BAD_FUNCTION: &str = "quayside.example/harbour/mean-level";
const OLD_HOST: &str = "publisher.example";
const NEW_COLUMN: &str = "district";

fn import_lines(page: &str) -> Vec<String> {
    page.lines().map(str::trim).filter(|l| l.starts_with("datumesh import-table ")).map(str::to_string).collect()
}

#[test]
fn rename_the_relay_example_names_quayside() {
    // The new host is invented, and neither of the old ones nor a trial table's.
    assert!(NEW_HOST.ends_with(".example") && NEW_HOST != OLD_HOST && NEW_HOST != "data.example.org");
    let page = walkthrough();
    let relay = import_lines(&page).into_iter().find(|l| l.contains(" --relayed-from ")).expect("the relay example");
    assert!(relay.contains(&format!("--function {NEW_FUNCTION}")), "{relay}");
    let f = flat(&page);
    assert!(f.contains(NEW_BAD_FUNCTION), "the rule's case names {NEW_BAD_FUNCTION}");
    assert!(f.contains(&format!("write `{NEW_FUNCTION}`")), "and the name that would do");
}

#[test]
fn rename_the_sqlite_example_names_district() {
    let lines = import_lines(&walkthrough());
    let sqlite = lines.iter().find(|l| l.contains("sqlite:")).expect("the sqlite example");
    assert!(sqlite.contains(&format!("SELECT {NEW_COLUMN}, year, planted_ha FROM planting")), "{sqlite}");
    assert!(sqlite.contains(&format!("--key {NEW_COLUMN}={NEW_COLUMN}:string")), "{sqlite}");
    for bad in ["region", "country", "month"] {
        assert!(!NEW_COLUMN.contains(bad));
    }
}

#[test]
fn rename_no_old_example_strings() {
    let dir = TempDir::new("rename-old");
    let h = home(dir.path(), "h");
    let page = walkthrough();
    for l in import_lines(&page) {
        assert!(!l.contains("region"), "no example column `region`: {l}");
    }
    for (what, text) in [
        ("docs/publish-to-folder.md", page),
        ("docs/formula.md", formula_page()),
        ("import-table --help", ok(&h, &["import-table", "--help"])),
        ("datumesh --help", top_help(&h)),
    ] {
        assert!(!text.contains(OLD_HOST), "{what} names {OLD_HOST}");
    }
}

// =====================================================================================================================
// P6 notes

/// Own data, a table of 150 rows whose values are written `<i>.50` (each normalised to `<i>.5`).
fn woodland(dir: &Path, unit: &str) -> Vec<String> {
    let mut csv = String::from("plot,year,planted_ha\n");
    for i in 0..150 {
        csv.push_str(&format!("p{i},2001,{i}.50\n"));
    }
    let src = dir.join("woodland.csv");
    std::fs::write(&src, csv).unwrap();
    [
        "import-table",
        src.to_str().unwrap(),
        "--own",
        "--function",
        "data.example.org/woodland/planted_area",
        "--key",
        "plot=plot:string",
        "--key",
        "year=year:year",
        "--value",
        "planted_ha",
        "--unit",
        unit,
        "--licence",
        "CC-BY-4.0",
        "--summary",
        "Woodland planted each year, in hectares.",
        "--dry-run",
    ]
    .map(String::from)
    .to_vec()
}

fn run_vec(h: &Path, args: &[String]) -> (i32, String, String) {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    off(h, &a)
}

#[test]
fn p6a_unit_ml_suggests_ml_and_ml() {
    let dir = TempDir::new("p6a-ml");
    let h = home(dir.path(), "h");
    let (code, _, err) = run_vec(&h, &woodland(dir.path(), "Ml"));
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("\"ML\"") && err.contains("\"mL\""), "the close matches ML and mL are named: {err}");
}

#[test]
fn p6a_units_exact_prints_the_entry() {
    let dir = TempDir::new("p6a-exact");
    let h = home(dir.path(), "h");
    for (u, meaning) in [("ML", "megalitre"), ("mL", "millilitre")] {
        let out = ok(&h, &["units", "--exact", u]);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 1, "one entry for {u}: {out}");
        let words: Vec<&str> = lines[0].split_whitespace().collect();
        assert_eq!(words.first(), Some(&u), "{out}");
        assert!(lines[0].contains(meaning), "{out}");
    }
}

#[test]
fn p6a_units_exact_refuses_with_near_matches() {
    let dir = TempDir::new("p6a-exact-miss");
    let h = home(dir.path(), "h");
    let (code, out, err) = off(&h, &["units", "--exact", "Ml"]);
    assert_eq!(code, 1, "no unit is spelled Ml\nstdout: {out}\nstderr: {err}");
    assert!(out.is_empty(), "{out}");
    assert!(err.contains("\"ML\"") && err.contains("\"mL\""), "the near matches: {err}");
}

#[test]
fn p6b_dry_run_normalised_count_says_partial() {
    let dir = TempDir::new("p6b-dry");
    let h = home(dir.path(), "h");
    let (code, out, err) = run_vec(&h, &woodland(dir.path(), "ha"));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let line = err.lines().find(|l| l.contains("normalised")).unwrap_or_else(|| panic!("a normalised line: {err}"));
    assert!(line.contains("the first 100 rows"), "the count is over the first 100 rows only: {line}");
}

#[test]
fn p6c_the_walkthrough_says_midnight_utc_next_to_the_example() {
    let page = walkthrough();
    let lines: Vec<&str> = page.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.trim().starts_with("datumesh import-table ") && l.contains(" --relayed-from "))
        .expect("the relay example");
    let near: Vec<&str> =
        lines[at..].iter().take(16).take_while(|l| !l.starts_with("## ")).copied().collect::<Vec<_>>();
    assert!(
        near.iter().any(|l| l.contains("2025-03-14T00:00:00.000000Z") && l.contains("midnight UTC")),
        "next to the example: the date written as midnight UTC:\n{}",
        near.join("\n")
    );
}

#[test]
fn p6c_import_help_says_midnight_utc_next_to_the_example() {
    let dir = TempDir::new("p6c-help");
    let h = home(dir.path(), "h");
    let help = ok(&h, &["import-table", "--help"]);
    let lines: Vec<&str> = help.lines().collect();
    let at = lines.iter().position(|l| l.contains("--relayed-from tidewater-survey.example")).expect("the example");
    assert!(lines[at..].iter().take(4).any(|l| l.contains("midnight UTC")), "{help}");
}

#[test]
fn p6d_licence_list_with_none_says_so() {
    let dir = TempDir::new("p6d-licence");
    let h = home(dir.path(), "h");
    let out = ok(&h, &["licence", "list"]);
    assert!(out.contains("no restricted licence accepted"), "{out}");
    assert!(out.contains("an open licence needs no acceptance"), "{out}");
}

#[test]
fn p6e_the_page_says_how_to_find_a_dns_name() {
    let page = walkthrough();
    let para = page
        .split("\n\n")
        .map(flat)
        .find(|p| p.contains("short owner name"))
        .expect("a paragraph of the walkthrough with \"short owner name\"");
    assert!(para.contains("website") && para.contains("DNS name"), "{para}");
}

// =====================================================================================================================
// D24 (planner note 2026-12-12-05): the tool reads three spellings of a local name and WRITES one: `local.invalid/f`
// (the name every listing, receipt, lineage line and file already carries).

/// Every way of writing the function `f` of this machine.
const SPELLINGS: [&str; 3] = ["local/f", "@local/f", "local.invalid/f"];

/// A home with `f` and `g` (`g` reads `f`) defined.
fn home_with_f_and_g(dir: &Path, name: &str) -> PathBuf {
    let h = home(dir, name);
    define_ok(&h, "local/f", "2", C_SIG);
    define_ok(&h, "local/g", "local/f() + 1", C_SIG);
    h
}

/// A text names a function of this machine as `local/<f>` or `@local/<f>` (not `local.invalid/<f>`; a word ending in
/// `local`, like the bundle id `datumesh-local/1`, is not a name): the first such line.
fn other_spelling(text: &str) -> Option<String> {
    text.lines()
        .find(|l| {
            l.match_indices("local/").any(|(i, _)| {
                !l[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.')
            })
        })
        .map(str::to_string)
}

/// Run `args` (any exit) and return stdout and stderr together.
fn both(h: &Path, args: &[&str]) -> String {
    let (_, out, err) = off(h, args);
    format!("{out}\n{err}")
}

#[test]
fn d24_one_spelling_listings_and_descriptions() {
    let dir = TempDir::new("d24-one-listing");
    let h = home_with_f_and_g(dir.path(), "h");
    // `describe` and `get` take an id, not a formula: the alias form `@local/` is the formula language's.
    for spelling in ["local/f", "local.invalid/f"] {
        for args in [vec!["describe", spelling], vec!["explain", "local.invalid/g()"], vec!["find", "f"]] {
            let text = both(&h, &args);
            assert!(text.contains("local.invalid/"), "{args:?} names the function as local.invalid/...:\n{text}");
            assert_eq!(other_spelling(&text), None, "{args:?} prints another spelling:\n{text}");
        }
    }
    let text = both(&h, &["find", "local"]);
    assert_eq!(other_spelling(&text), None, "find lists names:\n{text}");
    let text = both(&h, &["whatif", "local/g()", "--set", "local/f()=5"]);
    assert!(text.contains("local.invalid/g() = 6") && text.contains("with local.invalid/f() = 5"), "{text}");
    assert_eq!(other_spelling(&text), None, "whatif:\n{text}");
}

#[test]
fn d24_one_spelling_define_and_get() {
    let dir = TempDir::new("d24-one-define-get");
    let h = home(dir.path(), "h");
    for name in SPELLINGS {
        let out = both(&h, &["define", name, "--formula", "2", "--signature", C_SIG]);
        assert!(out.contains(r#""name":"local.invalid/f""#), "define {name}:\n{out}");
        assert_eq!(other_spelling(&out), None, "define {name}:\n{out}");
    }
    for name in ["local/f", "local.invalid/f"] {
        let out = both(&h, &["get", name]);
        assert!(out.contains("local.invalid/f"), "get {name}:\n{out}");
        assert_eq!(other_spelling(&out), None, "get {name} (the origin line, the summary, the signer):\n{out}");
    }
}

#[test]
fn d24_one_spelling_calc_origin_and_lineage() {
    let dir = TempDir::new("d24-one-calc");
    let h = home_with_f_and_g(dir.path(), "h");
    for spelling in SPELLINGS {
        let formula = format!("{spelling}() + 1");
        let (code, out, err) = off(&h, &["calc", &formula]);
        assert_eq!(code, 0, "calc '{formula}'\nstdout: {out}\nstderr: {err}");
        let v = first_json(&out);
        assert!(st(&v, "canonical").contains("local.invalid/f"), "{formula}: {out}");
        // `formula` echoes what the user typed, in the user's own spelling: the one member that is not the tool's.
        let written: String = ["name", "call", "canonical", "lineage"]
            .iter()
            .map(|k| String::from_utf8(v.get(k).unwrap_or_else(|| panic!("{k} in {out}")).to_jcs()).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(other_spelling(&written), None, "calc '{formula}' (name, call, canonical, lineage):\n{written}");
        assert_eq!(other_spelling(&err), None, "calc '{formula}' stderr:\n{err}");
    }
}

#[test]
fn d24_one_spelling_errors_about_a_local_name() {
    let dir = TempDir::new("d24-one-errors");
    let h = home_with_f_and_g(dir.path(), "h");
    for spelling in ["local/nosuch", "local.invalid/nosuch"] {
        for args in [
            vec!["describe", spelling],
            vec!["calc", &format!("{spelling}() + 1")[..]],
            vec!["define", "local/z", "--formula", &format!("{spelling}() + 1")[..], "--signature", C_SIG],
        ] {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let text = both(&h, &refs);
            assert!(text.contains("local.invalid/nosuch"), "{refs:?} names the function:\n{text}");
            // The echo of the user's own command line is not in the output; only the tool's words are.
            assert_eq!(other_spelling(&text), None, "{refs:?} prints another spelling:\n{text}");
        }
    }
    for spelling in SPELLINGS {
        let text = both(&h, &["calc", &format!("{spelling}(zz: 1)")]);
        assert!(
            text.contains("E_FORMULA_ARG_UNKNOWN") && text.contains("local.invalid/f has no argument zz"),
            "{text}"
        );
        assert_eq!(other_spelling(&text), None, "{spelling}: {text}");
    }
    for spelling in ["local/nosuch", "local.invalid/nosuch"] {
        let text = both(&h, &["get", spelling]);
        assert_eq!(other_spelling(&text), None, "get {spelling}:\n{text}");
    }
    // The alias refusal names the alias as typed (D24's own wording, pinned above); it is the one text that may.
    let text = both(&h, &["calc", "@local/nosuch() + 1"]);
    assert!(text.contains("E_FORMULA_ALIAS") && text.contains("local.invalid/nosuch"), "{text}");
}

#[test]
fn d24_one_spelling_the_bare_name_hint() {
    let dir = TempDir::new("d24-one-hint");
    let h = home(dir.path(), "h");
    // The hint for a bare name says how to write a function of this machine: in the spelling the tool writes.
    // (The older pin d24_a_bare_name_is_refused_alike expects `local/nosuch`; that pin is the planner's to move.)
    let text = both(&h, &["calc", "nosuch() + 1"]);
    assert!(text.contains("E_FORMULA_UNKNOWN_FUNCTION"), "{text}");
    assert!(text.contains("local.invalid/nosuch"), "the hint names the function as local.invalid/nosuch:\n{text}");
    assert_eq!(other_spelling(&text), None, "the hint:\n{text}");
}

#[test]
fn d24_one_spelling_files_the_tool_writes() {
    let dir = TempDir::new("d24-one-files");
    let h = home_with_f_and_g(dir.path(), "h");
    for spelling in SPELLINGS {
        ok(&h, &["calc", &format!("{spelling}() + 1")]);
    }
    let out = dir.path().join("export.jsonl");
    ok(&h, &["export", "--out", &out.to_string_lossy()]);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("local.invalid/f") && text.contains("local.invalid/g"), "the export names f and g");
    assert_eq!(other_spelling(&text), None, "the export file (bindings, descriptors, inputs):\n{text}");
}

#[test]
fn d24_one_spelling_the_page_names_it() {
    let page = formula_page();
    let names = flat(&section(&page, "names").expect("a Names section on docs/formula.md"));
    assert!(
        names.contains("prints `local.invalid/") || names.contains("writes `local.invalid/"),
        "the Names section says which spelling the tool prints or writes (`local.invalid/f`):\n{names}"
    );
}
