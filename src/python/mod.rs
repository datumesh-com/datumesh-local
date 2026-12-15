//! Python functions, stage P1 (DRAFT-spec-python-p1.md section 17; CONTRACT-python-functions.md 1-3): a function whose
//! descriptor says `lang: python` is evaluated by the sandbox component, a WebAssembly component named by its SHA-256
//! in `code.sandbox_checksum`. This module holds what a build with or without the cargo feature `python` shares (the one
//! component this build knows); the runtime itself (wasmtime and the gate) is behind the feature.
//!
//! **The component** is taken from `<data dir>/components/<sha256>.wasm`, checked by its hash. When it is not there
//! and the home is not offline, it is downloaded once from the release asset of datumesh-python-sandbox at an address
//! compiled in (see [`download`]), checked and kept. **Column mode:** one evaluation of the body computes every row of the function's table as of its asof; the
//! engine's per-cell [`Runtime`](datumesh_engine::Runtime) is fed from that one table (see [`runtime`]), and `get`
//! stores every row. **Faults** (`E_PY_INPUT_UNDECLARED`, `E_PY_RAISED`, `E_PY_VALUE`, `E_PY_OUTPUT`) are the engine's
//! (`datumesh_core::Fault`) and are kept beside the store as long as the inputs read are the same; **failures**
//! (`E_PY_TRAP`, `E_PY_BUDGET`) are `error` `E_EVAL_UNAVAILABLE` and kept nowhere.

#[cfg(feature = "python")]
mod download;
#[cfg(feature = "python")]
mod host;
#[cfg(feature = "python")]
pub(crate) mod runtime;

/// The SHA-256 of the one component this build runs (datumesh-python-sandbox, branch `runtime-world`, built
/// reproducibly: two independent builds gave these bytes).
#[cfg_attr(not(feature = "python"), allow(dead_code))]
pub const COMPONENT_SHA256: &str = "8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c";

/// The Python fuel of one evaluation when the configuration gives none: WebAssembly instructions (wasmtime's default
/// costing). An ~80-line pandas job takes a small part of it.
pub const DEFAULT_FUEL: u64 = 20_000_000_000;

/// The member of `code` that names the sandbox of a python function: the one place its name is written here.
pub(crate) const SANDBOX_CHECKSUM_MEMBER: &str = "sandbox_checksum";

#[cfg(feature = "python")]
/// `code.sandbox_checksum` of a descriptor of this build's component: `sha256:<hex>`.
pub(crate) fn sandbox_ref() -> String {
    format!("sha256:{COMPONENT_SHA256}")
}

/// The line said, once, when the component has to be compiled for this machine.
#[cfg(feature = "python")]
pub(crate) const WAITING: &str =
    "python: preparing the sandbox for this machine, once only (about a minute); later runs start at once";

#[cfg(feature = "python")]
thread_local! {
    /// Where this thread's notices go: `None` says them on the process's stderr at once; `Some` keeps them for the
    /// command line run that set it, which writes them to its own error stream (see [`buffer_notices`]).
    static NOTICES: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// A line for the person waiting, on stderr (or kept for the command's error stream, see [`buffer_notices`]).
#[cfg(feature = "python")]
pub(crate) fn notice(line: &str) {
    let kept = NOTICES.with(|n| match n.borrow_mut().as_mut() {
        Some(v) => {
            v.push(line.to_string());
            true
        }
        None => false,
    });
    if !kept {
        eprintln!("{line}");
    }
}

/// Starts keeping this thread's notices (a command line run with its own error stream).
#[cfg(feature = "python")]
pub(crate) fn buffer_notices() {
    NOTICES.with(|n| *n.borrow_mut() = Some(Vec::new()));
}

/// The notices kept since the last call (and keeps going), or none when they are not kept.
#[cfg(feature = "python")]
pub(crate) fn take_notices() -> Vec<String> {
    NOTICES.with(|n| n.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

/// Stops keeping this thread's notices; the ones not yet taken.
#[cfg(feature = "python")]
pub(crate) fn unbuffer_notices() -> Vec<String> {
    NOTICES.with(|n| n.borrow_mut().take().unwrap_or_default())
}

/// What one evaluation of a Python function did, for `datumesh run`: set by the runtime when it evaluated the body (or
/// failed to start), read by the command after the answer. Not set when the answer came from the store or from a kept fault.
#[cfg(feature = "python")]
#[derive(Clone, Debug)]
pub(crate) struct RunReport {
    /// The WebAssembly instructions the body used.
    pub fuel: u64,
    pub result: RunResult,
}

#[cfg(feature = "python")]
#[derive(Clone, Debug)]
pub(crate) enum RunResult {
    /// The rows of the table the body returned.
    Table(usize),
    /// A fault (kept): the code and the detail.
    Fault(String, String),
    /// A failure (kept nowhere): its text, the code first.
    Failure(String),
}

#[cfg(feature = "python")]
thread_local! {
    static REPORT: std::cell::RefCell<Option<RunReport>> = const { std::cell::RefCell::new(None) };
}

#[cfg(feature = "python")]
pub(crate) fn set_report(r: RunReport) {
    REPORT.with(|c| *c.borrow_mut() = Some(r));
}

/// The report of the evaluation since the last call, if the body was evaluated.
#[cfg(feature = "python")]
pub(crate) fn take_report() -> Option<RunReport> {
    REPORT.with(|c| c.borrow_mut().take())
}
