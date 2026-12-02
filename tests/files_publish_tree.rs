//! Files publishing, F5.1 and F5.6 (CONTRACT-files-publishing; SPEC.md 9.10, spec-0.7.1): `datumesh publish --to-folder
//! <dir> --host <domain>` on an empty folder, with three functions and 100 stored cells, writes the tree of F3, and every
//! file in it passes the spec's checks. Written before the command exists: today `publish --to-folder` is a usage error
//! (exit 2, "unknown option --to-folder"), so every test here fails at its first run of the command.
//!
//! The tree (F3), for `--host example.org`:
//!
//! * `.well-known/datumesh.json` (the key document, 9.2) and `.well-known/datumesh-files.json` (9.10), whose templates
//!   are `https://example.org/receipts/{hash}.json`, `descriptors/{hash}.json`, `bindings/{name}.json`,
//!   `versions/{cell_id}.json`, `members/{name}.json` and `catalog.json`;
//! * `receipts/<hash>.json`, `descriptors/<fn_hash>.json` (content-addressed: each file's name is its content's hash);
//! * `bindings/<name>.json`, `versions/<cell_id>.json` (+ pages), `members/<name>.json` (+ pages), `catalog.json`;
//! * `.nojekyll`, `_headers` (immutable caching for the content-addressed files, a short one for the index files) and
//!   `README.txt` (which files may be cached for how long).
//!
//! The checks are `support/files_check.rs`, the spec's `tools/files.py` reimplemented and run over the spec's vectors by
//! `files_check_vectors.rs`. Every receipt verifies by section 10 with the key document alone.
//!
//! The key (F3): with no `--key`, made when absent: Ed25519, saved with mode 0600 at `<home>/keys/example.org.key` (the
//! machine key's format), never printed: no output and no file of the folder holds the seed.

#![cfg(unix)]

mod common;
#[path = "support/files_check.rs"]
mod files_check;
#[path = "support/files_host.rs"]
mod files_host;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use common::{mode_of, seed_of, TempDir};
use datumesh_core::json::{self, Value};
use datumesh_core::{Cell, Keys, SigningKey};
use files_check::*;
use files_host::*;

/// The templates the files document must name for `--host example.org` (F3's layout).
const TEMPLATES: &[(&str, &str)] = &[
    ("bindings", "https://example.org/bindings/{name}.json"),
    ("catalog", "https://example.org/catalog.json"),
    ("descriptor", "https://example.org/descriptors/{hash}.json"),
    ("members", "https://example.org/members/{name}.json"),
    ("receipt", "https://example.org/receipts/{hash}.json"),
    ("versions", "https://example.org/versions/{cell_id}.json"),
];

/// The first run, into an existing empty folder, with no `--key`: (temp dir, home, folder, stdout, stderr).
fn first_run() -> (TempDir, std::path::PathBuf, std::path::PathBuf, String, String) {
    let dir = TempDir::new("files-tree");
    let home = publisher_home(dir.path());
    let folder = dir.path().join("site");
    std::fs::create_dir_all(&folder).unwrap();
    let lines = write_lines(dir.path(), "lines.jsonl", &first_lines());
    let (code, out, err) = publish_to_folder(&home, &folder, None, &[&lines]);
    assert_eq!(code, 0, "publish --to-folder exits 0\nstdout: {out}\nstderr: {err}");
    (dir, home, folder, out, err)
}

fn read(folder: &Path, rel: &str) -> Vec<u8> {
    std::fs::read(folder.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The folder's key document and files document, resolved by 9.10 steps 1-6; the templates.
fn resolved(folder: &Path) -> (Vec<u8>, Keys, BTreeMap<String, String>) {
    let keydoc = read(folder, ".well-known/datumesh.json");
    let filesdoc = read(folder, ".well-known/datumesh-files.json");
    let files = resolve_files(FILES_HOST, &Retrieved::ok(keydoc.clone()), &Retrieved::ok(filesdoc))
        .unwrap_or_else(|e| panic!("the files document resolves: {e}"));
    let keys = keys_of(FILES_HOST, &keydoc);
    (keydoc, keys, files.into_iter().collect())
}

/// The cells of the first run, as (function name, cell id), from the lines and the bindings.
fn expected_cells(folder: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in first_lines() {
        let v = json::parse(line.as_bytes()).unwrap();
        let Some(cell) = v.get("cell") else { continue };
        let name = cell.get("fn").and_then(Value::as_str).unwrap().to_string();
        let text = read(folder, &format!("bindings/{name}.json"));
        let fn_hash = check_bindings(&text, &name, "9999-12-31T23:59:59.999999Z").unwrap().unwrap().hash;
        let (ns, f) = name.rsplit_once('/').unwrap();
        let c = Value::Object(vec![
            ("args".into(), cell.get("args").unwrap().clone()),
            ("fn".into(), Value::String(f.into())),
            ("fn_hash".into(), Value::String(fn_hash)),
            ("ns".into(), Value::String(ns.into())),
        ]);
        out.entry(name).or_default().insert(Cell::from_value(&c).unwrap().id());
    }
    out
}

#[test]
fn the_first_run_writes_the_tree_of_f3() {
    let (_dir, _home, folder, out, _err) = first_run();
    let files = snapshot(&folder);
    for fixed in [
        ".well-known/datumesh.json",
        ".well-known/datumesh-files.json",
        "catalog.json",
        ".nojekyll",
        "_headers",
        "README.txt",
        "bindings/example.org/fx/rate.json",
        "bindings/example.org/weather/temp.json",
        "bindings/example.org/cal/holiday.json",
        "members/example.org/fx/rate.json",
        "members/example.org/weather/temp.json",
        "members/example.org/cal/holiday.json",
    ] {
        assert!(files.contains_key(fixed), "{fixed} is written; the folder has {:?}", files.keys().collect::<Vec<_>>());
    }
    let count = |prefix: &str| files.keys().filter(|k| k.starts_with(prefix)).count();
    assert_eq!(count("descriptors/"), 3, "a descriptor per function");
    assert_eq!(count("versions/"), 100, "a versions file per stored cell (no cell has over 1,000 versions)");
    assert_eq!(count("receipts/"), 103, "a receipt per version: 100 cells, 3 more versions");
    // The report: every file written is added, nothing changed, and the counts.
    let r = report(&out);
    let added: BTreeSet<String> = strings(&r, "added").into_iter().collect();
    assert_eq!(added, files.keys().cloned().collect::<BTreeSet<_>>(), "added lists every file written");
    let listed = strings(&r, "added");
    let mut sorted = listed.clone();
    sorted.sort();
    assert_eq!(listed, sorted, "added is ascending");
    assert!(strings(&r, "changed").is_empty(), "nothing changed on an empty folder");
    assert_eq!(st(&r, "host"), FILES_HOST);
    assert_eq!(st(&r, "functions"), "3");
    assert_eq!(st(&r, "cells"), "103", "cell lines read");
    assert_eq!(st(&r, "versions"), "103", "versions added");
}

#[test]
fn the_documents_resolve_and_the_templates_are_the_layout_of_f3() {
    let (_dir, _home, folder, _out, _err) = first_run();
    let (_keydoc, _keys, files) = resolved(&folder);
    let want: BTreeMap<String, String> = TEMPLATES.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    assert_eq!(files, want);
    // The key document is a key document of the host (9.2), with proto datumesh/1.
    let kd = read(&folder, ".well-known/datumesh.json");
    datumesh_core::key_document_from_response(FILES_HOST, 200, Some(&kd)).unwrap();
}

#[test]
fn every_receipt_verifies_with_the_key_document_alone_and_is_named_by_its_hash() {
    let (_dir, _home, folder, _out, _err) = first_run();
    let (_kd, keys, _files) = resolved(&folder);
    let files = snapshot(&folder);
    let mut n = 0;
    for (rel, bytes) in files.iter().filter(|(k, _)| k.starts_with("receipts/")) {
        let hash = verify_signed(bytes, &keys).unwrap_or_else(|e| panic!("{rel} verifies by section 10: {e}"));
        assert_eq!(rel, &format!("receipts/{hash}.json"), "a receipt is named by its hash");
        let r = json::parse(bytes).unwrap();
        assert!(st(&r, "computed_by").starts_with("example.org#"), "signed by the host's key: {rel}");
        n += 1;
    }
    assert_eq!(n, 103);
    for (rel, bytes) in files.iter().filter(|(k, _)| k.starts_with("descriptors/")) {
        let h = datumesh_core::function_hash(bytes).unwrap_or_else(|e| panic!("{rel}: a descriptor: {e}"));
        assert_eq!(rel, &format!("descriptors/{h}.json"), "a descriptor is named by its fn_hash");
    }
}

#[test]
fn the_bindings_versions_and_members_files_pass_the_spec_checks() {
    let (_dir, _home, folder, _out, _err) = first_run();
    let (_kd, keys, files) = resolved(&folder);
    let cells = expected_cells(&folder);
    for (name, ids) in &cells {
        // The bindings file: one binding, from the function line's start, to a descriptor the folder holds.
        let text = std::fs::read(file_of(&folder, &fill(&files["bindings"], "name", name))).unwrap();
        let all = bindings_of(&text, name).unwrap_or_else(|e| panic!("bindings of {name}: {e}"));
        assert_eq!(all.len(), 1, "{name}: one binding");
        assert_eq!((all[0].kind.as_str(), all[0].since.as_str(), all[0].until.as_deref()), ("fn_hash", BOUND, None));
        assert!(folder.join(format!("descriptors/{}.json", all[0].hash)).is_file(), "{name}: its descriptor");
        // The members file: exactly the function's stored cells, under its fn_hash.
        let text = std::fs::read(file_of(&folder, &fill(&files["members"], "name", name))).unwrap();
        let (fn_hash, members, next) =
            check_members_page(&text, name, FILES_HOST).unwrap_or_else(|e| panic!("members of {name}: {e}"));
        assert_eq!(fn_hash, all[0].hash);
        assert_eq!(next, None, "{name}: one page");
        let listed: BTreeSet<String> = members.iter().map(|m| m.cell_id.clone()).collect();
        assert_eq!(&listed, ids, "{name}: the members are its stored cells");
        // Each member's versions file: valid, and every entry's receipt is served, verifies and is the entry's.
        for id in ids {
            let text = std::fs::read(file_of(&folder, &fill(&files["versions"], "cell_id", id))).unwrap();
            let (versions, next) =
                check_versions_page(&text, id, FILES_HOST).unwrap_or_else(|e| panic!("versions of {id}: {e}"));
            assert_eq!(next, None);
            assert!(!versions.is_empty());
            for v in &versions {
                let rt = std::fs::read(file_of(&folder, &fill(&files["receipt"], "hash", &v.receipt))).unwrap();
                assert_eq!(verify_signed(&rt, &keys).unwrap(), v.receipt);
                let r = json::parse(&rt).unwrap();
                assert_eq!(Cell::from_value(r.get("cell").unwrap()).unwrap().id(), *id);
                assert_eq!((st(&r, "tx"), st(&r, "asof")), (v.tx.clone(), v.asof.clone()));
            }
        }
    }
    assert_eq!(cells.values().map(BTreeSet::len).sum::<usize>(), 100, "100 stored cells");
    // The three versions of rate(EUR, USD, 2026-10-01), in tx order.
    let usd1 = cells[RATE]
        .iter()
        .find(|id| {
            let t = std::fs::read(folder.join(format!("versions/{id}.json"))).unwrap();
            check_versions_page(&t, id, FILES_HOST).unwrap().0.len() == 3
        })
        .expect("a cell with three versions");
    let t = std::fs::read(folder.join(format!("versions/{usd1}.json"))).unwrap();
    let txs: Vec<String> = check_versions_page(&t, usd1, FILES_HOST).unwrap().0.into_iter().map(|v| v.tx).collect();
    assert_eq!(txs, vec![first_tx(&day(0)), USD1_V2.to_string(), USD1_V3.to_string()]);
}

#[test]
fn the_static_host_files_say_how_to_cache() {
    let (_dir, _home, folder, _out, _err) = first_run();
    assert!(folder.join(".nojekyll").is_file(), ".nojekyll, so that GitHub Pages serves .well-known");
    let headers = String::from_utf8(read(&folder, "_headers")).unwrap();
    let block = |path: &str| -> String {
        let start =
            headers.find(&format!("{path}\n")).unwrap_or_else(|| panic!("_headers has a rule for {path}:\n{headers}"));
        headers[start..]
            .lines()
            .skip(1)
            .take_while(|l| l.starts_with(' ') || l.starts_with('\t'))
            .collect::<Vec<_>>()
            .join("\n")
    };
    for immutable in ["/receipts/*", "/descriptors/*"] {
        let b = block(immutable);
        assert!(b.contains("Cache-Control") && b.contains("immutable"), "{immutable}: cached as immutable: {b}");
    }
    for index in ["/bindings/*", "/versions/*", "/members/*", "/catalog.json", "/.well-known/*"] {
        let b = block(index);
        assert!(b.contains("Cache-Control") && b.contains("max-age"), "{index}: a short cache: {b}");
        assert!(!b.contains("immutable"), "{index}: an index file is never immutable: {b}");
    }
    let readme = String::from_utf8(read(&folder, "README.txt")).unwrap();
    for word in ["receipts/", "descriptors/", "versions/", "cache"] {
        assert!(readme.contains(word), "README.txt says which files may be cached for how long ({word}):\n{readme}");
    }
}

#[test]
fn the_key_is_made_when_absent_saved_0600_and_never_printed() {
    let (dir, home, folder, out, err) = first_run();
    let key_file = home.join("keys").join("example.org.key");
    assert!(key_file.is_file(), "the key is saved at <home>/keys/example.org.key");
    assert_eq!(mode_of(&key_file), 0o600, "mode 0600");
    let text = std::fs::read_to_string(&key_file).unwrap();
    let seed = text.lines().next().unwrap().to_string();
    assert!(seed.len() == 64 && seed.bytes().all(|c| c.is_ascii_hexdigit()), "the machine key's format: a 64-hex seed");
    let key = SigningKey::from_seed(&seed_of(&seed));
    // The key document holds it; the report names the file, not the key.
    let kd = json::parse(&read(&folder, ".well-known/datumesh.json")).unwrap();
    let public: String = key.public_key().iter().map(|b| format!("{b:02x}")).collect();
    let Some(Value::Array(keys)) = kd.get("keys") else { panic!("keys") };
    assert!(keys.iter().any(|k| st(k, "id") == key.key_id() && st(k, "public") == public), "the key document holds it");
    assert_eq!(st(&report(&out), "key"), key_file.to_string_lossy());
    assert!(err.contains("made a key for example.org"), "it says that it made a key: {err}");
    // Never printed, and never in the folder.
    for (what, s) in [("stdout", &out), ("stderr", &err)] {
        assert!(!s.to_lowercase().contains(&seed), "{what} holds no key material: {s}");
    }
    for (rel, bytes) in snapshot(&folder) {
        assert!(!String::from_utf8_lossy(&bytes).contains(&seed), "{rel} holds no key material");
    }
    // A second run with nothing new uses the same key, makes none, and writes nothing.
    let lines = dir.path().join("lines.jsonl");
    let before = snapshot(&folder);
    let (code, out2, err2) = publish_to_folder(&home, &folder, None, &[&lines]);
    assert_eq!(code, 0, "{err2}");
    assert!(!err2.contains("made a key"), "{err2}");
    assert_eq!(std::fs::read_to_string(&key_file).unwrap(), text, "the key is kept");
    let r = report(&out2);
    assert!(
        strings(&r, "added").is_empty() && strings(&r, "changed").is_empty(),
        "nothing new, nothing written: {out2}"
    );
    assert_eq!(snapshot(&folder), before, "the folder is unchanged");
}

#[test]
fn a_given_key_is_used_and_no_key_is_made() {
    let dir = TempDir::new("files-tree-key");
    let home = publisher_home(dir.path());
    let key_file = dir.path().join("given.key");
    write_fixed_key(&key_file);
    let folder = dir.path().join("site");
    let lines = write_lines(dir.path(), "lines.jsonl", &first_lines());
    let (code, out, err) = publish_to_folder(&home, &folder, Some(&key_file), &[&lines]);
    assert_eq!(code, 0, "{err}");
    assert!(!home.join("keys").join("example.org.key").exists(), "no key is made with --key");
    assert!(!err.contains("made a key"), "{err}");
    assert!(!out.contains(&seed_hex()) && !err.contains(&seed_hex()), "the given key is not printed either");
    let kd = json::parse(&read(&folder, ".well-known/datumesh.json")).unwrap();
    let Some(Value::Array(keys)) = kd.get("keys") else { panic!("keys") };
    assert!(keys.iter().any(|k| st(k, "id") == fixed_key().key_id()), "the key document holds the given key");
    for (rel, bytes) in snapshot(&folder).iter().filter(|(k, _)| k.starts_with("receipts/")) {
        let r = json::parse(bytes).unwrap();
        assert_eq!(st(&r, "computed_by"), format!("example.org#{}", fixed_key().key_id()), "{rel}");
    }
}

#[test]
fn a_line_under_another_host_is_refused_and_nothing_is_written() {
    let dir = TempDir::new("files-tree-other");
    let home = publisher_home(dir.path());
    let folder = dir.path().join("site");
    let mut lines = first_lines();
    lines.push(function_line("example.net/fx/rate", RATE_SIG));
    let path = write_lines(dir.path(), "lines.jsonl", &lines);
    let (code, out, err) = publish_to_folder(&home, &folder, None, &[&path]);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("example.net/fx/rate"), "it names the line's name: {err}");
    assert!(snapshot(&folder).is_empty(), "nothing is written");
}

/// F5.6: the catalogue lists the functions under the host with their cell counts, in the spec's catalogue form (what a
/// listing reads, item 21), with the publisher's label, description and facets from the catalog lines.
#[test]
fn the_catalogue_lists_the_functions_with_their_cell_counts() {
    let (_dir, _home, folder, _out, _err) = first_run();
    let (_kd, _keys, files) = resolved(&folder);
    let text = std::fs::read(file_of(&folder, &files["catalog"])).unwrap();
    let (generated, entries) = check_catalog(&text, FILES_HOST).unwrap_or_else(|e| panic!("the catalogue: {e}"));
    assert!(
        generated.as_str() >= "2026-12-01T00:00:00.000000Z",
        "generated is the instant it was written: {generated}"
    );
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec![HOLIDAY, RATE, TEMP], "every function under the host, ascending by name");
    let by: BTreeMap<&str, &CatalogEntry> = entries.iter().map(|e| (e.name.as_str(), e)).collect();
    assert_eq!((by[RATE].cells, by[TEMP].cells, by[HOLIDAY].cells), (50, 30, 20), "cells: the count of stored cells");
    for e in &entries {
        assert_eq!((e.kind.as_str(), e.publisher.as_str()), ("function", FILES_HOST));
    }
    assert_eq!(by[RATE].label.as_deref(), Some("reference exchange rate"));
    assert_eq!(by[RATE].description.as_deref(), Some("Synthetic reference rates: units of quote per unit of base."));
    let facets = by[RATE].facets.as_ref().map(|f| String::from_utf8(f.to_jcs()).unwrap());
    assert_eq!(facets.as_deref(), Some(r#"{"domain":["finance"],"measure":["exchange_rate"]}"#));
    assert_eq!(by[TEMP].label.as_deref(), Some("daily temperature"));
    assert_eq!(by[TEMP].facets, None);
    assert_eq!(
        (by[HOLIDAY].label.as_ref(), by[HOLIDAY].description.as_ref()),
        (None, None),
        "no catalog line, no text"
    );
    // cells is a JSON integer, as 5.5 writes integers (not a string).
    let raw = json::parse(&text).unwrap();
    let Some(Value::Array(es)) = raw.get("entries") else { panic!("entries") };
    assert!(es.iter().all(|e| matches!(e.get("cells"), Some(Value::Number(_)))), "cells are integers");
}

/// Pages (9.10, D130): a function with 1,001 stored cells has a members file of two pages, and a cell with 1,001
/// versions a versions file of two pages; every page but the last holds exactly 1,000 entries and names the next by a
/// URL on the host; the last has no `next`.
#[test]
fn over_1000_members_or_versions_are_paged() {
    let dir = TempDir::new("files-tree-pages");
    let home = publisher_home(dir.path());
    let folder = dir.path().join("site");
    let mut lines = vec![function_line(TEMP, TEMP_SIG)];
    for i in 0..1001 {
        let city = format!("c{i:04}");
        let tx = first_tx(&day(0));
        lines.push(cell_line(TEMP, &temp_args(&city, &day(0)), &number("10"), &tx, &tx));
    }
    for i in 1..=1000 {
        // 1,000 more versions of the first cell: 1,001 in all, a minute apart.
        let tx = format!("2026-10-02T{:02}:{:02}:00.000000Z", i / 60, i % 60);
        lines.push(cell_line(TEMP, &temp_args("c0000", &day(0)), &number(&format!("{}", 11 + i % 5)), &tx, &tx));
    }
    let path = write_lines(dir.path(), "lines.jsonl", &lines);
    let (code, out, err) = publish_to_folder(&home, &folder, None, &[&path]);
    assert_eq!(code, 0, "{out}\n{err}");
    let (_kd, keys, files) = resolved(&folder);
    // Members: two pages.
    let first = std::fs::read(file_of(&folder, &fill(&files["members"], "name", TEMP))).unwrap();
    let (_h, m1, next) = check_members_page(&first, TEMP, FILES_HOST).unwrap();
    assert_eq!(m1.len(), 1000);
    let next = next.expect("the first page names the next");
    let second = std::fs::read(file_of(&folder, &next)).unwrap_or_else(|e| panic!("{next} is in the folder: {e}"));
    let (_h, m2, last) = check_members_page(&second, TEMP, FILES_HOST).unwrap();
    assert_eq!((m2.len(), last), (1, None));
    assert!(m1.last().unwrap().cell_id < m2[0].cell_id, "ascending across pages");
    // Versions of c0000: two pages, and the pick of the latest is the 1,001st version.
    let id = &m1.iter().chain(m2.iter()).find(|m| jcs(&m.args).contains("\"c0000\"")).unwrap().cell_id;
    let p1 = std::fs::read(file_of(&folder, &fill(&files["versions"], "cell_id", id))).unwrap();
    let (v1, next) = check_versions_page(&p1, id, FILES_HOST).unwrap();
    assert_eq!(v1.len(), 1000);
    let next = next.expect("a full versions page names the next");
    let p2 = std::fs::read(file_of(&folder, &next)).unwrap();
    let (v2, last) = check_versions_page(&p2, id, FILES_HOST).unwrap();
    assert_eq!((v2.len(), last), (1, None));
    let receipt_of = |h: &str| std::fs::read(file_of(&folder, &fill(&files["receipt"], "hash", h))).ok();
    let p = pick(&[p1, p2], id, FILES_HOST, None, &receipt_of, &keys).unwrap();
    assert_eq!(p.picked.as_deref(), Some(v2[0].receipt.as_str()));
}
