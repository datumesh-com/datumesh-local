//! The [Datumesh](https://datumesh.com) local resolver: the mesh's engine on a user's or an
//! agent's machine, over a local store (SQLite by default, one file; PostgreSQL by URL), with
//! the unrooted `local.invalid` namespace, no network except explicit fetches, a `prefetch`
//! that makes a working set warm, a licence gate that forwards what may not be computed here,
//! export and import of working sets, and a localhost endpoint with the mesh's handlers. The
//! `datumesh` binary (crate `datumesh`) is [`cli`]. It is the cache tier of the memory
//! hierarchy, and the thing agents publish to.
//!
//! ```no_run
//! use datumesh_local::{Config, Resolver};
//!
//! let r = Resolver::open(Config::load()?)?;
//! // A cell of the test mesh: fetched once (an explicit fetch), then answered from the store.
//! let reply = r.get(r#"ecb/fx_rate(base: "EUR", quote: "USD", date: 2026-10-30)"#)?;
//! println!("{} {}", reply.status, String::from_utf8_lossy(&reply.body));
//! # Ok::<(), datumesh_local::Error>(())
//! ```
//!
//! # The `local.invalid` namespace
//!
//! Cells this machine defines live under **`local.invalid`** (users write `local/…`; the
//! alias map's default entry maps the prefix `local/` to `local.invalid/`, and every receipt
//! and envelope records the full name). Each machine has its own Ed25519 key, generated at
//! first run and kept in a file of mode 0600 ([`MachineKey`]); its 16-hex key id is the
//! machine id, and receipts this machine signs say `computed_by` `local.invalid#<key id>`.
//!
//! Why `.invalid`: the name is reserved by RFC 2606 and, by RFC 6761 section 6.4, never
//! resolves, so it can never be a real host and no certificate names it (SPEC 2.5, since
//! spec-0.4.3). Local receipts therefore stay in the one receipt format of SPEC section 8,
//! signed like any other, and verify exactly where the machine's key document is known: here
//! (the resolver supplies its own key document, so its receipts verify at `signed` and
//! `recomputed` on this machine), and wherever that document is supplied out of band
//! ([`Resolver::import`] with `--trust-key`). Anywhere else their verification stops at
//! `E_KEY_UNAVAILABLE`. Output labels the signer: [`LOCAL_LABEL`].
//!
//! A function under a rooted namespace may not read a local one: [`Resolver::define`]
//! refuses it ([`Error::UnrootedInput`]).
//!
//! # Answers
//!
//! [`Resolver::get`] answers a call (`name(arg: value, ...)`, a pin `name@<hash>(...)`) or a
//! cell URI with the envelope of SPEC 5.5, exactly as the mesh's `/cell` would, built by the
//! mesh's own handlers ([`datumesh_http::Mesh`]) over the local store:
//!
//! - a cell held (fetched before, or local) answers from the store: no network;
//! - a foreign stored cell not held is fetched once through the HTTP client (checked:
//!   envelope, signature against the publisher's key document, hashes), imported into the
//!   store, then answered from it, so later answers, online or offline, have the same bytes;
//! - a computed cell evaluates here, its foreign inputs fetched the same way, when the
//!   [`LicenceGate`] (licence inheritance, spec-0.4.3 8.5) lets it compute over every input;
//!   over a restricted input its publisher declared, the request is forwarded to the
//!   configured mesh and that mesh's answer (its receipt, its signature) is returned and kept;
//!   over an undeclared one the answer is `unlicensed` (403), here;
//! - a foreign cell that is not held and cannot be fetched (offline, the network down, a host
//!   not allowed) answers `error` with [`FOREIGN_UNAVAILABLE`] (HTTP 502), never
//!   `not_covered`.
//!
//! # Several processes on one home
//!
//! A long-lived process (`serve`, `mcp`; one [`Resolver`]) keeps answers in memory: the engine's
//! memo and the mesh's latest answers. Since 0.7.1 another process may write the same home (a
//! `publish`, an `import-table`) while it runs: each request first reads the store's order-number
//! horizon (one indexed statement) and, when it moved since the last request for a reason other
//! than this process's own writes, clears what it holds in memory. A result is also not stored
//! when a stored input it took from memory was replaced meanwhile, and a stored result whose
//! direct inputs were replaced before it was computed is computed again when read (datumesh-engine
//! 0.8.1), which mends a home where 0.7.0 stored one. 0.7.0 told its memo only of its own writes,
//! so such a process answered, and stored, a result computed from the input it last read.
//!
//! # Network
//!
//! Only explicit fetches reach the network, through the Datumesh HTTP client, and only to the
//! hosts of the configured allowlist: a `get` of a cell not held, `prefetch`, `refresh`, a
//! forwarded request, `find --remote`. The resolver's mesh never resolves names across meshes
//! by itself.

//! # The localhost endpoint
//!
//! [`serve`] binds 127.0.0.1 only and serves the mesh's handlers over the local store, `/cell`
//! through the resolver and `/describe/{id}` as [`Resolver::describe`]. Its mesh document is the
//! unrooted host's, on the loopback origin `http://127.0.0.1:<port>/...`: spec-0.5.0 (9.6, 2.5)
//! allows an unrooted host (a name under `.invalid`) that, and only that, with `http://` on a
//! loopback address (`127.0.0.1`, `[::1]`, `localhost`); rooted hosts stay https-only. Links in
//! answers (`poll`, a page's `next`, `rel="canonical"`) point at `https://local.invalid/...` and
//! cannot be followed.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// The library's own version (datumesh-local's package version). The `datumesh` binary names its
/// own version through [`cli::CommandInfo`].
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(feature = "resolver")]
pub mod acceptance;
#[cfg(feature = "resolver")]
pub mod alias;
#[cfg(feature = "resolver")]
pub mod bundle;
#[cfg(feature = "resolver")]
mod calc;
#[cfg(feature = "resolver")]
mod calculus;
#[cfg(feature = "resolver")]
mod checks;
#[cfg(feature = "resolver")]
mod classes;
#[cfg(feature = "resolver")]
pub mod cli;
#[cfg(feature = "resolver")]
mod computed_slice;
#[cfg(feature = "resolver")]
pub mod config;
#[cfg(feature = "resolver")]
mod fetch;
#[cfg(feature = "resolver")]
mod files;
#[cfg(feature = "resolver")]
mod files_compute;
#[cfg(feature = "resolver")]
mod files_read;
#[cfg(feature = "resolver")]
pub mod gate;

#[cfg(feature = "resolver")]
mod import_file;
#[cfg(feature = "resolver")]
pub mod index;
#[cfg(feature = "resolver")]
mod interval;
#[cfg(feature = "resolver")]
pub mod key;
#[cfg(feature = "resolver")]
mod loader;
#[cfg(feature = "resolver")]
pub mod mcp;
#[cfg(feature = "resolver")]
mod net;
#[cfg(feature = "resolver")]
mod public;
#[cfg(feature = "resolver")]
pub(crate) mod python;
#[cfg(feature = "resolver")]
mod resolver;
#[cfg(feature = "resolver")]
mod rooting;
#[cfg(feature = "resolver")]
pub mod serve;
#[cfg(feature = "resolver")]
mod testcases;
#[cfg(feature = "resolver")]
mod trust;

#[cfg(feature = "resolver")]
mod units;
#[cfg(feature = "resolver")]
mod warm;
#[cfg(feature = "wasm")]
pub mod wasm;

#[cfg(feature = "resolver")]
pub use alias::AliasMap;
#[cfg(feature = "resolver")]
pub use bundle::Imported;
#[cfg(feature = "resolver")]
pub use config::Config;
#[cfg(feature = "resolver")]
pub use gate::LicenceGate;
#[cfg(feature = "resolver")]
pub use key::MachineKey;
#[cfg(feature = "resolver")]
pub use public::PublicPlan;
#[cfg(feature = "resolver")]
pub use resolver::{
    BlobAnswer, BlobContent, Defined, FindAnswer, Found, Prefetched, PublishedCell, PublishedCells, Quarantined,
    Refreshed, Reply, Resolver, Rotated, Searched, Source,
};
#[cfg(feature = "resolver")]
pub use rooting::{RootKind, RootPlan, Rooted, RootedCell, RootedFunction};
#[cfg(feature = "resolver")]
pub use testcases::MissingTests;
#[cfg(feature = "resolver")]
pub use trust::TrustedMachine;

/// The `resolved` member of an envelope for `resolved` (5.5, 16.7), written as core writes it.
pub(crate) fn resolved_member(resolved: &datumesh_core::Resolved) -> Option<datumesh_core::json::Value> {
    datumesh_core::Answer::not_covered()
        .with_resolved(resolved.clone())
        .ok()
        .and_then(|a| a.to_value().get("resolved").cloned())
}

/// The default unrooted host of this machine's cells (config member `host`, CONTRACT-1.8b L4).
pub const LOCAL_HOST: &str = "local.invalid";

/// The label of receipts this machine signed, in CLI and HTTP output.
pub const LOCAL_LABEL: &str = "local, verifies only on this machine";

/// The label of an imported receipt signed by another machine's local key, not trusted.
pub const UNVERIFIABLE_LABEL: &str = "unverifiable: signed by another machine's local key";

/// The `error` code of a foreign cell that is not held and cannot be fetched (offline, the
/// network or the host down, a host not allowed): `E_FOREIGN_UNAVAILABLE` (spec-0.4.3, D78:
/// outcome `error`, HTTP 502, a required envelope member `detail`), datumesh-core's
/// [`ErrorCode::ForeignUnavailable`](datumesh_core::ErrorCode::ForeignUnavailable). The
/// envelope is core's ([`foreign_unavailable_envelope`]).
pub const FOREIGN_UNAVAILABLE: &str = datumesh_core::ErrorCode::ForeignUnavailable.as_str();

/// The HTTP status of [`FOREIGN_UNAVAILABLE`].
pub const FOREIGN_UNAVAILABLE_STATUS: u16 = 502;

/// The envelope of [`FOREIGN_UNAVAILABLE`] with `detail` (core's
/// `Answer::foreign_unavailable`, canonical JSON). This resolver's details:
/// [`ForeignDetail::Offline`](datumesh_core::ForeignDetail::Offline) for offline mode and for
/// a host outside the allowlist (configured not to use the network for it); `network`, `dns`,
/// `tls`, `timeout` or `refused` for a fetch that got no answer.
pub fn foreign_unavailable_envelope(detail: datumesh_core::ForeignDetail) -> Vec<u8> {
    datumesh_core::Answer::foreign_unavailable(detail).to_json()
}

/// What went wrong outside an answer (an answer, `error` envelopes included, is a [`Reply`]).
#[cfg(feature = "resolver")]
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The configuration or the alias map.
    Config(String),
    /// The machine key.
    Key(String),
    /// The store or the index.
    Store(String),
    /// Another mesh's answer failed, or failed its check: the client's code and why.
    Client {
        /// The code (SPEC 10.2).
        code: String,
        /// Why.
        detail: String,
    },
    /// Nothing could be fetched: [`FOREIGN_UNAVAILABLE`], with the failure (`offline`,
    /// `network`, `dns`, `tls`, `timeout`, `refused`, `not allowed`).
    ForeignUnavailable(String),
    /// The cell stopped (SPEC 15.12): its formula, or that of a cell it reads here or on another mesh, said that there is no
    /// value, and why. Its code is `E_FORMULA_STOP` ([`Error::code`]). Provisional.
    Stopped(datumesh_core::Stopped),
    /// The request is malformed or not supported.
    Request(String),
    /// A function under a rooted namespace reads one under an unrooted namespace (SPEC 2.5):
    /// refused at define time. Its code is `E_UNROOTED_INPUT` ([`Error::code`]).
    UnrootedInput {
        /// The function defined.
        function: String,
        /// The unrooted input it reads.
        input: String,
    },
    /// A trusted machine's key document is refused (CONTRACT-1.8b L4): this machine's own host,
    /// a host not under `.invalid`, a replacement that drops a trusted key, a key document that is
    /// not one, a machine not trusted.
    Trust(String),
    /// A formula reads an unrooted host that is neither this machine's nor trusted and unrevoked
    /// (CONTRACT-1.8b L4): refused at define time.
    UntrustedInput {
        /// The function defined.
        function: String,
        /// The unrooted input it reads.
        input: String,
    },
    /// A binding's start is earlier than the mesh clock (rule A): refused, nothing written. The
    /// Display is the library's (`binding start … is earlier than the mesh clock … (rule A)`).
    StartBeforeNow {
        /// The name that would bind.
        name: String,
        /// Its start.
        start: String,
        /// The clock's now.
        now: String,
    },
    /// A name a mesh lists from another mesh (spec-0.7.1 S3, E_LISTED_ELSEWHERE): the mesh that holds its cells, the
    /// name, and the detail (the host is not allowed, and the command that allows it).
    ListedElsewhere {
        /// The mesh that holds the name's cells ().
        mesh: String,
        /// The name.
        name: String,
        /// Why, and what to do.
        detail: String,
    },
    /// The definition failed (the formula's checks).
    Define(String),
    /// A bundle could not be read or written.
    Bundle(String),
    /// A rooting refused (CONTRACT-1.8b L5): the namespace, the key, the key document, a name
    /// not under this machine's host or not bound here.
    Rooting(String),
    /// `serve` was asked to bind an address other than 127.0.0.1.
    Address(String),
    /// A publish's formulas do not pass the public rule (E5): their tests miss derived cases or
    /// branch arms. Nothing was sent. Its code is `E_TESTS_MISSING` ([`Error::code`]).
    TestsMissing(Vec<MissingTests>),
    /// A public mesh refused a publish (its `{error, detail}` answer): the mesh's code and detail.
    Refused {
        /// The mesh's code (SPEC 10.2 or the write path's own).
        code: String,
        /// The mesh's detail as canonical JSON text (a JSON string is its text, unquoted in Display).
        detail: String,
    },
}

#[cfg(feature = "resolver")]
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Config(d) => write!(f, "configuration: {d}"),
            Error::Key(d) => write!(f, "machine key: {d}"),
            Error::Store(d) => write!(f, "store: {d}"),
            // A detail that begins with its code (a formula's own text does) says it once.
            Error::Client { code, detail } => match detail.strip_prefix(code.as_str()) {
                Some(rest) if rest.is_empty() || rest.starts_with(':') => write!(f, "{detail}"),
                _ => write!(f, "{code}: {detail}"),
            },
            Error::ForeignUnavailable(d) => write!(f, "{FOREIGN_UNAVAILABLE}: {d}"),
            // What a person reads: the author's text, and where it was said.
            Error::Stopped(s) => {
                write!(f, "No figure. {}", s.text)?;
                match &s.cell {
                    Some(cell) => write!(f, "\nStopped at: {cell}"),
                    None => Ok(()),
                }
            }
            Error::Request(d) => write!(f, "request: {d}"),
            Error::UnrootedInput { function, input } => write!(
                f,
                "E_UNROOTED_INPUT: {function} is under a rooted namespace and reads {input}, under an unrooted one (SPEC 2.5)"
            ),
            Error::StartBeforeNow { name, start, now } => write!(
                f,
                "binding start {start} of {name} is earlier than the mesh clock {now} (rule A)"
            ),
            Error::ListedElsewhere { detail, .. } => write!(f, "E_LISTED_ELSEWHERE: {detail}"),
            Error::Define(d) => write!(f, "define: {d}"),
            Error::Bundle(d) => write!(f, "bundle: {d}"),
            Error::Rooting(d) => write!(f, "rooting: {d}"),
            Error::Address(d) => write!(f, "address: {d}"),
            Error::Trust(d) => write!(f, "trust: {d}"),
            Error::UntrustedInput { function, input } => write!(
                f,
                "{function} reads {input}, under an unrooted host that is neither this machine's nor trusted here (CONTRACT-1.8b L4)"
            ),
            Error::TestsMissing(list) => {
                write!(f, "E_TESTS_MISSING: the public rule is not met")?;
                for m in list {
                    write!(
                        f,
                        "\n{}: branches {} of {} covered",
                        m.function, m.branches_covered, m.branches_total
                    )?;
                    for c in &m.cases {
                        write!(f, "\n  {c}")?;
                    }
                }
                Ok(())
            }
            Error::Refused { code, detail } => match datumesh_core::json::parse(detail.as_bytes()) {
                Ok(datumesh_core::json::Value::String(text)) => write!(f, "{code}: {text}"),
                _ => write!(f, "{code}: {detail}"),
            },
        }
    }
}

#[cfg(feature = "resolver")]
impl std::error::Error for Error {}

#[cfg(feature = "resolver")]
impl Error {
    /// The spec code of this error, when it has one (SPEC 10.2 and the error codes of this
    /// crate): `E_UNROOTED_INPUT` for [`Error::UnrootedInput`], [`FOREIGN_UNAVAILABLE`] for
    /// [`Error::ForeignUnavailable`]. A [`Error::Client`] carries its code as a string.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Error::UnrootedInput { .. } => Some("E_UNROOTED_INPUT"),
            Error::ForeignUnavailable(_) => Some(FOREIGN_UNAVAILABLE),
            Error::ListedElsewhere { .. } => Some("E_LISTED_ELSEWHERE"),
            Error::TestsMissing(_) => Some("E_TESTS_MISSING"),
            Error::Stopped(_) => Some(datumesh_core::Fault::Stop.as_str()),
            _ => None,
        }
    }
}
