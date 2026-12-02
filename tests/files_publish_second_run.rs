//! Files publishing, F5.2 (CONTRACT-files-publishing F2.7, F3; SPEC.md 9.10 "Immutability, the publisher's
//! obligation"): a second `publish --to-folder` into the folder of a first adds to it. The folder is the state: the
//! second run's input is only its new lines (10 new versions and a close).
//!
//! * No content-addressed file changes (every receipt and descriptor is byte-identical, hashed before and after), no
//!   file is removed, and the index files only grow: a versions file keeps its entries and gains new ones after them, a
//!   bindings file keeps its bindings and the closed one gains `until`, a members file keeps its members.
//! * The run reports exactly the files it added and changed.
//! * The previous folder is read and checked first: a run over a folder where a receipt was tampered with, or replaced
//!   by another receipt, is refused (exit 1, naming the file) before anything is written.
//! * The folder's key is kept: a run with another key and no rotation is refused.
//!
//! Written before the command exists: today `publish --to-folder` is a usage error (exit 2), so every test fails at the
//! first run.

#![cfg(unix)]

mod common;
#[path = "support/files_check.rs"]
mod files_check;
#[path = "support/files_host.rs"]
mod files_host;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::{self, Value};
use datumesh_core::sha256_hex;
use files_check::*;
use files_host::*;

struct World {
    dir: TempDir,
    home: PathBuf,
    folder: PathBuf,
}

/// A folder after the first run (no `--key`: the key is made in the home).
fn first() -> World {
    let dir = TempDir::new("files-second");
    let home = publisher_home(dir.path());
    let folder = dir.path().join("site");
    let lines = write_lines(dir.path(), "first.jsonl", &first_lines());
    let (code, out, err) = publish_to_folder(&home, &folder, None, &[&lines]);
    assert_eq!(code, 0, "the first run\nstdout: {out}\nstderr: {err}");
    World { dir, home, folder }
}

fn second(w: &World) -> (i32, String, String) {
    let lines = write_lines(w.dir.path(), "second.jsonl", &second_lines());
    publish_to_folder(&w.home, &w.folder, None, &[&lines])
}

fn content_addressed(rel: &str) -> bool {
    rel.starts_with("receipts/") || rel.starts_with("descriptors/")
}

fn keys(folder: &Path) -> datumesh_core::Keys {
    keys_of(FILES_HOST, &std::fs::read(folder.join(".well-known/datumesh.json")).unwrap())
}

#[test]
fn a_second_run_adds_versions_and_a_close_and_changes_no_immutable_file() {
    let w = first();
    let before = snapshot(&w.folder);
    let start = datumesh_core_now();
    let (code, out, err) = second(&w);
    assert_eq!(code, 0, "the second run\nstdout: {out}\nstderr: {err}");
    let after = snapshot(&w.folder);

    // Nothing removed; every content-addressed file byte-identical (by its hash).
    for (rel, bytes) in &before {
        let now = after.get(rel).unwrap_or_else(|| panic!("{rel} was removed"));
        if content_addressed(rel) {
            assert_eq!(sha256_hex(now), sha256_hex(bytes), "{rel}: a content-addressed file never changes");
        }
    }
    for fixed in [".well-known/datumesh.json", ".well-known/datumesh-files.json", ".nojekyll", "_headers", "README.txt"]
    {
        assert_eq!(after[fixed], before[fixed], "{fixed} is unchanged");
    }

    // The report: exactly the files added and changed.
    let added: BTreeSet<String> = after.keys().filter(|k| !before.contains_key(*k)).cloned().collect();
    let changed: BTreeSet<String> =
        before.iter().filter(|(k, v)| after.get(*k).is_some_and(|a| a != *v)).map(|(k, _)| k.clone()).collect();
    let r = report(&out);
    assert_eq!(strings(&r, "added").into_iter().collect::<BTreeSet<_>>(), added, "added: the new files");
    assert_eq!(strings(&r, "changed").into_iter().collect::<BTreeSet<_>>(), changed, "changed: the files rewritten");
    assert_eq!((st(&r, "versions"), st(&r, "cells"), st(&r, "functions")), ("10".into(), "10".into(), "0".into()));

    // Added: the 10 new receipts, each verifying with the key document. Changed: the 10 versions files, the closed
    // name's bindings file, and at most the catalogue besides.
    assert_eq!(added.len(), 10, "{added:?}");
    let k = keys(&w.folder);
    for rel in &added {
        assert!(rel.starts_with("receipts/"), "only receipts are new: {rel}");
        let h = verify_signed(&after[rel], &k).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(rel, &format!("receipts/{h}.json"));
    }
    let versions: Vec<&String> = changed.iter().filter(|c| c.starts_with("versions/")).collect();
    assert_eq!(versions.len(), 10, "the versions files of the 10 cells: {changed:?}");
    assert!(changed.contains("bindings/example.org/cal/holiday.json"), "the closed name's bindings file: {changed:?}");
    for c in &changed {
        assert!(
            c.starts_with("versions/") || c == "bindings/example.org/cal/holiday.json" || c == "catalog.json",
            "nothing else changes: {c}"
        );
    }

    // The index files only grow.
    for rel in versions {
        let id = rel.trim_start_matches("versions/").trim_end_matches(".json");
        let (old, _) = check_versions_page(&before[rel.as_str()], id, FILES_HOST).unwrap();
        let (new, _) = check_versions_page(&after[rel.as_str()], id, FILES_HOST).unwrap();
        assert_eq!(new.len(), old.len() + 1, "{rel}: one new version");
        assert_eq!(&new[..old.len()], &old[..], "{rel}: the old entries are kept, in place");
        assert!(new.last().unwrap().tx.starts_with("2026-11-01T10:"), "{rel}: the new version is last");
    }
    let rel = "bindings/example.org/cal/holiday.json";
    let old = bindings_of(&before[rel], HOLIDAY).unwrap();
    let new = bindings_of(&after[rel], HOLIDAY).unwrap();
    assert_eq!(new.len(), old.len(), "a close adds no binding");
    assert_eq!(
        (old[0].until.as_ref(), new[0].since.as_str(), new[0].hash.as_str()),
        (None, BOUND, old[0].hash.as_str())
    );
    let until = new[0].until.clone().expect("the close: the binding gains until");
    assert!(until >= start, "the close is at the command's clock, never backdated: {until} < {start}");
    assert_eq!(check_bindings(&after[rel], HOLIDAY, &until).unwrap(), None, "unbound from its until on");
    for name in [RATE, TEMP] {
        let rel = format!("bindings/{name}.json");
        assert_eq!(after[&rel], before[&rel], "{rel}: unchanged");
        let rel = format!("members/{name}.json");
        assert_eq!(after[&rel], before[&rel], "{rel}: no new member");
    }
    // The catalogue may change only its `generated`: new versions are not new cells.
    let (_, old_entries) = check_catalog(&before["catalog.json"], FILES_HOST).unwrap();
    let (_, entries) = check_catalog(&after["catalog.json"], FILES_HOST).unwrap();
    assert_eq!(entries, old_entries, "the catalogue's entries are unchanged");
    let counts: BTreeMap<String, u64> = entries.into_iter().map(|e| (e.name, e.cells)).collect();
    assert_eq!(counts[RATE], 50, "new versions are not new cells");
}

/// Today's instant from the system clock, to the second (the command's clock is the system's).
fn datumesh_core_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let today = common::today();
    let s = secs % 86_400;
    format!("{today}T{:02}:{:02}:{:02}.000000Z", s / 3600, s % 3600 / 60, s % 60)
}

/// Replaces the `value` of the receipt file `rel` in `folder` (its signature no longer verifies).
fn tamper_value(folder: &Path, rel: &str) {
    let path = folder.join(rel);
    let Value::Object(mut m) = json::parse(&std::fs::read(&path).unwrap()).unwrap() else { panic!("{rel}") };
    for (k, v) in m.iter_mut() {
        if k == "value" {
            *v = Value::String("9.99".into());
        }
    }
    std::fs::write(&path, Value::Object(m).to_jcs()).unwrap();
}

#[test]
fn a_run_over_a_tampered_receipt_is_refused_before_writing_anything() {
    let w = first();
    let rel = snapshot(&w.folder).keys().find(|k| k.starts_with("receipts/")).unwrap().clone();
    tamper_value(&w.folder, &rel);
    let before = snapshot(&w.folder);
    let (code, out, err) = second(&w);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(&rel), "it names the file: {err}");
    assert_eq!(snapshot(&w.folder), before, "nothing is written");
}

#[test]
fn a_run_over_a_receipt_file_holding_another_receipt_is_refused_before_writing_anything() {
    let w = first();
    let files = snapshot(&w.folder);
    let receipts: Vec<&String> = files.keys().filter(|k| k.starts_with("receipts/")).collect();
    // A valid receipt of the host, under another receipt's name: it verifies, but it is not the file's content.
    std::fs::write(w.folder.join(receipts[0]), &files[receipts[1]]).unwrap();
    let before = snapshot(&w.folder);
    let (code, out, err) = second(&w);
    assert_eq!(code, 1, "refused\nstdout: {out}\nstderr: {err}");
    assert!(err.contains(receipts[0].as_str()), "it names the file: {err}");
    assert_eq!(snapshot(&w.folder), before, "nothing is written");
}

#[test]
fn a_run_with_another_key_and_no_rotation_is_refused() {
    let w = first();
    let key = w.dir.path().join("other.key");
    write_fixed_key(&key);
    let lines = write_lines(w.dir.path(), "second.jsonl", &second_lines());
    let before = snapshot(&w.folder);
    let (code, out, err) = publish_to_folder(&w.home, &w.folder, Some(&key), &[&lines]);
    assert_eq!(code, 1, "refused: the folder's key document does not hold this key\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("key"), "{err}");
    assert_eq!(snapshot(&w.folder), before, "nothing is written");
}
