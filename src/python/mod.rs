//! Python functions, stage P1 (DRAFT-spec-python-p1.md section 17; CONTRACT-python-functions.md 1-3): a function whose
//! descriptor says `lang: python` is evaluated by the sandbox component, a WebAssembly component named by its SHA-256
//! in `code.runtime`. This module holds what a build with or without the cargo feature `python` shares (the one
//! component this build knows); the runtime itself (wasmtime and the gate) is behind the feature.
//!
//! **The component** is taken only from `<data dir>/components/<sha256>.wasm`, checked by its hash; nothing is
//! fetched. **Column mode:** one evaluation of the body computes every row of the function's table as of its asof; the
//! engine's per-cell [`Runtime`](datumesh_engine::Runtime) is fed from that one table (see [`runtime`]), and `get`
//! stores every row. **Faults** (`E_PY_INPUT_UNDECLARED`, `E_PY_RAISED`, `E_PY_VALUE`, `E_PY_OUTPUT`) are the engine's
//! (`datumesh_core::Fault`) and are kept beside the store as long as the inputs read are the same; **failures**
//! (`E_PY_TRAP`, `E_PY_BUDGET`) are `error` `E_EVAL_UNAVAILABLE` and kept nowhere.

#[cfg(feature = "python")]
mod host;
#[cfg(feature = "python")]
pub(crate) mod runtime;

/// The SHA-256 of the one component this build runs (datumesh-python-sandbox, branch `runtime-world`, built
/// reproducibly: two independent builds gave these bytes).
#[cfg_attr(not(feature = "python"), allow(dead_code))]
pub const COMPONENT_SHA256: &str = "d53474859d28207c8d1fbb0c1ef9bd20151dd415538254ef31b63ab6dee8bf5c";

/// The Python fuel of one evaluation when the configuration gives none: WebAssembly instructions (wasmtime's default
/// costing). An ~80-line pandas job takes a small part of it.
pub const DEFAULT_FUEL: u64 = 20_000_000_000;

#[cfg(feature = "python")]
/// `code.runtime` of a descriptor of this build's component: `sha256:<hex>`.
pub(crate) fn runtime_ref() -> String {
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
