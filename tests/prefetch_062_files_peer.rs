//! `prefetch` over a files-only peer (datumesh-local 0.6.2, first part; build's REPORT-fault-peer-chain-061.md, "What
//! fails"). Written before the code.
//!
//! A host of plain files (what a `peers` entry points at) has no mesh document and no `slice` endpoint. On 0.6.1,
//! `Resolver::pull_slice` always resolves the mesh document, so `prefetch` of a slice from such a peer gives
//! `E_MESH_DOC`, though `get` of the same cells works through the files route (`files_read.rs`). With the fix,
//! `prefetch` has a files route: it reads the function's binding and its `members/` file from the folder, then fetches
//! the receipts the members list, and holds them. After that, with the server stopped, `get` of a member and a local
//! `calc` of a sum over the slice are answered from the home.
//!
//! The setup is the report's: a table of 400 rows (keys `position` 1..8, `leg` 1..5, `k` 1..10, and the value `v`) loaded
//! with `import-table --to-folder` under `example.org`, the folder served on 127.0.0.1 by `StaticServer`, and a fresh
//! home given `peers add` and `allow add`. The "server stopped" step points the home's `peers` entry at a port nobody
//! listens on (the helper server has no stop), so any read that reaches for the peer fails.

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::path::{Path, PathBuf};

use common::TempDir;
use datumesh_core::json::Value;
use files_host::*;
use table_import::{import, import_report, path_str};

const FL: &str = "example.org/fl";

fn value(position: usize, leg: usize, k: usize) -> usize {
    position * 1000 + leg * 10 + k
}

struct World {
    dir: TempDir,
    server: StaticServer,
}

impl World {
    fn new(what: &str) -> World {
        let dir = TempDir::new(what);
        let mut csv = String::from("position,leg,k,v\n");
        for p in 1..=8 {
            for l in 1..=5 {
                for k in 1..=10 {
                    csv.push_str(&format!("{p},{l},{k},{}\n", value(p, l, k)));
                }
            }
        }
        let csv_path = dir.path().join("fl.csv");
        std::fs::write(&csv_path, csv).unwrap();
        let key = dir.path().join("example.org.key");
        write_fixed_key(&key);
        let site = dir.path().join("site");
        let args: Vec<String> = [
            "--function",
            FL,
            "--key",
            "position=position:integer",
            "--key",
            "leg=leg:integer",
            "--key",
            "k=k:integer",
            "--value",
            "v:number",
            "--unit",
            "1",
            "--licence",
            "CC-BY-4.0",
            "--summary",
            "A generated test table.",
            "--own",
            "--signing-key",
            &path_str(&key),
            "--to-folder",
            &path_str(&site),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (code, out, err) = import(&publisher_home(dir.path()), &path_str(&csv_path), &args);
        assert_eq!(code, 0, "import-table --to-folder\nstdout: {out}\nstderr: {err}");
        assert_eq!(import_report(&out).get("written").and_then(Value::as_str), Some("400"));
        let server = StaticServer::start(&site);
        World { dir, server }
    }

    /// A fresh home with `peers add` and `allow add` for example.org.
    fn reader(&self, name: &str) -> PathBuf {
        let home = self.dir.path().join(name);
        datumesh_local::Config::in_dir(&home).unwrap();
        let (code, out, err) = dm(&home, &["peers", "add", FILES_HOST, &self.server.origin()]);
        assert_eq!(code, 0, "peers add\nstdout: {out}\nstderr: {err}");
        let (code, out, err) = dm(&home, &["allow", "add", FILES_HOST]);
        assert_eq!(code, 0, "allow add\nstdout: {out}\nstderr: {err}");
        home
    }

    /// "Stops" the server for `home`: its peers entry now names a port with nothing listening.
    fn stop_for(&self, home: &Path) {
        let dead = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let path = home.join("config.json");
        let text = std::fs::read_to_string(&path).unwrap();
        let moved = text.replace(&self.server.origin(), &format!("http://127.0.0.1:{dead}"));
        assert_ne!(moved, text, "the peers entry was there");
        std::fs::write(&path, moved).unwrap();
    }
}

fn field(out: &str, k: &str) -> String {
    let line = out.lines().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("a JSON line: {out}"));
    let v = datumesh_core::json::parse(line.as_bytes()).unwrap();
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} in {line}")).to_string()
}

#[test]
fn prefetch_of_a_slice_from_a_files_only_peer_holds_it_and_the_home_answers_without_the_server() {
    let w = World::new("prefetch-files-slice");
    let home = w.reader("reader");
    let (code, out, err) = dm(&home, &["prefetch", "example.org/fl(position: 5, leg: *, k: *)"]);
    assert_eq!(code, 0, "prefetch (not E_MESH_DOC)\nstdout: {out}\nstderr: {err}");
    assert!(!err.contains("E_MESH_DOC"), "{err}");
    assert_eq!(field(&out, "members"), "50", "5 legs of 10 ks: {out}");
    assert_eq!(field(&out, "versions"), "50", "{out}");
    assert_eq!(field(&out, "names"), "1", "{out}");
    let paths = w.server.paths();
    assert!(paths.iter().any(|p| p.starts_with("/members/example.org/fl")), "the members file was read: {paths:?}");
    assert!(!paths.iter().any(|p| p.contains("/.well-known/datumesh-mesh") || p.contains("slice")), "{paths:?}");

    w.stop_for(&home);
    // A member cell: from the home.
    let (code, out, err) = dm(&home, &["get", "example.org/fl(position: 5, leg: 2, k: 3)"]);
    assert_eq!(code, 0, "get of a member, server stopped\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("ok (local store"), "answered from the home: {err}");
    assert!(out.contains(&format!("{}", value(5, 2, 3))), "the value {}: {out}", value(5, 2, 3));
    // A local sum over the slice.
    let want: usize = (1..=5).flat_map(|l| (1..=10).map(move |k| value(5, l, k))).sum();
    let (code, out, err) = dm(&home, &["calc", "sum(example.org/fl(position: 5, leg: *, k: *))"]);
    assert_eq!(code, 0, "calc of a sum, server stopped\nstdout: {out}\nstderr: {err}");
    assert!(out.contains(&want.to_string()), "the sum {want}: {out}");
    // A cell outside the slice is not held.
    let (_, out, err) = dm(&home, &["get", "example.org/fl(position: 6, leg: 2, k: 3)"]);
    assert!(!format!("{out}{err}").contains("local store"), "position 6 was not prefetched: {out}{err}");
}

#[test]
fn prefetch_of_the_whole_function_from_a_files_only_peer() {
    let w = World::new("prefetch-files-function");
    let home = w.reader("reader");
    let (code, out, err) = dm(&home, &["prefetch", FL]);
    assert_eq!(code, 0, "prefetch of the function (not E_MESH_DOC)\nstdout: {out}\nstderr: {err}");
    assert!(!err.contains("E_MESH_DOC"), "{err}");
    // A function name holds its binding, descriptor and key document only (as against a mesh).
    assert_eq!((field(&out, "names"), field(&out, "members")), ("1".to_string(), "0".to_string()), "{out}");
    w.stop_for(&home);
    let (code, out, err) = dm(&home, &["describe", FL]);
    assert_eq!(code, 0, "the function is described from the home, server stopped\nstdout: {out}\nstderr: {err}");
}

#[test]
fn prefetch_of_the_whole_table_as_a_slice_holds_every_cell() {
    let w = World::new("prefetch-files-all");
    let home = w.reader("reader");
    let (code, out, err) = dm(&home, &["prefetch", "example.org/fl(position: *, leg: *, k: *)"]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!((field(&out, "members"), field(&out, "versions")), ("400".to_string(), "400".to_string()), "{out}");
    w.stop_for(&home);
    let (code, out, err) = dm(&home, &["get", "example.org/fl(position: 8, leg: 5, k: 10)"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(err.contains("ok (local store") && out.contains(&value(8, 5, 10).to_string()), "{out}{err}");
}
