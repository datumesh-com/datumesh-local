//! The owner's rulings of 6 Dec on P5 (/root/datumesh-libs/CONTRACT-p4-trial-fixes.md, "Round 4: P5 rulings (6 Dec)").
//! Written before the implementation.
//!
//! * R1, `--retrieved` with `--relayed-from` in import-table: required (`E_RETRIEVED_MISSING`, refused before anything
//!   is written and before a key is made); an instant, a bare date (written as midnight UTC, with a note) or `now` (the
//!   clock); anything else is `E_CANON_INSTANT`. The refusals show the three forms. `--own` with `--retrieved` is as
//!   today.
//! * R2, a bindings file that answers 404 is still `E_NAME_UNBOUND` (SPEC 9.10), and the answer names the bindings
//!   file's URL and `status 404`.
//! * R3, only usage errors end with `see: datumesh <cmd> --help`; a refusal (an E-coded error after the parse
//!   succeeded) does not.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::TempDir;
use files_host::{
    cell_line, dm, envelope, first_tx, function_line, jcs, number, publisher_home, rate_args, rate_call, reader_home,
    snapshot, st, write_fixed_key, write_lines, FILES_HOST, RATE, RATE_SIG,
};
use table_import::{
    cells, data, import, import_report, is_instant, now_instant, path_str, read_lines, str_of, trial_flags,
    trial_flags_now, trial_flags_unowned, with_out, CO2, ROWS,
};

fn sv(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn run(home: &Path, args: &[String]) -> (i32, String, String) {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    dm(home, &a)
}

/// No line of stderr is the `see: datumesh <cmd> --help` line of a usage error.
fn assert_no_see_line(what: &str, err: &str) {
    assert!(
        !err.lines().any(|l| l.starts_with("see: ")),
        "{what} is a refusal, not a usage error: no see line:\n{err}"
    );
}

// =====================================================================================================================
// R1: --retrieved with --relayed-from

/// The instant form the hint shows.
const HINT_INSTANT: &str = "2025-03-14T09:30:00Z";
/// The bare-date form the hint shows.
const HINT_DATE: &str = "2025-03-14";

/// Whether `w` occurs in `text` as a word (between characters that are not letters or digits).
fn has_word(text: &str, w: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == w)
}

/// The hint of a `--retrieved` refusal shows all three forms: an instant, a bare date and `now`.
fn assert_shows_the_three_forms(err: &str) {
    assert!(err.contains(HINT_INSTANT), "the hint shows an instant ({HINT_INSTANT}): {err}");
    let bare = err.match_indices(HINT_DATE).any(|(i, _)| !err[i + HINT_DATE.len()..].starts_with('T'));
    assert!(bare, "the hint shows a bare date ({HINT_DATE}, not followed by T): {err}");
    assert!(has_word(err, "now"), "the hint shows `now`: {err}");
}

/// The trial's flags (relayed from ourworldindata.org, asof and bound `T0`), with `--retrieved <r>` when given and with
/// no `--retrieved` otherwise (whatever the shared flags carry).
fn flags_with(mut flags: Vec<String>, retrieved: Option<&str>) -> Vec<String> {
    while let Some(at) = flags.iter().position(|a| a == "--retrieved") {
        flags.drain(at..at + 2);
    }
    if let Some(r) = retrieved {
        flags.extend(["--retrieved".to_string(), r.to_string()]);
    }
    flags
}

/// `import-table co2.csv <flags> --out <dir>/out.jsonl` from a fresh publisher home: (code, stdout, stderr, the file).
fn import_out(dir: &Path, flags: &[String]) -> (i32, String, String, PathBuf) {
    let home = publisher_home(dir);
    let file = dir.join("out.jsonl");
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &with_out(flags, &file));
    (code, out, err, file)
}

/// Every cell line's `source.retrieved`.
fn retrieved_of(file: &Path) -> Vec<String> {
    let lines = read_lines(file);
    let cs = cells(&lines);
    assert_eq!(cs.len(), ROWS.len(), "every row written");
    cs.iter()
        .map(|c| str_of(c.get("source").unwrap_or_else(|| panic!("a source member: {}", jcs(c))), "retrieved"))
        .collect()
}

#[test]
fn r1_relayed_from_without_retrieved_is_refused_before_anything_is_written_or_a_key_is_made() {
    let dir = TempDir::new("r1-missing-folder");
    let home = publisher_home(dir.path());
    let site = dir.path().join("site");
    let mut flags = flags_with(trial_flags(CO2), None);
    flags.extend(["--to-folder".to_string(), path_str(&site)]);
    let (code, out, err) = import(&home, &path_str(&data("co2.csv")), &flags);
    assert_eq!(code, 1, "a refusal (exit 1)\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_RETRIEVED_MISSING"), "names the code: {err}");
    assert!(err.contains("--retrieved") && err.contains("fetched"), "says to give when the data was fetched: {err}");
    assert_shows_the_three_forms(&err);
    assert_no_see_line("E_RETRIEVED_MISSING", &err);
    assert!(!out.contains("\"written\""), "no report: {out}");
    assert!(!site.exists() || snapshot(&site).is_empty(), "nothing written in the folder");
    assert!(!home.join("keys").join(format!("{FILES_HOST}.key")).exists(), "no key is made");

    let dir = TempDir::new("r1-missing-out");
    let (code, out, err, file) = import_out(dir.path(), &flags_with(trial_flags(CO2), None));
    assert_eq!(code, 1, "refused with --out too\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_RETRIEVED_MISSING"), "{err}");
    assert!(!file.exists(), "no lines written");
}

#[test]
fn r1_a_bare_date_is_written_as_midnight_utc_with_a_note() {
    let dir = TempDir::new("r1-bare-date");
    let (code, out, err, file) = import_out(dir.path(), &flags_with(trial_flags(CO2), Some("2026-11-28")));
    assert_eq!(code, 0, "a bare date is taken\nstdout: {out}\nstderr: {err}");
    for r in retrieved_of(&file) {
        assert_eq!(r, "2026-11-28T00:00:00.000000Z", "a date is midnight UTC, in the canonical instant form");
    }
    let want =
        "import-table: note: --retrieved 2026-11-28 is a date; written as 2026-11-28T00:00:00.000000Z (midnight UTC)";
    assert!(err.lines().any(|l| l == want), "the note on stderr:\n  {want}\nstderr:\n{err}");
    assert_eq!(import_report(&out).get("written").and_then(|v| v.as_str()), Some("12"), "every row written: {out}");
}

#[test]
fn r1_an_instant_is_written_as_given_in_canonical_form_with_no_note() {
    let dir = TempDir::new("r1-instant");
    let (code, out, err, file) =
        import_out(dir.path(), &flags_with(trial_flags(CO2), Some("2026-11-27T12:00:00.000000Z")));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for r in retrieved_of(&file) {
        assert_eq!(r, "2026-11-27T12:00:00.000000Z", "written as given");
    }
    assert!(!err.contains("--retrieved"), "no note for an instant: {err}");

    // The hint's instant form (no fraction) is taken and written in the canonical form (3.3).
    let dir = TempDir::new("r1-instant-short");
    let (code, out, err, file) = import_out(dir.path(), &flags_with(trial_flags(CO2), Some("2026-11-27T09:30:00Z")));
    assert_eq!(code, 0, "the hint's instant form is taken\nstdout: {out}\nstderr: {err}");
    for r in retrieved_of(&file) {
        assert_eq!(r, "2026-11-27T09:30:00.000000Z", "written in the canonical form");
    }
    assert!(!err.contains("--retrieved"), "no note for an instant: {err}");
}

#[test]
fn r1_now_takes_the_clock_within_the_run() {
    let dir = TempDir::new("r1-now");
    let before = now_instant();
    let (code, out, err, file) = import_out(dir.path(), &flags_with(trial_flags_now(CO2), Some("now")));
    let after = now_instant();
    assert_eq!(code, 0, "now is taken\nstdout: {out}\nstderr: {err}");
    let lines = read_lines(&file);
    for c in cells(&lines) {
        let r = str_of(c.get("source").unwrap_or_else(|| panic!("a source member: {}", jcs(c))), "retrieved");
        assert!(is_instant(&r), "an instant: {r}");
        assert!(before <= r && r <= after, "the clock of the run: {before} <= {r} <= {after}");
        // Changed for fault 2 of 0.6.0 (to/build 2026-12-13-04, section 3): the --out file leaves tx to the publish,
        // whose clock is later (retrieved <= tx at the publish: import_table_061_routes.rs). Was: r <= the file's tx.
        assert!(c.get("tx").is_none(), "tx is left to the publish: {}", jcs(c));
    }
}

#[test]
fn r1_anything_else_is_refused_with_e_canon_instant_and_the_three_forms() {
    for (i, bad) in ["yesterday", "2026-11-28T09:30", "28/11/2026"].iter().enumerate() {
        let dir = TempDir::new(&format!("r1-bad-{i}"));
        let (code, out, err, file) = import_out(dir.path(), &flags_with(trial_flags(CO2), Some(bad)));
        assert_eq!(code, 1, "--retrieved {bad} is refused\nstdout: {out}\nstderr: {err}");
        assert!(err.contains("E_CANON_INSTANT"), "the instant code: {err}");
        assert!(err.contains("--retrieved") && err.contains(bad), "names the flag and the value: {err}");
        assert_shows_the_three_forms(&err);
        assert_no_see_line("a bad --retrieved", &err);
        assert!(!file.exists(), "nothing written");
    }
}

/// As today (pinned as is): with `--own`, `--retrieved` is taken and the cells carry no source.
#[test]
fn r1_own_with_retrieved_is_as_today() {
    let dir = TempDir::new("r1-own");
    let mut flags = flags_with(trial_flags_unowned(CO2), Some("2026-11-27T12:00:00.000000Z"));
    flags.push("--own".to_string());
    let (code, out, err, file) = import_out(dir.path(), &flags);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let lines = read_lines(&file);
    assert_eq!(cells(&lines).len(), ROWS.len());
    for c in cells(&lines) {
        assert!(c.get("source").is_none(), "the publisher's own data: no source: {}", jcs(c));
    }
    assert!(!err.contains("E_RETRIEVED_MISSING") && !err.contains("E_CANON_INSTANT"), "{err}");
}

// =====================================================================================================================
// R2: a bindings file that answers 404

/// A plain static file server on loopback (copied from tests/p5_fixes.rs) that answers a status for the paths it is
/// told to.
struct FaultServer {
    addr: SocketAddr,
    faults: Arc<Mutex<BTreeMap<String, u16>>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl FaultServer {
    fn start(folder: &Path) -> FaultServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let faults = Arc::new(Mutex::new(BTreeMap::new()));
        let log = Arc::new(Mutex::new(Vec::new()));
        let (folder, f, l) = (folder.to_path_buf(), faults.clone(), log.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let (folder, f, l) = (folder.clone(), f.clone(), l.clone());
                std::thread::spawn(move || serve_faulty(stream, &folder, &f, &l));
            }
        });
        FaultServer { addr, faults, log }
    }

    fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn fail(&self, path: &str, status: u16) {
        self.faults.lock().unwrap().insert(path.to_string(), status);
    }

    fn asked(&self, path: &str) -> bool {
        self.log.lock().unwrap().iter().any(|p| p == path)
    }
}

fn serve_faulty(stream: TcpStream, folder: &Path, faults: &Mutex<BTreeMap<String, u16>>, log: &Mutex<Vec<String>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h == "\r\n" || h == "\n" || h.is_empty() {
            break;
        }
    }
    let target = request.split(' ').nth(1).unwrap_or("/").to_string();
    let path = target.split('?').next().unwrap_or("/").to_string();
    log.lock().unwrap().push(path.clone());
    let fault = faults.lock().unwrap().get(&path).copied();
    let (status, body) = match fault {
        Some(s) => (s, b"failed\n".to_vec()),
        None => {
            let rel = path.trim_start_matches('/');
            let file = folder.join(rel);
            if rel.split('/').any(|seg| seg == "..") || !file.is_file() {
                (404, b"not found\n".to_vec())
            } else {
                (200, std::fs::read(&file).unwrap_or_default())
            }
        }
    };
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Error",
    };
    let ctype = if path.ends_with(".json") { "application/json" } else { "application/octet-stream" };
    let mut s = stream;
    let _ = write!(
        s,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(&body);
    let _ = s.flush();
    let _ = s.shutdown(Shutdown::Write);
}

/// The one cell of the folder.
fn the_call() -> String {
    rate_call("EUR", "USD", &files_host::day(0))
}

/// A folder of example.org (fixed key, outside it) holding one function and one cell, written by
/// `publish --to-folder`, served by a fault server, and a reader whose allowlist and peers reach it: (server, reader).
fn served_folder(dir: &Path) -> (FaultServer, PathBuf) {
    let home = publisher_home(dir);
    let key = dir.join("example.org.key");
    write_fixed_key(&key);
    let d = files_host::day(0);
    let cell = cell_line(RATE, &rate_args("EUR", "USD", &d), &number("1.1695"), &first_tx(&d), &first_tx(&d));
    let input = write_lines(dir, "lines.jsonl", &[function_line(RATE, RATE_SIG), cell]);
    let site = dir.join("site");
    let args = sv(&[
        "publish",
        "--to-folder",
        &path_str(&site),
        "--host",
        FILES_HOST,
        "--signing-key",
        &path_str(&key),
        "--own",
        &path_str(&input),
    ]);
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 0, "the folder is written\nstdout: {out}\nstderr: {err}");
    let server = FaultServer::start(&site);
    let reader = reader_home(dir, "reader", &server.origin());
    (server, reader)
}

const BINDINGS: &str = "bindings/example.org/fx/rate.json";

#[test]
fn r2_a_bindings_file_answering_404_is_unbound_and_names_the_file_and_the_status() {
    let dir = TempDir::new("r2-bindings-404");
    let (server, reader) = served_folder(dir.path());
    server.fail(&format!("/{BINDINGS}"), 404);
    let (code, out, err) = dm(&reader, &["get", &the_call()]);
    assert!(server.asked(&format!("/{BINDINGS}")), "the bindings file was asked for");
    assert_ne!(code, 0, "the read fails\nstdout: {out}\nstderr: {err}");
    assert_eq!(
        st(&envelope(&out), "error"),
        "E_NAME_UNBOUND",
        "a bindings file's 404 is a name not bound (9.10): {out}"
    );
    let all = format!("{out}\n{err}");
    let url = format!("https://{FILES_HOST}/{BINDINGS}");
    assert!(all.contains(&url), "names the bindings file's URL as the files document lists it ({url}):\n{all}");
    assert!(all.contains("status 404"), "names the status (`status 404`):\n{all}");
    assert!(!all.contains("E_FILES_DOC"), "not E_FILES_DOC:\n{all}");
}

// =====================================================================================================================
// R3: a refusal does not end with the see line

#[test]
fn r3_a_refusal_e_origin_undeclared_has_no_see_line() {
    let dir = TempDir::new("r3-refusal");
    let home = publisher_home(dir.path());
    let key = dir.path().join("example.org.key");
    write_fixed_key(&key);
    let d = files_host::day(0);
    let cell = cell_line(RATE, &rate_args("EUR", "USD", &d), &number("1.1695"), &first_tx(&d), &first_tx(&d));
    let input = write_lines(dir.path(), "lines.jsonl", &[function_line(RATE, RATE_SIG), cell]);
    let site = dir.path().join("site");
    let args = sv(&[
        "publish",
        "--to-folder",
        &path_str(&site),
        "--host",
        FILES_HOST,
        "--signing-key",
        &path_str(&key),
        &path_str(&input),
    ]);
    let (code, out, err) = run(&home, &args);
    assert_eq!(code, 1, "a refusal (exit 1)\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("E_ORIGIN_UNDECLARED"), "{err}");
    assert_no_see_line("E_ORIGIN_UNDECLARED", &err);
}
