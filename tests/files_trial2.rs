//! Files publishing, the fixes of the publishing trial (P2, 3 Dec; RULINGS-2026-11-30.md, "the publishing trial
//! rerun", items 5 to 9). Item 4, the install line, is in `files_agent_example.rs`, with the page it checks.
//!
//! * Item 5, usage: `datumesh publish --help` answers (exit 0, on stdout) and lists `--to-folder` and `--host`; today
//!   it is `unknown option --help` (exit 2), what the trial's agents saw for every `<command> --help`. A missing value
//!   of `--to-folder` says a folder path is needed, also when the next word is another option (today `--to-folder
//!   --host example.org` takes `--host` as the folder).
//! * Item 6, a bound later than now: SPEC.md 9.7 allows a future start ("Future starts are allowed"), so `publish`
//!   writes it and **warns** in plain words, naming the function and the instant; a bound at or before now is not
//!   warned about. (Refusing would forbid what the specification allows: a name offered from a set instant.)
//! * Item 7, reading back over plain http: when https fails for a host (refused, or its name does not resolve), the
//!   `get` line names the way to read a folder served over plain http: a `peers` entry in the reader's
//!   `config.json`, which `docs/publish-to-folder.md` step 5 documents. Today the line ends at the transport error.
//! * Item 8, an unbound name read from files: the `get` line says where it was read (`read from the files at
//!   https://example.org/`), never `local store`, and for a future binding says when it starts. Today it is
//!   `not_covered (local store)`, what the trial's agents saw after a bound later than their clock.
//! * Item 9, a key inside the target folder: `publish --to-folder` refuses (exit 1) when the key file is anywhere under
//!   the folder it would write, whether the key is given with `--key` or is the home's `keys/<domain>.key`, before
//!   anything is written or a key is made; the message says the key would be published. Paths are compared after
//!   resolving `..` and symbolic links (macOS's temporary directory is one). A key in a sibling folder whose name
//!   starts with the folder's name is not inside it.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;

use std::path::{Path, PathBuf};

use common::TempDir;
use files_host::*;

// ---------------------------------------------------------------------------------------------------------------------
// Item 5: usage

#[test]
fn publish_help_lists_to_folder_and_host() {
    let dir = TempDir::new("trial2-help");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["publish", "--help"]);
    assert_eq!(code, 0, "publish --help answers\nstdout: {out}\nstderr: {err}");
    assert!(!err.contains("unknown option"), "--help is an option of publish: {err}");
    assert!(out.contains("--to-folder"), "the help lists --to-folder: {out}");
    assert!(out.contains("--host"), "the help lists --host: {out}");
}

/// The first line of a usage error (the usage text follows it).
fn first_line(err: &str) -> &str {
    err.lines().next().unwrap_or("")
}

#[test]
fn a_missing_to_folder_value_says_a_folder_path_is_needed() {
    let dir = TempDir::new("trial2-missing-folder");
    let home = publisher_home(dir.path());
    let (code, out, err) = dm(&home, &["publish", "--to-folder"]);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    let line = first_line(&err);
    assert!(line.contains("--to-folder") && line.contains("folder path"), "says a folder path is needed: {err}");
}

#[test]
fn an_option_after_to_folder_is_not_taken_as_its_folder() {
    let dir = TempDir::new("trial2-option-as-folder");
    let home = publisher_home(dir.path());
    let lines = write_lines(dir.path(), "lines.jsonl", &[function_line(RATE, RATE_SIG)]);
    let lines = lines.to_string_lossy().into_owned();
    let cwd_folder = dir.path().join("--host");
    let (code, out, err) = dm(&home, &["publish", "--to-folder", "--host", FILES_HOST, &lines]);
    assert_eq!(code, 2, "a usage error\nstdout: {out}\nstderr: {err}");
    let line = first_line(&err);
    assert!(line.contains("--to-folder") && line.contains("folder path"), "says a folder path is needed: {err}");
    assert!(!cwd_folder.exists() && !Path::new("--host").exists(), "no folder named --host is written");
}

// ---------------------------------------------------------------------------------------------------------------------
// Items 6 and 8: a bound later than now, and an unbound name read from files

/// Later than any clock these tests run under.
const FUTURE: &str = "2099-01-01T00:00:00.000000Z";

/// `rate`, bound from `FUTURE`, with no cell: a cell's `tx` is at or before now, so before the bound, and publish
/// refuses a cell of a name not bound as of its `tx` (today's "is not bound as of <tx>", which stays).
fn future_lines() -> Vec<String> {
    vec![format!(r#"{{"bound": "{FUTURE}", "function": {}, "signature": {RATE_SIG}}}"#, q(RATE))]
}

/// The lines of a past bound (`BOUND`): the same cell.
fn past_lines() -> Vec<String> {
    let d = day(1);
    vec![
        function_line(RATE, RATE_SIG),
        cell_line(RATE, &rate_args("EUR", "USD", &d), &number("1.1622"), &first_tx(&d), &first_tx(&d)),
    ]
}

fn publish(dir: &Path, folder: &Path, lines: &[String]) -> (i32, String, String) {
    let home = publisher_home(dir);
    let key = dir.join("example.org.key");
    write_fixed_key(&key);
    let input = write_lines(dir, "lines.jsonl", lines);
    publish_to_folder(&home, folder, Some(&key), &[&input])
}

#[test]
fn a_bound_later_than_now_is_written_with_a_warning_in_plain_words() {
    let dir = TempDir::new("trial2-future-bound");
    let folder = dir.path().join("site");
    let (code, out, err) = publish(dir.path(), &folder, &future_lines());
    assert_eq!(code, 0, "a future start is allowed (SPEC.md 9.7)\nstdout: {out}\nstderr: {err}");
    // Written: the bindings file starts the binding at the bound.
    let bindings = std::fs::read_to_string(folder.join(format!("bindings/{RATE}.json"))).unwrap();
    assert!(bindings.contains(FUTURE), "the binding starts at the bound: {bindings}");
    // Warned: one line naming the function and the instant, saying the name is unbound until then.
    let warning = err.lines().find(|l| l.to_ascii_lowercase().contains("warning"));
    let warning = warning.unwrap_or_else(|| panic!("a warning on stderr: {err}"));
    assert!(warning.contains(RATE), "the warning names the function: {warning}");
    assert!(warning.contains(FUTURE), "the warning names the bound: {warning}");
    assert!(warning.contains("unbound"), "the warning says the name is unbound until then: {warning}");
}

#[test]
fn a_bound_at_or_before_now_is_not_warned_about() {
    let dir = TempDir::new("trial2-past-bound");
    let folder = dir.path().join("site");
    let (code, out, err) = publish(dir.path(), &folder, &past_lines());
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(!err.to_ascii_lowercase().contains("warning"), "no warning for a past bound: {err}");
}

/// The `get` line's source text: the served origin, then the peers entry for the files host.
fn says(origin: &str) -> String {
    format!("read from the files at {origin}/ (peers entry for example.org")
}

/// The `get` line of stderr (the outcome and where it came from).
fn get_line(err: &str) -> String {
    err.lines()
        .find(|l| l.starts_with("not_covered") || l.starts_with("ok") || l.starts_with("error"))
        .unwrap_or_else(|| panic!("a get line on stderr: {err}"))
        .to_string()
}

#[test]
fn a_name_bound_in_the_future_read_from_files_says_files_not_local_store() {
    let dir = TempDir::new("trial2-unbound-future");
    let folder = dir.path().join("site");
    let (code, out, err) = publish(dir.path(), &folder, &future_lines());
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let server = StaticServer::start(&folder);
    let reader = reader_home(dir.path(), "reader", &server.origin());
    let (code, out, err) = dm(&reader, &["get", &rate_call("EUR", "USD", &day(1))]);
    assert_eq!(code, 3, "not covered\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    assert_eq!((st(&env, "outcome"), st(&env, "error")), ("not_covered".into(), "E_NAME_UNBOUND".into()), "{out}");
    let line = get_line(&err);
    assert!(!line.contains("local store"), "the name was read from the files, not the local store: {line}");
    assert!(line.contains(&says(&server.origin())), "the line says where the name was read: {line}");
    assert!(line.contains(FUTURE), "and when its binding starts: {line}");
    assert!(server.paths().iter().any(|p| p.starts_with("/bindings/")), "the bindings file was read");
}

#[test]
fn a_name_with_no_bindings_file_read_from_files_says_files_not_local_store() {
    let dir = TempDir::new("trial2-unbound-none");
    let folder = dir.path().join("site");
    let (code, out, err) = publish(dir.path(), &folder, &past_lines());
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let server = StaticServer::start(&folder);
    let reader = reader_home(dir.path(), "reader", &server.origin());
    // A name of the host that the folder does not bind (its bindings file is a 404).
    let call = format!(r#"{TEMP}(city: "paris", date: {})"#, day(1));
    let (code, out, err) = dm(&reader, &["get", &call]);
    assert_eq!(code, 3, "not covered\nstdout: {out}\nstderr: {err}");
    let env = envelope(&out);
    assert_eq!((st(&env, "outcome"), st(&env, "error")), ("not_covered".into(), "E_NAME_UNBOUND".into()), "{out}");
    let line = get_line(&err);
    assert!(!line.contains("local store"), "the name was looked up in the files, not the local store: {line}");
    assert!(line.contains(&says(&server.origin())), "the line says where the name was looked up: {line}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Item 7: https refused or failing names the plain-http way

/// A reader's home allowing `host`, with `peers` as given (the JSON text of the object).
fn home_with(dir: &Path, name: &str, host: &str, peers: &str) -> PathBuf {
    let home = dir.join(name);
    datumesh_local::Config::in_dir(&home).unwrap();
    let path = home.join("config.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text
        .replace(r#""allowlist": ["datumesh.com", "mesh-test.datumesh.com"]"#, &format!(r#""allowlist": ["{host}"]"#))
        .replace(r#""peers": {}"#, &format!(r#""peers": {peers}"#));
    assert!(text.contains(&format!(r#""allowlist": ["{host}"]"#)), "allowlist written");
    std::fs::write(&path, text).unwrap();
    home
}

/// A loopback port nothing listens on, and the socket that holds it: bound and never listening, so a connection
/// is refused and no other test can take the port while the caller keeps the socket.
fn closed_port() -> (u16, tokio::net::TcpSocket) {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = socket.local_addr().unwrap().port();
    (port, socket)
}

fn assert_names_the_plain_http_way(home: &Path, line: &str) {
    assert!(line.contains("plain http"), "the line says how to read a folder over plain http: {line}");
    assert!(line.contains("\"peers\""), "the line names the peers entry: {line}");
    let config = home.join("config.json");
    assert!(line.contains(&config.display().to_string()), "and the configuration file to put it in: {line}");
}

#[test]
fn https_refused_names_the_peers_entry_for_plain_http() {
    let dir = TempDir::new("trial2-https-refused");
    // As the trial: https to the host is refused (here a peers origin over https on a closed loopback port).
    let (port, _held) = closed_port();
    let peers = format!(r#"{{"{FILES_HOST}": "https://127.0.0.1:{port}"}}"#);
    let home = home_with(dir.path(), "reader", FILES_HOST, &peers);
    let (code, out, err) = dm(&home, &["get", &rate_call("EUR", "USD", &day(1))]);
    assert_eq!(code, 3, "no answer\nstdout: {out}\nstderr: {err}");
    let line = get_line(&err);
    assert!(line.to_ascii_lowercase().contains("refused"), "the transport error is kept: {line}");
    assert_names_the_plain_http_way(&home, &line);
}

#[test]
fn https_failing_names_the_peers_entry_for_plain_http() {
    let dir = TempDir::new("trial2-https-dns");
    // No peers entry, and a name under the reserved `.test` (RFC 6761) that never resolves.
    let host = "files.example.test";
    let home = home_with(dir.path(), "reader", host, "{}");
    let call = format!(r#"{host}/fx/rate(base: "EUR", quote: "USD", date: 2026-10-02)"#);
    let (code, out, err) = dm(&home, &["get", &call]);
    assert_eq!(code, 3, "no answer\nstdout: {out}\nstderr: {err}");
    let line = get_line(&err);
    assert_names_the_plain_http_way(&home, &line);
}

// ---------------------------------------------------------------------------------------------------------------------
// Item 9: a key inside the target folder

/// Every file under `dir`, relative, sorted (empty when `dir` does not exist).
fn files_under(dir: &Path) -> Vec<String> {
    snapshot(dir).into_keys().collect()
}

fn assert_refused_inside(code: i32, out: &str, err: &str, key_name: &str) {
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("would be published"), "the message says the key would be published: {err}");
    assert!(err.contains(key_name), "and names the key: {err}");
    assert!(out.trim().is_empty(), "no report: {out}");
}

#[test]
fn a_key_given_inside_the_target_folder_is_refused_and_nothing_is_written() {
    let dir = TempDir::new("trial2-key-inside");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    std::fs::create_dir_all(site.join("keys")).unwrap();
    let key = site.join("keys/example.org.key");
    write_fixed_key(&key);
    let input = write_lines(dir.path(), "lines.jsonl", &past_lines());
    // The folder named through `..`, so that a comparison of the strings as given would miss it.
    let folder = dir.path().join("elsewhere/../site");
    std::fs::create_dir_all(dir.path().join("elsewhere")).unwrap();
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key), &[&input]);
    assert_refused_inside(code, &out, &err, "example.org.key");
    assert_eq!(files_under(&site), vec!["keys/example.org.key".to_string()], "nothing written");
}

#[test]
fn the_homes_key_inside_the_target_folder_is_refused_before_it_is_made() {
    let dir = TempDir::new("trial2-home-inside");
    let site = dir.path().join("site");
    // The home inside the folder: its key would be <site>/home/keys/example.org.key.
    let home = site.join("home");
    datumesh_local::Config::in_dir(&home).unwrap();
    let before = files_under(&site);
    let input = write_lines(dir.path(), "lines.jsonl", &past_lines());
    let (code, out, err) = publish_to_folder(&home, &site, None, &[&input]);
    assert_refused_inside(code, &out, &err, "example.org.key");
    assert!(!home.join("keys/example.org.key").exists(), "no key is made");
    assert_eq!(files_under(&site), before, "nothing written");
}

#[test]
fn the_home_as_the_target_folder_is_refused() {
    let dir = TempDir::new("trial2-home-is-folder");
    let home = dir.path().join("home");
    datumesh_local::Config::in_dir(&home).unwrap();
    let before = files_under(&home);
    let input = write_lines(dir.path(), "lines.jsonl", &past_lines());
    let (code, out, err) = publish_to_folder(&home, &home, None, &[&input]);
    assert_refused_inside(code, &out, &err, "example.org.key");
    assert_eq!(files_under(&home), before, "nothing written");
}

#[test]
fn a_key_through_a_symbolic_link_into_the_target_folder_is_refused() {
    let dir = TempDir::new("trial2-key-symlink");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    std::fs::create_dir_all(site.join("private")).unwrap();
    write_fixed_key(&site.join("private/example.org.key"));
    // A link outside the folder to the key's directory inside it.
    std::os::unix::fs::symlink(site.join("private"), dir.path().join("keys-link")).unwrap();
    let key = dir.path().join("keys-link/example.org.key");
    let input = write_lines(dir.path(), "lines.jsonl", &past_lines());
    let (code, out, err) = publish_to_folder(&home, &site, Some(&key), &[&input]);
    assert_refused_inside(code, &out, &err, "example.org.key");
    assert_eq!(files_under(&site), vec!["private/example.org.key".to_string()], "nothing written");
}

#[test]
fn a_key_in_a_sibling_folder_sharing_the_prefix_is_not_inside() {
    let dir = TempDir::new("trial2-key-sibling");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    // `site-keys` starts with `site` but is not under it.
    std::fs::create_dir_all(dir.path().join("site-keys")).unwrap();
    let key = dir.path().join("site-keys/example.org.key");
    write_fixed_key(&key);
    let input = write_lines(dir.path(), "lines.jsonl", &past_lines());
    let (code, out, err) = publish_to_folder(&home, &site, Some(&key), &[&input]);
    assert_eq!(code, 0, "a key beside the folder is not inside it\nstdout: {out}\nstderr: {err}");
    assert!(site.join(".well-known/datumesh.json").exists());
    assert!(!files_under(&site).iter().any(|p| p.ends_with(".key")), "no key in the folder");
}
