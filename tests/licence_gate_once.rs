//! datumesh-local 0.7.2, speed repair (track 1, 25 Dec): `gate_check` decides the licence once for each
//! (function, licence, signer) instead of opening every member receipt on each read. The repair must change no
//! answer and no error, so these tests compare what the gate decides, read after read, with what a fresh resolver
//! decides for the same request on its own: the decision of one request never leaks into another (a function that
//! is allowed does not allow another; a licence that is refused is refused on the second read as on the first, with
//! the same error).
//!
//! No new API. Written against the test mesh (`tests/common`): `ecb/fx_cross` is declared for the restricted test
//! licence (a read over the NOK cell is forwarded), `ecb/fx_cross_undeclared` is not (it is refused), both compute
//! locally over the open cells (GBP), `scripture/strip_niqqud` is declared for the UXLC licence (forwarded). Two
//! licences (CC-BY-4.0 and CC0-1.0 open ones, the restricted test licence, the UXLC licence) and two signers (the
//! test mesh, and this machine, `local.invalid`, whose receipts the second read of a function over a computed cell
//! meets) are in play.
//!
//! LEFT OUT, said plainly: a test that the second read opens no member receipt. The local store is sealed and these
//! tests have no statement counter on it (the wire counter of the engine's tests is PostgreSQL-only; the resolver's
//! store here is SQLite), and `gate_check` is private. Inventing a counting API is not allowed; the engine's counted
//! tests (tests/kept_lists.rs in datumesh-engine) count the same thing at its source. Also left out: acceptance
//! changed between two requests with `datumesh licence accept` (needs the production-mesh fake of
//! `tests/support/prod_mesh.rs`); the gate's decision is made again in every request, so it is not at risk.

mod common;

use common::*;
use datumesh_local::{Reply, Resolver, Source};

const NOK_X: &str = r#"ecb/fx_cross(base: "USD", quote: "NOK", date: 2026-10-30)"#;
const NOK_U: &str = r#"ecb/fx_cross_undeclared(base: "USD", quote: "NOK", date: 2026-10-30)"#;
const GBP_X: &str = r#"ecb/fx_cross(base: "USD", quote: "GBP", date: 2026-10-30)"#;
const GBP_U: &str = r#"ecb/fx_cross_undeclared(base: "USD", quote: "GBP", date: 2026-10-30)"#;
const STRIP: &str = r#"scripture/strip_niqqud(book: "Gen", chapter: 1, verse: 1)"#;
/// The same function over another day of the same cells (more members of the same licences and signer).
const GBP_X2: &str = r#"ecb/fx_cross(base: "USD", quote: "GBP", date: 2026-10-29)"#;
const NOK_U2: &str = r#"ecb/fx_cross_undeclared(base: "USD", quote: "NOK", date: 2026-10-29)"#;

const ALL: [&str; 8] = [GBP_X, GBP_U, NOK_X, NOK_U, STRIP, GBP_X2, NOK_U2, GBP_X];

/// What a reader of the reply can tell: status, outcome, where the answer came from, the detail, and who signed it
/// and under which licence (the receipt's `computed_by` and `licence`; none for a refusal).
#[derive(Debug, PartialEq, Eq, Clone)]
struct Seen {
    status: u16,
    outcome: String,
    /// Whether the gate forwarded the request to the mesh (stable; Fetched / Local / "(cached)" are not).
    forwarded: bool,
    /// The refusal's code (`not_declared`, ...), none for an answer.
    code: String,
    computed_by: String,
    licence: String,
}

fn seen(r: &Resolver, a: &Reply) -> Seen {
    let env = envelope(&a.body);
    let (computed_by, licence) = match a.receipt() {
        Some(_) => {
            let rc = receipt(&a.body);
            (s(&rc, "computed_by").replace(&r.key_id(), "<key>"), s(&rc, "licence"))
        }
        None => (String::new(), String::new()),
    };
    Seen {
        status: a.status,
        outcome: if a.status == 200 { String::new() } else { s(&env, "outcome") },
        forwarded: matches!(a.source, Source::Forwarded { .. }),
        code: ["not_declared", "declaration_not_open", "restricted_conflict"]
            .iter()
            .find(|c| a.detail.as_deref().unwrap_or("").contains(**c))
            .map(|c| c.to_string())
            .unwrap_or_default(),
        computed_by,
        licence,
    }
}

fn ask(r: &Resolver, call: &str) -> Seen {
    let a = r.get(call).unwrap_or_else(|e| panic!("{call}: {e}"));
    seen(r, &a)
}

/// What each request gives on a fresh machine, asked on its own.
fn alone(up: &Upstream, call: &str) -> Seen {
    let dir = TempDir::new("gate-once-alone");
    let r = resolver(&dir, up);
    ask(&r, call)
}

#[test]
fn the_requests_have_the_decisions_the_test_means_them_to_have() {
    let up = upstream();
    assert_eq!((alone(&up, GBP_X).status, alone(&up, GBP_U).status), (200, 200));
    assert_eq!(alone(&up, NOK_U).status, 403);
    assert_eq!(alone(&up, NOK_U).outcome, "unlicensed");
    assert!(alone(&up, NOK_X).forwarded);
    assert!(alone(&up, STRIP).forwarded);
}

/// A licence that is refused is refused on the first read and on every later one, with the same refusal code.
#[test]
fn a_refused_licence_is_refused_on_every_read_with_the_same_error() {
    let up = upstream();
    let dir = TempDir::new("gate-once-refused");
    let r = resolver(&dir, &up);
    let first = ask(&r, NOK_U);
    assert_eq!(first.status, 403, "{first:?}");
    assert_eq!(first.outcome, "unlicensed");
    assert!(first.code == "not_declared", "{first:?}");
    for n in 2..=4 {
        assert_eq!(ask(&r, NOK_U), first, "read {n}");
    }
    // Offline too (the inputs and the key document are held by now): the same refusal, no round trip.
    r.set_offline(true);
    let before = up.requests();
    assert_eq!(ask(&r, NOK_U), first, "offline");
    assert_eq!(up.requests(), before);
    r.set_offline(false);
    // Another day of the same cells: as on a fresh machine, and the same on the second read.
    let other = ask(&r, NOK_U2);
    assert_eq!(other, alone(&up, NOK_U2));
    assert_eq!(ask(&r, NOK_U2), other);
}

/// A refusal is not remembered as a permission, nor a permission as a refusal: the request that is refused is
/// refused with open reads of the same function before it and after it.
#[test]
fn an_allowed_function_does_not_allow_another_and_a_refused_one_stays_refused() {
    let up = upstream();
    let dir = TempDir::new("gate-once-allowed");
    let r = resolver(&dir, &up);
    // fx_cross_undeclared over open cells is allowed (twice: the second read of it)...
    let ok = ask(&r, GBP_U);
    assert_eq!((ok.status, ok.licence.as_str()), (200, "CC-BY-4.0"), "{ok:?}");
    assert_eq!(ask(&r, GBP_U).status, 200);
    // ... and does not allow itself over the restricted cell, nor fx_cross's forward be refused.
    let refused = ask(&r, NOK_U);
    assert_eq!((refused.status, refused.outcome.as_str()), (403, "unlicensed"), "{refused:?}");
    assert_eq!(ask(&r, GBP_X).status, 200);
    let fwd = ask(&r, NOK_X);
    assert_eq!(fwd.status, 200, "{fwd:?}");
    assert!(fwd.forwarded, "{fwd:?}");
    assert_eq!(fwd.licence, RESTRICTED);
    // Again, in the other order: the refused one is still refused, the forwarded one still forwarded.
    assert_eq!(ask(&r, NOK_X), fwd);
    assert_eq!(ask(&r, NOK_U), refused);
    assert_eq!(ask(&r, GBP_U).status, 200);
    assert_eq!(ask(&r, NOK_U), refused);
    // A function allowed over a licence of another publisher (UXLC, declared for strip_niqqud) is forwarded, and
    // allows nothing for fx_cross_undeclared.
    let strip = ask(&r, STRIP);
    assert_eq!(strip.licence, UXLC_LICENCE, "{strip:?}");
    assert_eq!(ask(&r, STRIP), strip);
    assert_eq!(ask(&r, NOK_U), refused);
}

/// Every request, in every order of a rotation and in the reverse, on one machine, decides as it does alone on a
/// fresh one: nothing a request decided changes another's decision.
#[test]
fn every_request_decides_as_it_does_alone_whatever_was_asked_before() {
    let up = upstream();
    let alone_of: Vec<Seen> = ALL.iter().map(|c| alone(&up, c)).collect();
    for shift in 0..ALL.len() {
        for reversed in [false, true] {
            let mut order: Vec<usize> = (0..ALL.len()).map(|i| (i + shift) % ALL.len()).collect();
            if reversed {
                order.reverse();
            }
            let dir = TempDir::new("gate-once-order");
            let r = resolver(&dir, &up);
            // Twice round: the second read of each is the one a gate that decides once would answer from memory.
            for round in 1..=2 {
                for &i in &order {
                    assert_eq!(
                        ask(&r, ALL[i]),
                        alone_of[i],
                        "{} (shift {shift}, reversed {reversed}, round {round}, after {:?})",
                        ALL[i],
                        order
                    );
                }
            }
        }
    }
}

/// Two resolvers of one process (so any process-wide memory is shared): one asks only the refused request, the
/// other only the allowed one over the same cells' licences; neither answer changes.
#[test]
fn two_machines_in_one_process_do_not_share_decisions() {
    let up = upstream();
    let (d1, d2) = (TempDir::new("gate-once-m1"), TempDir::new("gate-once-m2"));
    let (a, b) = (resolver(&d1, &up), resolver(&d2, &up));
    let ok = ask(&a, GBP_U);
    let no = ask(&b, NOK_U);
    assert_eq!((ok.status, no.status), (200, 403));
    for _ in 0..2 {
        assert_eq!(ask(&a, GBP_U), ok);
        assert_eq!(ask(&b, NOK_U), no);
        // The other machine's allowed function over the other's cells: refused here as on a fresh one.
        assert_eq!(ask(&a, NOK_U), no);
        assert_eq!(ask(&b, GBP_U), ok);
    }
}
