//! A fault of the released program (0.7.2): the first `datumesh publish --to-folder <dir> --host books.example --own <file.jsonl>`
//! of a publisher who has no key yet, with no `tx` on any line, made the key and then refused its own run with
//! `E_KEY_NOT_VALID at $.issued: issued is outside the key's validity window`: the run's instant was read before the key was made, and
//! the key began later. The same command a second time worked.
//!
//! The file: `amount(id)` recorded, one row of 10, and `total()` = the sum of the amounts. Held: the first command exits 0 and says that
//! it made a key; the folder has the total, 10; `check-folder` finds nothing wrong; a second publish with a row of 5 works with the same
//! key, and the total is 15. No line has a `tx`, an `asof` or a `bound`, and the clock is the system's: with a fixed one the key would
//! begin at the very instant of the run, and the fault would not show.
//!
//! Twice: the command in process with `--home`, and in a process of its own whose home is in the environment, as a person starts it
//! (this library has no program; the test starts itself). Red before the change in `src/files.rs`. Not compiled or run when written.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::Path;
use std::process::Command;

use common::TempDir;
use datumesh_core::json::{self, Value};
use files_host::{dm, publisher_home, report, snapshot, st, write_lines};

const HOST: &str = "books.example";
/// The arguments of the child, joined by [`SEP`].
const CHILD: &str = "DATUMESH_TEST_FIRST_KEY";
const SEP: char = '\u{1f}';

fn row(id: &str, v: &str) -> String {
    format!(
        r#"{{"cell": {{"args": {{"id": {{"type": "string", "value": "{id}"}}}}, "fn": "{HOST}/amount"}}, "licence": "CC-BY-4.0", "summary": "Synthetic test data.", "value": {{"type": "number", "value": "{v}"}}}}"#
    )
}

fn first_lines() -> Vec<String> {
    let returns = r#""returns": {"type": "number", "unit": "1"}"#;
    vec![
        format!(
            r#"{{"function": "{HOST}/amount", "signature": {{"args": {{"id": {{"type": "string", "valid": false}}}}, "order": ["id"], {returns}}}}}"#
        ),
        row("1", "10"),
        format!(
            r#"{{"formula": "{HOST}/total", "signature": {{"args": {{}}, "order": [], {returns}}}, "source": "sum({HOST}/amount(id: *))"}}"#
        ),
    ]
}

/// The value of the newest receipt of `total()` in the folder.
fn total(folder: &Path) -> String {
    let receipts = snapshot(folder).into_iter().filter(|(p, _)| p.starts_with("receipts/"));
    receipts
        .map(|(_, bytes)| json::parse(&bytes).unwrap())
        .filter(|r| r.get("cell").and_then(|c| c.get("fn")).and_then(Value::as_str) == Some("total"))
        .max_by_key(|r| (st(r, "tx"), st(r, "asof"), st(r, "issued")))
        .map(|r| st(&r, "value"))
        .expect("a receipt of total in the folder")
}

/// The history, each command run by `run` with the publisher's home: (exit status, stdout, stderr).
fn first_publish_and_the_next(dir: &Path, run: impl Fn(&Path, &[&str]) -> (i32, String, String)) {
    let home = publisher_home(dir);
    let folder = dir.join("site");
    let publish = |name: &str, lines: &[String]| {
        let file = write_lines(dir, name, lines);
        let (folder, file) = (folder.to_string_lossy(), file.to_string_lossy());
        run(&home, &["publish", "--to-folder", &folder, "--host", HOST, "--own", &file])
    };
    let check = |what: &str| {
        let (code, out, err) = run(&home, &["check-folder", &folder.to_string_lossy()]);
        assert_eq!(code, 0, "{what}: check-folder\nstdout: {out}\nstderr: {err}");
    };
    let made = format!("made a key for {HOST}");

    let (code, out, err) = publish("first.jsonl", &first_lines());
    assert_eq!(code, 0, "the first publish, with no key yet\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(&made), "it says that it made the key: {err}");
    let key = st(&report(&out), "key");
    let held = std::fs::read(&key).unwrap();
    assert_eq!(total(&folder), "10");
    check("the first publish");

    let (code, out, err) = publish("second.jsonl", &[row("2", "5")]);
    assert_eq!(code, 0, "the second publish\nstdout: {out}\nstderr: {err}");
    assert!(!err.contains(&made), "no second key: {err}");
    assert_eq!(st(&report(&out), "key"), key);
    assert_eq!(std::fs::read(&key).unwrap(), held, "the same key");
    assert_eq!(total(&folder), "15");
    check("the second publish");
}

#[test]
fn the_first_publish_to_a_folder_makes_a_key_and_works() {
    let dir = TempDir::new("first-key");
    first_publish_and_the_next(dir.path(), dm);
}

/// The child of the test below; without its variable it does nothing.
#[test]
fn child_runs_the_command_line() {
    let Ok(args) = std::env::var(CHILD) else { return };
    let args: Vec<String> = args.split(SEP).map(str::to_string).collect();
    let code = datumesh_local::cli::run(&args, &mut std::io::stdout().lock(), &mut std::io::stderr().lock());
    std::process::exit(code);
}

#[test]
fn the_first_publish_works_in_a_process_of_its_own() {
    let dir = TempDir::new("first-key-process");
    first_publish_and_the_next(dir.path(), |home, args| {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "child_runs_the_command_line", "--nocapture", "--test-threads=1", "-q"]);
        for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("DATUMESH_")) {
            c.env_remove(name);
        }
        let out = c.env("DATUMESH_HOME", home).env(CHILD, args.join(&SEP.to_string())).output().unwrap();
        // The harness writes a line of its own before the child's; `report` finds the one that is JSON.
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code().unwrap_or(-1), text(&out.stdout), text(&out.stderr))
    });
}
