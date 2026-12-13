//! A checked cache of the compiled Python sandbox component, for `datumesh-local`.
//!
//! Compiling the component for this machine takes about a minute. [`load`] compiles it once and keeps the result of
//! `Component::serialize` under `<home>/components/<component sha>.<wasmtime version>.cwasm`, with its SHA-256 in a
//! sidecar file under `<home>/components-sums/`; both are written atomically (a temporary file, then a rename). A later
//! process loads the compiled file only after its SHA-256 matches the recorded one; on a mismatch, a missing sidecar or
//! any load error it compiles again and replaces the files. If the home cannot be written, the component is still
//! compiled and returned, without a cache.
//!
//! The compiled file is kept in your own home and checked against the sha256 recorded when it was written. That catches a file that is damaged, cut short, or left by another version. It does not protect against someone who can already write to your home: such a person could change the recorded sum as well, or change the program itself. Nothing in a local cache could stop that.
//!
//! This crate holds the only `unsafe` call of the Python runtime, `Component::deserialize_file`; `datumesh-local` keeps
//! `#![forbid(unsafe_code)]`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use wasmtime::component::Component;
use wasmtime::Engine;

/// The wasmtime version in the compiled file's name (the `=` pin in this crate's Cargo.toml; change both together).
pub const WASMTIME_VERSION: &str = "50.0.1";

/// Where the compiled form of the component `sha` is kept, and its sidecar, under the home `home`.
pub fn paths(home: &Path, sha: &str) -> (PathBuf, PathBuf) {
    let name = format!("{sha}.{WASMTIME_VERSION}.cwasm");
    (home.join("components").join(&name), home.join("components-sums").join(format!("{name}.sha256")))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The component `sha` for `engine`: from the cache in `home` when its checksum matches, else compiled from `wasm`
/// (the component's bytes, already checked against `sha`), after calling `compiling` once, and kept for the next time
/// when the home can be written. The error is the compile's.
pub fn load(
    engine: &Engine,
    home: &Path,
    sha: &str,
    wasm: &[u8],
    compiling: &mut dyn FnMut(),
) -> Result<Component, String> {
    let (file, sum) = paths(home, sha);
    if let Some(component) = from_cache(engine, &file, &sum) {
        return Ok(component);
    }
    compiling();
    let component = Component::new(engine, wasm).map_err(|e| format!("the component does not compile: {e:#}"))?;
    if let Ok(bytes) = component.serialize() {
        keep(&file, &sum, &bytes);
    }
    Ok(component)
}

/// The compiled file, if it is there, matches its recorded checksum and loads.
fn from_cache(engine: &Engine, file: &Path, sum: &Path) -> Option<Component> {
    let recorded = fs::read_to_string(sum).ok()?;
    let bytes = fs::read(file).ok()?;
    if sha256_hex(&bytes) != recorded.trim() {
        return None;
    }
    drop(bytes);
    // SAFETY: wasmtime requires that the file is a trusted result of `Component::serialize`; this one is the file whose
    // SHA-256 was just checked against the one recorded when it was written (see the crate's documentation for what
    // that does and does not protect against).
    unsafe { Component::deserialize_file(engine, file).ok() }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` atomically: a temporary file beside it, synced, then renamed.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no directory"))?;
    let tmp = dir.join(format!(
        ".{}.{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("x"),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Keeps the compiled `bytes` and their checksum; any failure leaves no cache (the sidecar goes first, so no sum ever
/// stands beside a file it does not describe).
fn keep(file: &Path, sum: &Path, bytes: &[u8]) {
    let _ = fs::remove_file(sum);
    if write_atomic(file, bytes).is_err() {
        return;
    }
    let ok = sum.parent().is_some_and(|d| fs::create_dir_all(d).is_ok())
        && write_atomic(sum, sha256_hex(bytes).as_bytes()).is_ok();
    if !ok {
        let _ = fs::remove_file(file);
    }
}
