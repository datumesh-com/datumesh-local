//! Table import in a stream (CONTRACT-table-import.md T3 "Bounds", T8.4): 1,000,000 rows import with memory bounded,
//! **under 200 MB resident** at the peak (the process's `VmHWM`).
//!
//! The import runs in a child process (this test binary again, running only this test, with `TI_MEMORY_CHILD` set),
//! so the peak is the import's alone and no other test shares the process. The child writes the CSV (about 30 MB),
//! imports it with `--out`, checks the line count and prints its `VmHWM`; the parent asserts the bound. Written before
//! the command exists: the child's import fails (`unknown command import-table`), so the parent's first assertion does.

#![cfg(target_os = "linux")]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::io::{BufRead, BufReader, BufWriter, Write};

use common::TempDir;
use files_host::publisher_home;
use table_import::*;

const ROWS_N: usize = 1_000_000;
const LIMIT_KB: u64 = 200 * 1024;

fn vm_hwm_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmHWM:")).expect("VmHWM in /proc/self/status");
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn child() {
    let dir = TempDir::new("ti-memory");
    let src = dir.path().join("big.csv");
    {
        let mut w = BufWriter::new(std::fs::File::create(&src).unwrap());
        writeln!(w, "country,year,co2_mt").unwrap();
        for i in 0..ROWS_N {
            // 1,000 countries by 1,000 years: every (country, year) once; a value with a trailing zero every tenth row.
            writeln!(w, "C{},{},{}.{}0", i / 1000, 1000 + i % 1000, i, i % 10).unwrap();
        }
    }
    let home = publisher_home(dir.path());
    let out = dir.path().join("big.jsonl");
    let mut args = with_out(&trial_flags(CO2), &out);
    args.extend(["--limit".into(), ROWS_N.to_string()]);
    let (code, o, e) = import(&home, &path_str(&src), &args);
    assert_eq!(code, 0, "the import succeeds\nstdout: {o}\nstderr: {e}");
    let r = import_report(&o);
    assert_eq!(count(&r, "written"), ROWS_N);
    let lines = BufReader::new(std::fs::File::open(&out).unwrap()).lines().count();
    assert_eq!(lines, ROWS_N + 2, "the function line, the catalogue line and one line per row");
    println!("TI_VMHWM_KB={}", vm_hwm_kb());
}

#[test]
fn a_million_rows_import_in_a_stream_under_200_mb_resident() {
    if std::env::var_os("TI_MEMORY_CHILD").is_some() {
        child();
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let output = std::process::Command::new(exe)
        .args(["--exact", "a_million_rows_import_in_a_stream_under_200_mb_resident", "--nocapture", "--test-threads=1"])
        .env("TI_MEMORY_CHILD", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the child's import\nstdout: {stdout}\nstderr: {stderr}");
    let kb: u64 = stdout
        .lines()
        // The harness may print "test <name> ... " on the same line before the child's own output.
        .find_map(|l| l.split_once("TI_VMHWM_KB=").map(|(_, v)| v))
        .unwrap_or_else(|| panic!("the child's peak: {stdout}"))
        .trim()
        .parse()
        .unwrap();
    assert!(kb < LIMIT_KB, "peak resident {kb} kB, over {LIMIT_KB} kB: the rows are not streamed");
}
