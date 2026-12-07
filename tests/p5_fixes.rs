//! The P5 fixes: the owner's orders of 6 Dec after the publishing trial P4 (/root/datumesh-libs/CONTRACT-p4-trial-fixes.md,
//! "Round 3: P5 (6 Dec)"). Written before the implementation.
//!
//! * P5-1, the body's name in `--relayed-from`: the page and `import-table --help` say it is the DNS name of the body
//!   that publishes the data, not the site that hosts the file, with the GitHub example; a name equal to the url's host
//!   prints a note on stderr and the import carries on.
//! * P5-3, the reader on a failed file fetch: a file a files host lists (a bindings file, a versions file, a receipt)
//!   that is not obtained is `E_FILES_DOC`, naming the file's URL and what failed (the status, or the connection closed
//!   before a full response); no `peers` suggestion when the host was reached through its peers entry; never a bare
//!   `E_NAME_UNBOUND`.
//! * P5-4, smaller points: `not a function name` is `E_CANON_NAME` and states the rule; `--dry-run` says it is a preview
//!   when it shows fewer rows than a run reads; the normalised values are named; the page names `check-folder` and the
//!   host to use in place of example.org.
//! * P5-5, the page says the files layout is provisional.
//!
//! (Order 2, `--retrieved`, waits for the owner's ruling: no test here.)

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
    cell_line, dm, envelope, first_tx, function_line, number, publisher_home, rate_args, rate_call, reader_home,
    snapshot, st, write_fixed_key, write_lines, FILES_HOST, RATE, RATE_SIG,
};
use table_import::{count, data, import, import_report, path_str, set_flag, trial_flags, with_out, write_csv, CO2};

fn sv(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn run(home: &Path, args: &[String]) -> (i32, String, String) {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    dm(home, &a)
}

/// Text with every run of whitespace made one space (help and the page are wrapped).
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The page the tool ships: `docs/publish-to-folder.md`.
fn page() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/publish-to-folder.md")).unwrap()
}

fn import_help() -> String {
    let dir = TempDir::new("p5-import-help");
    let home = publisher_home(dir.path());
    let (code, out, err) = run(&home, &sv(&["import-table", "--help"]));
    assert_eq!(code, 0, "import-table --help\nstdout: {out}\nstderr: {err}");
    out
}

// =====================================================================================================================
// P5-1: the body's name in --relayed-from

const BODY_RULE: &str = "the DNS name of the body that publishes the data";
const NOT_THE_HOST: &str = "not the site that hosts the file";
const GITHUB_EXAMPLE: &str = "--relayed-from tidewater-survey.example https://forge.example/tidewater/harbour-levels";

#[test]
fn p5_1_import_table_help_says_the_name_is_the_body_that_publishes_the_data() {
    let help = flat(&import_help());
    assert!(help.contains(BODY_RULE), "import-table --help says `{BODY_RULE}`: {help}");
    assert!(help.contains(NOT_THE_HOST), "and `{NOT_THE_HOST}`: {help}");
    assert!(help.contains(GITHUB_EXAMPLE), "with the GitHub example `{GITHUB_EXAMPLE}`: {help}");
}

#[test]
fn p5_1_the_page_says_the_name_is_the_body_that_publishes_the_data() {
    let page = flat(&page());
    assert!(page.contains(BODY_RULE), "the page says `{BODY_RULE}`");
    assert!(page.contains(NOT_THE_HOST), "the page says `{NOT_THE_HOST}`");
    assert!(page.contains(GITHUB_EXAMPLE), "the page gives the GitHub example `{GITHUB_EXAMPLE}`");
}

/// The trial's flags relayed from `name` at `url`, written to `<dir>/out.jsonl`.
fn relayed_from(dir: &Path, name: &str, url: &str) -> (i32, String, String, PathBuf) {
    let home = publisher_home(dir);
    let out = dir.join("out.jsonl");
    let mut flags = trial_flags(CO2);
    let at = flags.iter().position(|a| a == "--relayed-from").unwrap();
    flags[at + 1] = name.to_string();
    flags[at + 2] = url.to_string();
    let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(&flags, &out));
    (code, o, e, out)
}

#[test]
fn p5_1_a_name_equal_to_the_host_of_the_url_is_noted_and_the_import_carries_on() {
    let dir = TempDir::new("p5-1-note");
    let (code, out, err, file) = relayed_from(dir.path(), "github.com", "https://github.com/owid/co2-data");
    assert_eq!(code, 0, "a note, not a refusal\nstdout: {out}\nstderr: {err}");
    let want = "import-table: note: --relayed-from github.com is the host of the address https://github.com/owid/co2-data; if the body that publishes the data is another, give its DNS name instead";
    assert!(err.lines().any(|l| l == want), "the note on stderr:\n  {want}\nstderr:\n{err}");
    assert_eq!(count(&import_report(&out), "written"), 12, "every row written: {out}");
    assert!(file.exists(), "the lines are written");
}

#[test]
fn p5_1_a_name_other_than_the_host_of_the_url_prints_no_note() {
    let dir = TempDir::new("p5-1-no-note");
    let (code, out, err, _) = relayed_from(dir.path(), "ourworldindata.org", "https://github.com/owid/co2-data");
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(!err.contains("is the host of the address"), "no note: {err}");
}

// =====================================================================================================================
// P5-3: the reader, on a failed file fetch

/// How the fault server fails a path: an HTTP status, or a connection accepted and closed with no answer.
#[derive(Clone, Copy)]
enum Fault {
    Status(u16),
    Close,
}

/// A plain static file server on loopback (as `files_host::StaticServer`) that fails the paths it is told to.
struct FaultServer {
    addr: SocketAddr,
    faults: Arc<Mutex<BTreeMap<String, Fault>>>,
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

    fn fail(&self, path: &str, fault: Fault) {
        self.faults.lock().unwrap().insert(path.to_string(), fault);
    }

    fn asked(&self, path: &str) -> bool {
        self.log.lock().unwrap().iter().any(|p| p == path)
    }
}

fn serve_faulty(stream: TcpStream, folder: &Path, faults: &Mutex<BTreeMap<String, Fault>>, log: &Mutex<Vec<String>>) {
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
        Some(Fault::Close) => {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        Some(Fault::Status(s)) => (s, b"failed\n".to_vec()),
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
/// `publish --to-folder`, served by a fault server, and a reader whose allowlist and peers reach it:
/// (folder, server, reader home).
fn served_folder(dir: &Path) -> (PathBuf, FaultServer, PathBuf) {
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
    (site, server, reader)
}

/// The one path of the folder under `prefix` (`receipts/`, `versions/`): its path from the folder's root, with `/`.
fn only_file(site: &Path, prefix: &str) -> String {
    let found: Vec<String> = snapshot(site).into_keys().filter(|k| k.starts_with(prefix)).collect();
    assert_eq!(found.len(), 1, "one file under {prefix}: {found:?}");
    found[0].clone()
}

const BINDINGS: &str = "bindings/example.org/fx/rate.json";

/// The `get` line of stderr.
fn get_line(err: &str) -> String {
    err.lines()
        .find(|l| l.starts_with("error") || l.starts_with("not_covered") || l.starts_with("ok"))
        .unwrap_or_else(|| panic!("a get line on stderr: {err}"))
        .to_string()
}

/// A read whose file `rel` failed: `E_FILES_DOC`, the line names the file's URL as the files document lists it followed
/// by `failed`, no peers suggestion, no `E_NAME_UNBOUND` and no `E_FOREIGN_UNAVAILABLE`.
fn assert_names_the_failed_file((code, out, err): (i32, String, String), rel: &str, failed: &str) {
    let all = format!("{out}\n{err}");
    assert_ne!(code, 0, "the read fails\nstdout: {out}\nstderr: {err}");
    assert!(!all.contains("E_NAME_UNBOUND"), "never a bare E_NAME_UNBOUND:\nstdout: {out}\nstderr: {err}");
    assert!(
        !all.contains("E_FOREIGN_UNAVAILABLE"),
        "the host was reached: not unavailable:\nstdout: {out}\nstderr: {err}"
    );
    let env = envelope(&out);
    assert_eq!(st(&env, "error"), "E_FILES_DOC", "a listed file not obtained is E_FILES_DOC: {out}");
    let line = get_line(&err);
    let want = format!("https://{FILES_HOST}/{rel}: {failed}");
    assert!(line.contains(&want), "the line names the file and what failed (`{want}`): {line}");
    assert!(!all.contains("\"peers\"") && !all.contains("plain http"), "no peers suggestion, it is set:\n{err}");
}

#[test]
fn p5_3_the_folder_reads_when_nothing_fails() {
    let dir = TempDir::new("p5-3-control");
    let (_, _server, reader) = served_folder(dir.path());
    let (code, out, err) = dm(&reader, &["get", &the_call()]);
    assert_eq!(code, 0, "the control: the cell reads\nstdout: {out}\nstderr: {err}");
    assert_eq!(st(&envelope(&out), "outcome"), "ok");
}

#[test]
fn p5_3_a_listed_receipt_answering_404_names_its_url_and_the_status() {
    let dir = TempDir::new("p5-3-receipt-404");
    let (site, server, reader) = served_folder(dir.path());
    let rel = only_file(&site, "receipts/");
    server.fail(&format!("/{rel}"), Fault::Status(404));
    let got = dm(&reader, &["get", &the_call()]);
    assert!(server.asked(&format!("/{rel}")), "the receipt was asked for");
    assert_names_the_failed_file(got, &rel, "status 404");
}

#[test]
fn p5_3_a_listed_receipt_whose_connection_is_closed_names_its_url_and_the_failure() {
    let dir = TempDir::new("p5-3-receipt-closed");
    let (site, server, reader) = served_folder(dir.path());
    let rel = only_file(&site, "receipts/");
    server.fail(&format!("/{rel}"), Fault::Close);
    let got = dm(&reader, &["get", &the_call()]);
    assert!(server.asked(&format!("/{rel}")), "the receipt was asked for");
    assert_names_the_failed_file(got, &rel, "the connection was closed before a full response");
}

#[test]
fn p5_3_a_bindings_file_whose_connection_is_closed_names_its_url_and_the_failure() {
    let dir = TempDir::new("p5-3-bindings-closed");
    let (_, server, reader) = served_folder(dir.path());
    server.fail(&format!("/{BINDINGS}"), Fault::Close);
    let got = dm(&reader, &["get", &the_call()]);
    assert!(server.asked(&format!("/{BINDINGS}")), "the bindings file was asked for");
    assert_names_the_failed_file(got, BINDINGS, "the connection was closed before a full response");
}

#[test]
fn p5_3_a_versions_file_answering_503_names_its_url_and_the_status() {
    let dir = TempDir::new("p5-3-versions-503");
    let (site, server, reader) = served_folder(dir.path());
    let rel = only_file(&site, "versions/");
    server.fail(&format!("/{rel}"), Fault::Status(503));
    let got = dm(&reader, &["get", &the_call()]);
    assert!(server.asked(&format!("/{rel}")), "the versions file was asked for");
    assert_names_the_failed_file(got, &rel, "status 503");
}

// =====================================================================================================================
// P5-4: smaller points

const BAD_NAME: &str = "publisher.example/harbour/mean-level";

/// The parts every statement of the function-name rule holds, for the trial's name.
fn assert_states_the_rule(what: &str, text: &str) {
    assert!(text.contains("E_CANON_NAME"), "{what}: the spec's code E_CANON_NAME: {text}");
    assert!(text.contains(BAD_NAME), "{what}: the name given: {text}");
    assert!(text.contains("\"mean-level\""), "{what}: names the segment at fault: {text}");
    assert!(text.contains("mean_level"), "{what}: the name that would do: {text}");
    assert!(text.contains("host") && text.contains("DNS name"), "{what}: the host, a DNS name, comes first: {text}");
    assert!(text.contains("\"_\""), "{what}: words of the function joined by \"_\": {text}");
}

#[test]
fn p5_4_import_table_names_e_canon_name_and_the_rule_for_a_bad_function_name() {
    let dir = TempDir::new("p5-4-name");
    let home = publisher_home(dir.path());
    let out = dir.path().join("out.jsonl");
    let mut flags = trial_flags(CO2);
    set_flag(&mut flags, "--function", BAD_NAME);
    let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(&flags, &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    let line = e.lines().find(|l| l.contains(BAD_NAME)).unwrap_or_else(|| panic!("a line naming {BAD_NAME}: {e}"));
    assert_states_the_rule("import-table", line);
    assert!(!out.exists(), "nothing written");
}

#[test]
fn p5_4_interval_names_e_canon_name_and_the_rule_for_a_bad_function_name() {
    let dir = TempDir::new("p5-4-interval");
    let home = publisher_home(dir.path());
    let r = datumesh_local::Resolver::open(datumesh_local::Config::in_dir(&home).unwrap()).unwrap();
    let e = r.interval(BAD_NAME, &[], "2020-01-01", "2020-12-31", 100).expect_err("refused");
    assert_states_the_rule("interval", &e.to_string());
}

#[test]
fn p5_4_the_page_states_the_function_name_rule_with_the_trials_case() {
    let page = flat(&page());
    assert!(page.contains(BAD_NAME), "the page uses the trial's case {BAD_NAME}");
    assert!(page.contains("mean_level"), "and the name that would do");
    assert!(page.contains("E_CANON_NAME"), "and the code");
}

/// A CSV of `n` rows (year 1801.., one value each).
fn rows_csv(dir: &Path, n: usize) -> PathBuf {
    let mut csv = String::from("country,year,co2_mt\n");
    for i in 0..n {
        csv.push_str(&format!("World,{},{}\n", 1801 + i, i + 1));
    }
    write_csv(dir, "rows.csv", &csv)
}

fn dry_run(dir: &Path, n: usize, extra: &[&str]) -> (i32, String, String) {
    let home = publisher_home(dir);
    let src = rows_csv(dir, n);
    let mut flags = trial_flags(CO2);
    flags.push("--dry-run".into());
    flags.extend(sv(extra));
    import(&home, &path_str(&src), &flags)
}

#[test]
fn p5_4_a_dry_run_of_more_rows_than_it_shows_says_it_is_a_preview() {
    let dir = TempDir::new("p5-4-dry-250");
    let (code, out, err) = dry_run(dir.path(), 250, &[]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let want = "import-table: preview: the first 100 of 250 rows; nothing written";
    assert!(err.lines().any(|l| l == want), "the preview line:\n  {want}\nstderr:\n{err}");
}

#[test]
fn p5_4_a_dry_run_counts_the_rows_a_run_would_read_after_limit() {
    let dir = TempDir::new("p5-4-dry-limit");
    let (code, out, err) = dry_run(dir.path(), 250, &["--limit", "150"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let want = "import-table: preview: the first 100 of 150 rows; nothing written";
    assert!(err.lines().any(|l| l == want), "the preview line:\n  {want}\nstderr:\n{err}");
}

#[test]
fn p5_4_a_dry_run_that_shows_every_row_prints_no_preview_line() {
    let dir = TempDir::new("p5-4-dry-3");
    let (code, out, err) = dry_run(dir.path(), 3, &[]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(!err.contains("preview:"), "every row shown: no preview line: {err}");
}

/// The normalised block of stderr: the header line and the lines after it that start with two spaces.
fn normalised_block(err: &str) -> Vec<String> {
    let mut lines = err.lines().skip_while(|l| !l.starts_with("import-table: normalised "));
    let Some(head) = lines.next() else { return Vec::new() };
    let mut v = vec![head.to_string()];
    v.extend(lines.take_while(|l| l.starts_with("  ")).map(str::to_string));
    v
}

#[test]
fn p5_4_the_normalised_values_are_named_row_by_row() {
    let dir = TempDir::new("p5-4-normalised");
    let home = publisher_home(dir.path());
    let out = dir.path().join("out.jsonl");
    let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(&trial_flags(CO2), &out));
    assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
    assert_eq!(count(&import_report(&o), "normalised"), 3, "the report's count is kept: {o}");
    let want = [
        "import-table: normalised 3 values to their canonical spelling:",
        "  row 3: 442.750 -> 442.75",
        "  row 4: 466.270 -> 466.27",
        "  row 8: 1491.020 -> 1491.02",
    ];
    assert_eq!(normalised_block(&e), want, "the values named, rows as the bad-row lines count them:\n{e}");
}

#[test]
fn p5_4_more_than_five_normalised_values_name_the_first_five_and_count_the_rest() {
    let dir = TempDir::new("p5-4-normalised-many");
    let home = publisher_home(dir.path());
    let mut csv = String::from("country,year,co2_mt\n");
    for i in 0..8 {
        csv.push_str(&format!("World,{},{}.50\n", 2000 + i, i + 1));
    }
    let src = write_csv(dir.path(), "many.csv", &csv);
    let out = dir.path().join("out.jsonl");
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&trial_flags(CO2), &out));
    assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
    let want = [
        "import-table: normalised 8 values to their canonical spelling:",
        "  row 2: 1.50 -> 1.5",
        "  row 3: 2.50 -> 2.5",
        "  row 4: 3.50 -> 3.5",
        "  row 5: 4.50 -> 4.5",
        "  row 6: 5.50 -> 5.5",
        "  ... and 3 more",
    ];
    assert_eq!(normalised_block(&e), want, "{e}");
}

#[test]
fn p5_4_no_normalised_value_prints_no_normalised_block() {
    let dir = TempDir::new("p5-4-normalised-none");
    let home = publisher_home(dir.path());
    let src = rows_csv(dir.path(), 3);
    let out = dir.path().join("out.jsonl");
    let (code, o, e) = import(&home, &path_str(&src), &with_out(&trial_flags(CO2), &out));
    assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
    assert!(normalised_block(&e).is_empty(), "nothing normalised, nothing said: {e}");
}

/// The sentences of the page (its flattened text split at `. `).
fn sentences(page: &str) -> Vec<String> {
    flat(page).split(". ").map(str::to_string).collect()
}

#[test]
fn p5_4_the_page_says_the_folder_can_be_checked_without_serving_it() {
    let s = sentences(&page());
    assert!(
        s.iter().any(|x| x.contains("datumesh check-folder") && x.contains("without serving it")),
        "a sentence names `datumesh check-folder` and says `without serving it`"
    );
}

#[test]
fn p5_4_the_page_says_which_host_to_use_in_place_of_example_org() {
    let s = sentences(&page());
    assert!(
        s.iter().any(|x| x.contains("example.org")
            && x.contains("the domain where the folder will be served")
            && x.contains("own domain")),
        "a sentence says to use, in place of example.org, the domain where the folder will be served, the publisher's own domain"
    );
}

// =====================================================================================================================
// P5-5: the files layout is provisional

#[test]
fn p5_5_the_page_says_the_files_layout_is_provisional() {
    let want = "The files layout is provisional: a later release will ask you to write the folder again.";
    assert!(flat(&page()).contains(want), "the page says: {want}");
}
