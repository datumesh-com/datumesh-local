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
//! * The block marked ```sh install, the page's one install command, is not run here (a `cargo install` is minutes):
//!   `the_install_line_names_the_trial_build` checks that it is exactly `cargo install --git <CLI_REPO> --branch
//!   <CLI_BRANCH> <CLI_CRATE>` and that the page names no other install; the ignored
//!   `the_install_lines_branch_depends_on_this_repos_branch` (CI's `install-line` job) checks that the CLI branch's
//!   Cargo.toml builds the crate `datumesh` on this repository's `files-publishing` branch; and the same job runs the
//!   line. So an install line that installs nothing, or installs a build without files publishing, fails
//!   (RULINGS-2026-11-30.md, the publishing trial rerun, item 4).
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

/// The command's repository, branch and crate that the page's install line names: the trial build, until files
/// publishing is released (then the line becomes `cargo install datumesh` of the release, and these change with it).
const CLI_REPO: &str = "https://github.com/datumesh-com/datumesh";
const CLI_BRANCH: &str = "files-publishing";
const CLI_CRATE: &str = "datumesh";
/// This repository and the branch the trial build depends on (the branch this work is merged to).
const LIB_REPO: &str = "https://github.com/datumesh-com/datumesh-local";
const LIB_BRANCH: &str = "files-publishing";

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

/// The commands of the page's ```sh install block (comments and blank lines dropped).
fn install_block(text: &str) -> Vec<String> {
    let installs: Vec<Block> = blocks(text).into_iter().filter(|b| b.info == "sh install").collect();
    assert_eq!(installs.len(), 1, "{PAGE}: one ```sh install block, the install command");
    installs[0].lines.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
}

#[test]
fn the_install_line_names_the_trial_build() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGE)).unwrap();
    let commands = install_block(&text);
    let want = format!("cargo install --git {CLI_REPO} --branch {CLI_BRANCH} {CLI_CRATE}");
    assert_eq!(commands, vec![want], "{PAGE}: the install block installs the trial build, and nothing else");
    // No other install on the page: `cargo install datumesh` of crates.io has no files publishing yet.
    let elsewhere: Vec<&str> = {
        let mut in_install = false;
        text.lines()
            .filter(|l| {
                if l.starts_with("```") {
                    in_install = l.trim() == "```sh install";
                    return false;
                }
                !in_install && l.contains("cargo install")
            })
            .collect()
    };
    assert!(elsewhere.is_empty(), "{PAGE}: an install outside the install block: {elsewhere:?}");
    // The install block comes before the first command it is needed for.
    let install_at = text.find("```sh install").unwrap();
    let first_command = text.find("datumesh publish").unwrap();
    assert!(install_at < first_command, "{PAGE}: the install comes before the first datumesh command");
    // The repository this test names as LIB_REPO is this crate's.
    let manifest = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    assert!(manifest.contains(&format!("repository = \"{LIB_REPO}\"")), "LIB_REPO is this repository");
}

/// The quoted value of `key = "..."` in a TOML inline table or line.
fn toml_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let at = line.find(&format!("{key} = \""))? + key.len() + 4;
    line[at..].split('"').next()
}

#[test]
#[ignore = "network: CI's install-line job (fetches the CLI branch's Cargo.toml from GitHub)"]
fn the_install_lines_branch_depends_on_this_repos_branch() {
    let raw = format!(
        "{}/{CLI_BRANCH}/Cargo.toml",
        CLI_REPO.replace("https://github.com/", "https://raw.githubusercontent.com/")
    );
    let o = std::process::Command::new("curl").args(["-sSfL", "--retry", "3", &raw]).output().unwrap();
    assert!(o.status.success(), "{raw}: {}", String::from_utf8_lossy(&o.stderr));
    let toml = String::from_utf8(o.stdout).unwrap();
    // The crate named by the install line is the package there, with a binary `datumesh`.
    let package = toml.split("\n[").next().unwrap();
    assert_eq!(
        package.lines().find_map(|l| toml_value(l, "name")),
        Some(CLI_CRATE),
        "{raw}: the package is {CLI_CRATE}\n{toml}"
    );
    // It depends on this repository's branch, by git, not on a crates.io release.
    let dep = toml
        .lines()
        .find(|l| l.trim_start().starts_with("datumesh-local"))
        .unwrap_or_else(|| panic!("{raw}: no datumesh-local dependency\n{toml}"));
    let git = toml_value(dep, "git").map(|g| g.trim_end_matches(".git").trim_end_matches('/'));
    assert_eq!(git, Some(LIB_REPO), "{raw}: datumesh-local from this repository: {dep}");
    assert_eq!(toml_value(dep, "branch"), Some(LIB_BRANCH), "{raw}: on its {LIB_BRANCH} branch: {dep}");
}

#[test]
fn the_page_says_what_tx_asof_and_bound_mean() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGE)).unwrap();
    let heading = text
        .lines()
        .find(|l| l.starts_with("## ") && l.contains("`tx`") && l.contains("`asof`") && l.contains("`bound`"))
        .unwrap_or_else(|| panic!("{PAGE}: a section on `tx`, `asof` and `bound`"));
    let at = text.find(heading).unwrap();
    let section = &text[at..at + text[at + 3..].find("\n## ").map_or(text.len() - at, |n| n + 3)];
    // It cites the specification's rules, the order of the times and what a late bound does.
    for want in ["SPEC.md 8.2", "9.7", "9.10", "tx <= asof <= issued", "E_NAME_UNBOUND", "Worked choice"] {
        assert!(section.contains(want), "{PAGE}: the section on the times says {want:?}");
    }
}
