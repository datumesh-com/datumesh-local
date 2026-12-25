//! The licence gate: whether this machine may compute over an input (the user's decision L1 C,
//! 2026-11-13). Since 0.2.0 it is the engine's rule, licence inheritance (spec-0.4.3 8.5,
//! datumesh-core's `inherit_licence`, with the declarations of the function's publisher from
//! the key document of `cell.ns`'s host held in the local store), plus one rule of this
//! resolver's own: **a restricted licence is never signed by an unrooted key**. A receipt
//! signed `local.invalid#<key id>` verifies only on this machine, so a restricted result signed
//! here could not be shown to anyone as the publisher's entitled computation.
//!
//! For each input an evaluation reads, [`LicenceGate::permits`] answers:
//!
//! | The input | Decision | The request |
//! |---|---|---|
//! | local (its signer's host is unrooted) | [`GateDecision::Compute`] | evaluated here |
//! | under an open licence (8.5's tiers 1-3: CC0-1.0, PDDL-1.0, MIT, Apache-2.0, CC-BY-4.0, OGL-UK-3.0, CC-BY-SA-4.0, ODbL-1.0) | [`GateDecision::Compute`] | evaluated here; the engine gives the result the inherited licence |
//! | restricted (any other licence, every `https://` one included), declared by the publisher for this function and open now | [`GateDecision::Forward`] | forwarded to the configured mesh; its receipt is returned |
//! | restricted, not declared (or the declaration not open) | [`GateDecision::Refuse`] | `unlicensed` (403) here, without a round trip |
//!
//! Conflicts among several inputs (two share-alike licences, two restricted ones, share-alike
//! with restricted) are the engine's to refuse when it signs (`unlicensed`, 403), by the same
//! rule. The decision is made here and nowhere else.
//!
//! **Delivery.** The gate decides computation only. A restricted cell the mesh delivers is
//! held here like any other (fetched, prefetched, exported): delivery is allowed; the licence
//! binds computation. When per-principal delivery arrives (plan 3.4), a cell the mesh answers
//! `unlicensed` never arrives, so there is nothing to hold.
//!
//! The licences this machine accepted (datumesh-local 0.5.1, L4: `datumesh licence accept`) are
//! applied by the resolver after this gate: a restricted input whose licence is accepted is
//! computed here, and a receipt this machine signed under a restricted licence that is not
//! accepted is refused (see `fetch.rs`, `acceptance.rs`).
//!
//! The open list of 0.1.0 and 0.1.1 (`open_licences` in the configuration) is no longer a
//! computation gate and nothing uses it; it is still accepted in the configuration file, and
//! ignored (deprecated).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use datumesh_core::{inherit_licence, Declarations, LicenceReason};

/// What the gate decides for one input of an evaluation (see the module documentation).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateDecision {
    /// Evaluate here.
    Compute,
    /// Forward the request to the configured mesh: a declared restricted input.
    Forward,
    /// Answer `unlicensed` here: the inheritance rule refuses (`not_declared`,
    /// `declaration_not_open`).
    Refuse(LicenceReason),
}

/// The gate's decision (see the module documentation). It holds no state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LicenceGate {
    _private: (),
}

/// Whether a host is unrooted (SPEC 2.5: its last label is `invalid`).
pub fn is_unrooted(host: &str) -> bool {
    host == "invalid" || host.ends_with(".invalid")
}

impl LicenceGate {
    /// The gate.
    pub fn new() -> LicenceGate {
        LicenceGate::default()
    }

    /// The decision for an input under `licence`, signed by a key of `signer_host`, read by
    /// the function `function` (its full name) whose publisher's declarations are
    /// `declarations` (the key document of the host of the function's namespace, as held;
    /// `None` when it has none), for a receipt to be issued at `issued`.
    pub fn permits(
        &self,
        function: &str,
        licence: &str,
        signer_host: &str,
        declarations: Option<&Declarations>,
        issued: &str,
    ) -> GateDecision {
        if is_unrooted(signer_host) {
            return GateDecision::Compute;
        }
        let rule = inherit_licence([licence], declarations, function, issued, "");
        match (rule.licence, rule.reason) {
            (Some(_), LicenceReason::Declared) => GateDecision::Forward,
            (Some(_), _) => GateDecision::Compute,
            (None, reason) => GateDecision::Refuse(reason),
        }
    }
}

/// What the gate judges an input receipt by: its licence and its signer's host.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) struct Terms {
    licence: String,
    signer_host: String,
}

/// The most receipts [`ReceiptTerms`] holds (about 45 MB); past it, it starts afresh.
const TERMS_CAPACITY: usize = 900_000;

/// The terms of the receipts the gate has read, by receipt hash: a receipt is opened once in a process, however many
/// evaluations read it. A receipt never changes under its hash. No decision is held here: whether the terms let a
/// function be computed (its publisher's declarations, the licences accepted, the moment) is decided by each evaluation.
#[derive(Default)]
pub(crate) struct ReceiptTerms {
    state: Mutex<TermsHeld>,
}

#[derive(Default)]
struct TermsHeld {
    by_receipt: HashMap<[u8; 32], Arc<Terms>>,
    /// The distinct terms: the receipts under the same ones share them.
    distinct: HashSet<Arc<Terms>>,
}

/// A receipt hash as its 32 bytes; `None` for anything else.
fn hash_bytes(hash: &str) -> Option<[u8; 32]> {
    let h = hash.as_bytes();
    if h.len() != 64 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for (o, pair) in out.iter_mut().zip(h.chunks_exact(2)) {
        *o = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(out)
}

impl ReceiptTerms {
    /// The terms of the receipt `hash`, when it was read before.
    pub(crate) fn get(&self, hash: &str) -> Option<Arc<Terms>> {
        let key = hash_bytes(hash)?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).by_receipt.get(&key).cloned()
    }

    /// Holds the terms of the receipt `hash`, read from it, and returns them.
    pub(crate) fn put(&self, hash: &str, licence: &str, signer_host: &str) -> Arc<Terms> {
        let terms = Terms { licence: licence.to_string(), signer_host: signer_host.to_string() };
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if s.by_receipt.len() >= TERMS_CAPACITY {
            *s = TermsHeld::default();
        }
        let shared = match s.distinct.get(&terms) {
            Some(t) => t.clone(),
            None => {
                let t = Arc::new(terms);
                s.distinct.insert(t.clone());
                t
            }
        };
        if let Some(key) = hash_bytes(hash) {
            s.by_receipt.insert(key, shared.clone());
        }
        shared
    }
}
