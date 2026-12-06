//! Round 2 of the P4 fixes: the owner's orders of 6 Dec (/root/datumesh-libs/CONTRACT-p4-trial-fixes.md, "Round 2
//! (6 Dec)"). Written before the implementation.
//!
//! * R2-1, `datumesh check-folder --help` prints its own usage on stdout and exits 0.
//! * R2-2, a bad call (a usage error, exit 2) prints the error, its hint if there is one, then one last line
//!   `see: datumesh <cmd> --help`, and not the top-level usage. An unknown command names `see: datumesh --help`.
//! * R2-3, the signing key is `--signing-key` in both `publish` and `import-table`; publish keeps `--key` as an alias
//!   (for `--to-folder` and for `--to <mesh>`).
//! * R2-4, import-table's help says `--to-folder` writes a folder for the host of the function's namespace.
//! * R2-5, `E_SOURCE_MISSING` is renamed `E_ORIGIN_UNDECLARED` (the data's origin, own or relayed, was not declared).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::path::{Path, PathBuf};

use common::TempDir;
use files_host::{
    cell_line, dm, first_tx, function_line, number, publisher_home, rate_args, snapshot, write_fixed_key, write_lines,
    FILES_HOST, RATE, RATE_SIG,
};
use table_import::{data, path_str, trial_flags, CO2};

fn sv(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn run(home: &Path, args: &[String]) -> (i32, String, String) {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    dm(home, &a)
}

fn rate_cell(i: usize) -> String {
    let d = files_host::day(i);
    cell_line(RATE, &rate_args("EUR", "USD", &d), &number(&format!("1.16{i}")), &first_tx(&d), &first_tx(&d))
}

/// The `checked <folder>: <n> of <m> receipts verify against its key document` line of stderr: (n, m).
fn checked(err: &str) -> (usize, usize) {
    let line = err
        .lines()
        .find(|l| l.starts_with("checked ") && l.ends_with(" receipts verify against its key document"))
        .unwrap_or_else(|| panic!("a `checked <folder>: <n> of <m> receipts verify ...` line on stderr:\n{err}"));
    let w: Vec<&str> = line.rsplit(": ").next().unwrap().split(' ').collect();
    (w[0].parse().unwrap(), w[2].parse().unwrap())
}

/// A publisher's home, the fixed key at `<dir>/example.org.key` (outside the folder) and a publish file of one function
/// and two cells with no source: (home, key, input, site).
fn setup(dir: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let home = publisher_home(dir);
    let key = dir.join("example.org.key");
    write_fixed_key(&key);
    let input = write_lines(dir, "lines.jsonl", &[function_line(RATE, RATE_SIG), rate_cell(0), rate_cell(1)]);
    (home, key, input, dir.join("site"))
}

// =====================================================================================================================
// R2-1: check-folder --help

#[test]
fn r2_1_check_folder_help_prints_its_own_usage_on_stdout() {
    let dir = TempDir::new("r2-1-help");
    let home = publisher_home(dir.path());
    let (code, out, err) = run(&home, &sv(&["check-folder", "--help"]));
    assert_eq!(code, 0, "check-folder --help answers\nstdout: {out}\nstderr: {err}");
    assert!(out.contains("check-folder <dir> [--host <domain>]"), "its usage: {out}");
    assert!(out.lines().filter(|l| !l.trim().is_empty()).count() >= 2, "the usage and a line on what it does: {out}");
    assert!(!out.lines().any(|l| l.starts_with("usage: datumesh [--home")), "not the top-level usage: {out}");
    assert!(!err.contains("unknown option") && !err.contains("not a folder"), "--help is not a folder: {err}");
}

// =====================================================================================================================
// R2-2: a bad call prints the error, its hint, then `see: datumesh <cmd> --help`; not the top-level usage

/// A usage error's stderr: exit 2, the first line holds `error`, at most an error, a hint and the see line, the last
/// line is `see`, and none of the top-level usage.
fn assert_bad_call(what: &str, (code, out, err): (i32, String, String), error: &str, see: &str) {
    assert_eq!(code, 2, "{what}: a usage error\nstdout: {out}\nstderr: {err}");
    let lines: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(!lines.is_empty() && lines[0].contains(error), "{what}: the first line is the error ({error}): {err}");
    assert_eq!(lines.last().copied(), Some(see), "{what}: the last line names the help: {err}");
    assert_eq!(lines.iter().filter(|l| l.starts_with("see: ")).count(), 1, "{what}: one see line: {err}");
    assert!(lines.len() <= 3, "{what}: the error, its hint if any, the see line, nothing more: {err}");
    assert!(!err.lines().any(|l| l.starts_with("usage: datumesh [--home")), "{what}: no top-level usage: {err}");
    assert!(!err.lines().any(|l| l.starts_with("  get <request>")), "{what}: no command list: {err}");
}

#[test]
fn r2_2_check_folder_with_no_dir_names_its_help() {
    let dir = TempDir::new("r2-2-check-folder");
    let home = publisher_home(dir.path());
    let got = run(&home, &sv(&["check-folder"]));
    assert_bad_call("check-folder", got, "check-folder", "see: datumesh check-folder --help");
}

#[test]
fn r2_2_publish_to_folder_with_no_input_names_publish_help() {
    let dir = TempDir::new("r2-2-publish");
    let (home, _, _, site) = setup(dir.path());
    let args = sv(&["publish", "--to-folder", &path_str(&site), "--host", FILES_HOST, "--own"]);
    let got = run(&home, &args);
    assert_bad_call("publish --to-folder", got, "publish file", "see: datumesh publish --help");
    assert!(snapshot(&site).is_empty(), "nothing written");
}

#[test]
fn r2_2_import_table_without_a_licence_names_import_table_help() {
    let dir = TempDir::new("r2-2-import");
    let home = publisher_home(dir.path());
    let mut flags = trial_flags(CO2);
    let at = flags.iter().position(|a| a == "--licence").unwrap();
    flags.drain(at..at + 2);
    let mut args = sv(&["import-table", &path_str(&data("co2.csv"))]);
    args.extend(flags);
    args.extend(sv(&["--out", &path_str(&dir.path().join("out.jsonl"))]));
    let got = run(&home, &args);
    assert_bad_call("import-table", got, "--licence is required", "see: datumesh import-table --help");
    assert!(!dir.path().join("out.jsonl").exists(), "nothing written");
}

#[test]
fn r2_2_an_unknown_option_to_get_names_get_help() {
    let dir = TempDir::new("r2-2-get");
    let home = publisher_home(dir.path());
    let got = run(&home, &sv(&["--offline", "get", "--nonesuch", "local/x"]));
    assert_bad_call("get", got, "unknown option --nonesuch", "see: datumesh get --help");
}

#[test]
fn r2_2_an_unknown_command_names_the_top_level_help() {
    let dir = TempDir::new("r2-2-unknown");
    let home = publisher_home(dir.path());
    let got = run(&home, &sv(&["nonesuch"]));
    assert_bad_call("nonesuch", got, "nonesuch", "see: datumesh --help");
}

// =====================================================================================================================
// R2-3: the signing key is --signing-key in both commands; publish keeps --key as an alias

/// `publish --to-folder <site> --host example.org <flag> <key> --own <input>`: it publishes with the given key (no key
/// is made in the home) and every receipt verifies.
fn publishes_with(flag: &str) {
    let dir = TempDir::new(&format!("r2-3-publish{flag}"));
    let (home, key, input, site) = setup(dir.path());
    let mut args =
        sv(&["publish", "--to-folder", &path_str(&site), "--host", FILES_HOST, flag, &path_str(&key), "--own"]);
    args.push(path_str(&input));
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "publish --to-folder {flag} <file>\nstdout: {out}\nstderr: {err}");
    let (n, m) = checked(&err);
    assert!(n == m && m >= 2, "every receipt verifies ({n} of {m}): {err}");
    assert!(!home.join("keys/example.org.key").exists(), "the given key is used, none is made in the home");
}

#[test]
fn r2_3_publish_to_folder_takes_signing_key() {
    publishes_with("--signing-key");
}

#[test]
fn r2_3_publish_to_folder_still_takes_key_as_an_alias() {
    publishes_with("--key");
}

/// `publish --to <mesh> --namespace example.org <flag> <key> local/nonesuch` is not a usage error: the flag is taken
/// as the key (what happens after, with nothing defined and no mesh listening, is not pinned here).
fn publish_to_mesh_takes(flag: &str) {
    let dir = TempDir::new(&format!("r2-3-mesh{flag}"));
    let (home, key, _, _) = setup(dir.path());
    let args = sv(&[
        "publish",
        "--to",
        "http://127.0.0.1:9",
        "--namespace",
        FILES_HOST,
        flag,
        &path_str(&key),
        "local/nonesuch",
    ]);
    let (code, out, err) = run(&home, &args);
    assert_ne!(code, 2, "publish --to {flag}: not a usage error\nstdout: {out}\nstderr: {err}");
    assert!(!err.contains("unknown option"), "{flag} is an option of publish --to: {err}");
    assert!(!err.contains("--namespace and --key"), "{flag} is taken as the key: {err}");
}

#[test]
fn r2_3_publish_to_a_mesh_takes_signing_key() {
    publish_to_mesh_takes("--signing-key");
}

#[test]
fn r2_3_publish_to_a_mesh_still_takes_key_as_an_alias() {
    publish_to_mesh_takes("--key");
}

#[test]
fn r2_3_publish_help_and_usage_name_signing_key() {
    let dir = TempDir::new("r2-3-help");
    let home = publisher_home(dir.path());
    let (code, out, _) = run(&home, &sv(&["publish", "--help"]));
    assert_eq!(code, 0);
    let folder = out.lines().find(|l| l.contains("--to-folder")).unwrap_or_else(|| panic!("a --to-folder form: {out}"));
    assert!(folder.contains("--signing-key"), "the --to-folder form names --signing-key: {out}");
    let mesh = out.lines().find(|l| l.contains("--to <")).unwrap_or_else(|| panic!("a --to <mesh> form: {out}"));
    assert!(mesh.contains("--signing-key"), "the --to form names --signing-key: {out}");
    let (_, help, _) = run(&home, &sv(&["--help"]));
    let line = help.lines().find(|l| l.contains("publish --to-folder")).unwrap_or_else(|| panic!("{help}"));
    assert!(line.contains("--signing-key"), "datumesh --help: publish --to-folder names --signing-key: {help}");
}

#[test]
fn r2_3_import_table_keeps_signing_key() {
    let dir = TempDir::new("r2-3-import-help");
    let home = publisher_home(dir.path());
    let (code, out, _) = run(&home, &sv(&["import-table", "--help"]));
    assert_eq!(code, 0);
    assert!(out.contains("--to-folder <dir> [--signing-key <file>]"), "import-table --help: {out}");
}

/// A key inside the folder, given by `flag`: refused with E_KEY_IN_FOLDER and nothing written.
fn key_inside_refused_with(flag: &str) {
    let dir = TempDir::new(&format!("r2-3-inside{flag}"));
    let (home, _, input, site) = setup(dir.path());
    let key = site.join("example.org.key");
    std::fs::create_dir_all(&site).unwrap();
    write_fixed_key(&key);
    let mut args =
        sv(&["publish", "--to-folder", &path_str(&site), "--host", FILES_HOST, flag, &path_str(&key), "--own"]);
    args.push(path_str(&input));
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_KEY_IN_FOLDER") && err.contains("would be published"), "{err}");
    assert_eq!(snapshot(&site).into_keys().collect::<Vec<_>>(), vec!["example.org.key".to_string()], "nothing written");
}

#[test]
fn r2_3_a_signing_key_inside_the_folder_is_refused_by_publish() {
    key_inside_refused_with("--signing-key");
}

#[test]
fn r2_3_a_key_alias_inside_the_folder_is_refused_by_publish() {
    key_inside_refused_with("--key");
}

// =====================================================================================================================
// R2-4: import-table's help names the function's namespace for --to-folder

#[test]
fn r2_4_import_table_help_says_to_folder_writes_for_the_host_of_the_namespace() {
    let dir = TempDir::new("r2-4-help");
    let home = publisher_home(dir.path());
    let (code, out, _) = run(&home, &sv(&["import-table", "--help"]));
    assert_eq!(code, 0);
    assert!(!out.contains("source's host"), "no longer the source's host: {out}");
    let text = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let at = text.find("--to-folder writes").unwrap_or_else(|| panic!("a `--to-folder writes ...` sentence: {out}"));
    let sentence = text[at..].split(['.', ';']).next().unwrap();
    assert!(sentence.contains("namespace"), "it names the function's namespace: {sentence}");
}

// =====================================================================================================================
// R2-5: E_SOURCE_MISSING becomes E_ORIGIN_UNDECLARED

#[test]
fn r2_5_publish_without_own_or_source_names_e_origin_undeclared() {
    let dir = TempDir::new("r2-5-refused");
    let (home, _, input, site) = setup(dir.path());
    let args = sv(&["publish", "--to-folder", &path_str(&site), "--host", FILES_HOST, &path_str(&input)]);
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_ORIGIN_UNDECLARED"), "names the code: {err}");
    assert!(!err.contains("E_SOURCE_MISSING") && !out.contains("E_SOURCE_MISSING"), "not the old code: {err}");
    assert!(err.contains("2 of 2 cell lines carry no source"), "counts the lines: {err}");
    assert!(err.contains("--own") && err.contains("\"source\""), "names both ways out: {err}");
    assert!(snapshot(&site).is_empty(), "nothing written");
}

#[test]
fn r2_5_the_old_code_is_nowhere_in_the_source() {
    fn walk(dir: &Path, found: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, found);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                for (i, l) in text.lines().enumerate() {
                    if l.contains("E_SOURCE_MISSING") {
                        found.push(format!("{}:{}: {l}", p.display(), i + 1));
                    }
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
    assert!(found.is_empty(), "E_SOURCE_MISSING is renamed E_ORIGIN_UNDECLARED:\n{}", found.join("\n"));
}
