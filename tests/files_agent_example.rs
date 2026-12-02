//! The agent example (the user's acceptance for files publishing: "one example an agent can follow from start to
//! finish"): `docs/publish-to-folder.md`, run. Every ```sh block of the page is run in order in an empty directory, and
//! every ```text block is checked against the output of the ```sh block before it, so the page can never drift from
//! the command.
//!
//! * A line `export NAME="value"` sets a variable (`$PWD` is the directory); `DATUMESH_HOME` is passed to the command.
//! * A command `datumesh ...` runs in process (`datumesh_local::cli::run`, with `--home $DATUMESH_HOME`), its words
//!   split as a POSIX shell splits them (single and double quotes, `$NAME`). It must exit 0; `get` may exit 3 (not
//!   covered is an answer), which its text block then shows.
//! * Any other lines (with their here-documents) run with `sh -e` in the directory, and must exit 0.
//! * `127.0.0.1:8000`, the page's dry-run server, becomes the port of a loopback static server serving `site/` (the
//!   tests' `StaticServer`, in place of `python3 -m http.server` and of the real host). Blocks marked ```sh no-run are
//!   not run.
//! * A text block's every line matches a line of the output (stdout and stderr), `...` matching any text.
//!
//! Written before the command exists: today the page's `publish --to-folder` is a usage error, so the test fails there.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::TempDir;
use files_host::StaticServer;

const PAGE: &str = "docs/publish-to-folder.md";

/// A fenced block of the page: its info string and its lines.
struct Block {
    info: String,
    lines: Vec<String>,
    at: usize,
}

fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut current: Option<Block> = None;
    for (n, line) in text.lines().enumerate() {
        if let Some(rest) = line.strip_prefix("```") {
            match current.take() {
                Some(b) => out.push(b),
                None => current = Some(Block { info: rest.trim().to_string(), lines: Vec::new(), at: n + 1 }),
            }
        } else if let Some(b) = current.as_mut() {
            b.lines.push(line.to_string());
        }
    }
    assert!(current.is_none(), "{PAGE}: an unclosed block");
    out
}

/// Expands `$NAME` and `${NAME}`.
fn expand(s: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '$' && i + 1 < c.len() && (c[i + 1] == '{' || c[i + 1].is_ascii_alphabetic() || c[i + 1] == '_') {
            let braced = c[i + 1] == '{';
            let mut j = if braced { i + 2 } else { i + 1 };
            let start = j;
            while j < c.len() && (c[j].is_ascii_alphanumeric() || c[j] == '_') {
                j += 1;
            }
            let name: String = c[start..j].iter().collect();
            out.push_str(vars.get(&name).map(String::as_str).unwrap_or(""));
            i = if braced { j + 1 } else { j };
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// Splits a command line into words as a POSIX shell does (quotes, `$NAME`, backslash outside quotes).
fn words(line: &str, vars: &BTreeMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\'' => {
                in_word = true;
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                    word.push(c);
                }
            }
            '"' => {
                in_word = true;
                let mut inner = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => {
                            if let Some(n) = chars.next() {
                                inner.push(n);
                            }
                        }
                        _ => inner.push(c),
                    }
                }
                word.push_str(&expand(&inner, vars));
            }
            '\\' => {
                in_word = true;
                if let Some(n) = chars.next() {
                    word.push(n);
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '$' => {
                in_word = true;
                let mut name = String::from("$");
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_alphanumeric() || n == '_' || n == '{' || n == '}' {
                        name.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                word.push_str(&expand(&name, vars));
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        out.push(word);
    }
    out
}

/// Whether `line` matches `pattern`, where `...` matches any text.
fn matches(pattern: &str, line: &str) -> bool {
    let parts: Vec<&str> = pattern.split("...").collect();
    if parts.len() == 1 {
        return pattern == line;
    }
    let mut rest = line;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

/// One unit of a block: an export, a `datumesh` command, or a shell script.
enum Unit {
    Export(String, String),
    Datumesh(String),
    Shell(String),
}

fn units(lines: &[String]) -> Vec<Unit> {
    // Join continuation lines first.
    let mut joined: Vec<String> = Vec::new();
    let mut pending = String::new();
    for l in lines {
        if let Some(stripped) = l.strip_suffix('\\') {
            pending.push_str(stripped);
            pending.push(' ');
        } else {
            pending.push_str(l);
            joined.push(std::mem::take(&mut pending));
        }
    }
    let mut out = Vec::new();
    let mut script = String::new();
    let mut it = joined.into_iter();
    while let Some(line) = it.next() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("export ") {
            if !script.is_empty() {
                out.push(Unit::Shell(std::mem::take(&mut script)));
            }
            let (name, value) = rest.split_once('=').expect("export NAME=value");
            out.push(Unit::Export(name.trim().to_string(), value.trim().trim_matches('"').to_string()));
        } else if t.starts_with("datumesh ") {
            if !script.is_empty() {
                out.push(Unit::Shell(std::mem::take(&mut script)));
            }
            out.push(Unit::Datumesh(t.to_string()));
        } else {
            script.push_str(&line);
            script.push('\n');
            if let Some(at) = line.find("<<") {
                let delim = line[at + 2..].trim().trim_matches('\'').trim_matches('"').to_string();
                for body in it.by_ref() {
                    script.push_str(&body);
                    script.push('\n');
                    if body == delim {
                        break;
                    }
                }
            }
        }
    }
    if !script.trim().is_empty() {
        out.push(Unit::Shell(script));
    }
    out
}

#[test]
fn the_publish_to_folder_walkthrough_runs_as_written() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGE)).unwrap();
    let dir = TempDir::new("agent-example");
    let work: PathBuf = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let server = StaticServer::start(&work.join("site"));
    let port = server.addr.port().to_string();
    let cwd = std::env::current_dir().unwrap();
    std::env::set_current_dir(&work).unwrap();

    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    vars.insert("PWD".into(), work.to_string_lossy().into_owned());
    let mut last_output: Option<(usize, String)> = None;
    let mut ran = Vec::new();
    let mut checked = 0;
    for b in blocks(&text) {
        match b.info.as_str() {
            "sh" => {
                let mut output = String::new();
                for unit in units(&b.lines) {
                    match unit {
                        Unit::Export(name, value) => {
                            let value = expand(&value, &vars);
                            vars.insert(name, value);
                        }
                        Unit::Datumesh(line) => {
                            let line = line.replace("127.0.0.1:8000", &format!("127.0.0.1:{port}"));
                            let w = words(&line, &vars);
                            let home =
                                vars.get("DATUMESH_HOME").expect("the page sets DATUMESH_HOME before any command");
                            let mut args = vec!["--home".to_string(), home.clone()];
                            args.extend(w[1..].iter().cloned());
                            let (mut out, mut err) = (Vec::new(), Vec::new());
                            let code = datumesh_local::cli::run(&args, &mut out, &mut err);
                            let (out, err) = (String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap());
                            let allowed = code == 0 || (code == 3 && w.get(1).map(String::as_str) == Some("get"));
                            assert!(allowed, "{PAGE}:{}: `{line}` exits {code}\nstdout: {out}\nstderr: {err}", b.at);
                            output.push_str(&out);
                            output.push_str(&err);
                            ran.push(w[1..].join(" "));
                        }
                        Unit::Shell(script) => {
                            let script = script.replace("127.0.0.1:8000", &format!("127.0.0.1:{port}"));
                            let o = std::process::Command::new("sh")
                                .arg("-ec")
                                .arg(&script)
                                .current_dir(&work)
                                .envs(vars.iter().filter(|(k, _)| k.as_str() != "PWD"))
                                .output()
                                .unwrap();
                            let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
                            assert!(
                                o.status.success(),
                                "{PAGE}:{}: the script exits {}\n{script}\n{out}\n{err}",
                                b.at,
                                o.status
                            );
                            output.push_str(&out);
                            output.push_str(&err);
                        }
                    }
                }
                last_output = Some((b.at, output));
            }
            "text" => {
                let (at, output) = last_output.take().unwrap_or_else(|| panic!("{PAGE}:{}: output of what?", b.at));
                for want in b.lines.iter().filter(|l| !l.is_empty()) {
                    assert!(
                        output.lines().any(|l| matches(want, l)),
                        "{PAGE}:{}: the output of the block at line {at} has no line matching\n  {want}\noutput:\n{output}",
                        b.at
                    );
                }
                checked += 1;
            }
            _ => last_output = None,
        }
    }
    std::env::set_current_dir(cwd).unwrap();
    // The page keeps its steps: publish to a folder, then read a cell back from the served folder.
    assert!(ran.iter().any(|c| c.starts_with("publish --to-folder site --host example.org")), "{ran:?}");
    assert!(ran.iter().any(|c| c.starts_with("get ")), "{ran:?}");
    assert!(checked >= 4, "the page shows its outputs ({checked} checked)");
    assert!(server.paths().iter().any(|p| p.starts_with("/receipts/")), "the cell was read from the served folder");
}

#[test]
fn the_runner_splits_and_matches_as_a_shell_would() {
    let mut vars = BTreeMap::new();
    vars.insert("H".to_string(), "/tmp/h".to_string());
    assert_eq!(
        words(r#"datumesh get 'a(b: "x", c: 1)' "$H/k" x\ y"#, &vars),
        vec!["datumesh", "get", r#"a(b: "x", c: 1)"#, "/tmp/h/k", "x y"]
    );
    assert!(matches("ok (read...", "ok (read from the files"));
    assert!(matches("...signer example.org#...", "ok (x); signer example.org#abc"));
    assert!(matches(r#"..."outcome":"ok"..."#, r#"{"asof":"t","outcome":"ok","receipt":{}}"#));
    assert!(!matches("site/receipts/....json", "site/versions/a.json"));
    assert!(matches("site/receipts/....json", "site/receipts/ab12.json"));
}
