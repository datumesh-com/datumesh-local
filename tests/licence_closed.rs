//! datumesh-local, a declaration CLOSED with `valid_to` and a licence acceptance taken back (SPEC 9.2: an entry is never removed, it is
//! closed; 8.5; 10.3), as ONE running resolver decides it (`get`). A standing-go test; provisional; written, not compiled or run. What
//! each case gives is printed (`--nocapture`); every wrong answer is collected and listed at the end.
//!
//! The test mesh declares `ecb/fx_cross` for the restricted test licence from 2026-09-01. The resolver runs on a `ManualClock`. The close
//! reaches the machine as a fetch of the publisher's key document would bring it: the closed document is put in the machine's store
//! through a SECOND connection to `store.sqlite` (and in the upstream's, so a later fetch agrees); the resolver is not told.
//!
//! 1. A restricted input DECLARED for the function is forwarded, never signed here. After the close, a NEW cell of the same function is
//!    refused `unlicensed` and not forwarded, also right after a sibling was forwarded (just before the close).
//! 2. A licence ACCEPTED here: figures are made. The acceptance is taken back (`revoke_licence`): a new cell is refused by the running
//!    process.
//! 3. Figures held before the close keep whatever they give today: printed, not pinned.

mod common;

use common::*;
use datumesh_http::keydoc::with_declaration;
use datumesh_local::{Reply, Resolver, Source};
use datumesh_store::{SqliteStore, Store};

const FN: &str = "mesh-test.datumesh.com/ecb/fx_cross";
const DECLARED_FROM: &str = "2026-09-01T00:00:00.000000Z";
const OPEN: &str = "2026-12-01T00:00:00.000000Z";
const JUST_BEFORE: &str = "2026-12-01T00:09:59.000000Z";
const T: &str = "2026-12-01T00:10:00.000000Z";
const AFTER: &str = "2026-12-01T00:20:00.000000Z";
/// The restricted cells: the seed has ONE NOK rate (EUR to NOK on 2026-10-30), so a sibling reads it as USD to NOK, and the NEW cell of the
/// same function is GBP to NOK on the same day (the formula reads the quote's rate, NOK, restricted, then EUR to GBP, open); the same two for
/// the undeclared function. NO_DATA is the control: 2026-10-29 has no NOK rate, so it is "not covered" (404), never a refusal.
const NOK_X: &str = r#"ecb/fx_cross(base: "USD", quote: "NOK", date: 2026-10-30)"#;
const NOK_X2: &str = r#"ecb/fx_cross(base: "GBP", quote: "NOK", date: 2026-10-30)"#;
const NO_DATA: &str = r#"ecb/fx_cross(base: "USD", quote: "NOK", date: 2026-10-29)"#;
const NOK_U: &str = r#"ecb/fx_cross_undeclared(base: "USD", quote: "NOK", date: 2026-10-30)"#;
const NOK_U2: &str = r#"ecb/fx_cross_undeclared(base: "GBP", quote: "NOK", date: 2026-10-30)"#;

/// What a reader of the reply can tell.
#[derive(Debug, PartialEq, Eq, Clone)]
struct Seen {
    status: u16,
    outcome: String,
    forwarded: bool,
    computed_by: String,
    licence: String,
    detail: String,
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
        computed_by,
        licence,
        detail: a.detail.clone().unwrap_or_default(),
    }
}

fn ask(r: &Resolver, call: &str) -> Seen {
    let a = r.get(call).unwrap_or_else(|e| panic!("{call}: {e}"));
    seen(r, &a)
}

fn show(label: &str, s: &Seen) {
    eprintln!(
        "licence_closed: {label}: {} {} forwarded {} licence {} by {} ({})",
        s.status, s.outcome, s.forwarded, s.licence, s.computed_by, s.detail
    );
}

fn finish(wrong: Vec<String>) {
    for w in &wrong {
        eprintln!("licence_closed: WRONG: {w}");
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The close of `fx_cross`'s entry at `T`, put in the machine's store through a second connection and in the upstream's.
fn close(up: &Upstream, dir: &TempDir) {
    let doc = up.store.namespace(HOST).unwrap().unwrap().keydoc;
    let (doc, _) = with_declaration(HOST, &doc, FN, RESTRICTED, DECLARED_FROM, Some(T)).unwrap();
    up.store.put_namespace(HOST, &doc, JUST_BEFORE).unwrap();
    let local = SqliteStore::open(dir.path().join("store.sqlite")).unwrap();
    local.put_namespace(HOST, &doc, JUST_BEFORE).unwrap();
}

fn refused(s: &Seen) -> bool {
    s.status == 403 && s.outcome == "unlicensed" && !s.forwarded
}

/// 1 and 3. A declared restricted input is forwarded; after the close a new cell is refused and not forwarded, also right after a
/// sibling was forwarded; the sibling and the figure held before are printed.
#[test]
fn a_new_cell_after_the_close_is_refused_and_not_forwarded() {
    let mut wrong = Vec::new();
    let up = upstream();
    let dir = TempDir::new("closed-forward");
    let clock = ManualClock::new(OPEN);
    let r = resolver_at(&dir, &up, &clock);
    let first = ask(&r, NOK_X);
    show("NOK_X while open", &first);
    if !(first.status == 200 && first.forwarded && first.licence == RESTRICTED) {
        wrong.push(format!("setup: NOK_X while open is not forwarded under the restricted licence: {first:?}"));
    }
    // The new cell can be answered at all: a fresh machine before the close gets it forwarded with 200.
    let dir0 = TempDir::new("closed-forward-proof");
    let proof = ask(&resolver_at(&dir0, &up, &clock), NOK_X2);
    show("NOK_X2 on a fresh machine BEFORE the close (proof it can be answered)", &proof);
    if !(proof.status == 200 && proof.forwarded) {
        wrong.push(format!("setup: NOK_X2 before the close is not forwarded with 200: {proof:?}"));
    }
    // The control: no data is "not covered", never a refusal.
    let no_data = ask(&r, NO_DATA);
    show("NO_DATA before the close (control)", &no_data);
    if (no_data.status, no_data.outcome.as_str()) != (404, "not_covered") {
        wrong.push(format!("control: NO_DATA before the close is {no_data:?}, want 404 not_covered"));
    }
    // A sibling forwarded just before the close.
    clock.set(JUST_BEFORE);
    let sibling = ask(&r, NOK_X);
    show("NOK_X just before T (a sibling asked again)", &sibling);
    close(&up, &dir);
    clock.set(AFTER);
    let new = ask(&r, NOK_X2);
    show("NOK_X2 after T (a new cell of the same function)", &new);
    if !refused(&new) {
        wrong.push(format!("NOK_X2 after T: {new:?} (want 403 unlicensed, not forwarded)"));
    }
    let again = ask(&r, NOK_X2);
    if again != new {
        wrong.push(format!("NOK_X2 after T asked twice: {new:?} then {again:?}"));
    }
    let no_data = ask(&r, NO_DATA);
    show("NO_DATA after the close (control)", &no_data);
    if (no_data.status, no_data.outcome.as_str()) != (404, "not_covered") {
        wrong.push(format!("control: NO_DATA after the close is {no_data:?}, want 404 not_covered"));
    }
    // 3. The figure held before: printed, not pinned.
    show("NOK_X after T (held before the close; not pinned)", &ask(&r, NOK_X));
    // A fresh machine on the same upstream after the close, for the measure of the new cell.
    let dir2 = TempDir::new("closed-forward-fresh");
    let fresh = resolver_at(&dir2, &up, &clock);
    let alone = ask(&fresh, NOK_X2);
    show("NOK_X2 after T on a fresh machine (the measure)", &alone);
    if refused(&alone) != refused(&new) {
        wrong.push(format!("NOK_X2: the running machine gives {new:?}, a fresh one {alone:?}"));
    }
    finish(wrong);
}

/// 2. A licence ACCEPTED here: figures are made; the acceptance is taken back: a new cell is refused by the running process.
#[test]
fn an_acceptance_taken_back_refuses_a_new_cell_in_the_running_process() {
    let mut wrong = Vec::new();
    let up = upstream();
    let dir = TempDir::new("closed-accept");
    let r = resolver(&dir, &up);
    let before = ask(&r, NOK_U);
    show("NOK_U before accepting", &before);
    if before.status != 403 {
        wrong.push(format!("setup: NOK_U before accepting is {before:?}, want refused"));
    }
    match r.accept_licence(RESTRICTED) {
        Ok(a) => eprintln!("licence_closed: accepted {} at {}", a.licence, a.accepted_at),
        Err(e) => wrong.push(format!("setup: accept_licence: {e}")),
    }
    let made = ask(&r, NOK_U);
    show("NOK_U after accepting", &made);
    if made.status != 200 || made.forwarded {
        wrong.push(format!("NOK_U after accepting: {made:?} (want made here, status 200, not forwarded)"));
    }
    // The new cell can be answered at all: a fresh machine that has the licence accepted makes it, 200.
    let dir0 = TempDir::new("closed-accept-proof");
    let other = resolver(&dir0, &up);
    if let Err(e) = other.accept_licence(RESTRICTED) {
        wrong.push(format!("setup: accept_licence on the proof machine: {e}"));
    }
    let proof = ask(&other, NOK_U2);
    show("NOK_U2 on a fresh machine with the licence accepted (proof it can be answered)", &proof);
    if proof.status != 200 {
        wrong.push(format!("setup: NOK_U2 with the licence accepted is {proof:?}, want 200"));
    }
    // The file's modification time is what a running process sees change.
    std::thread::sleep(std::time::Duration::from_millis(50));
    match r.revoke_licence(RESTRICTED) {
        Ok(true) => {}
        other => wrong.push(format!("setup: revoke_licence gave {other:?}")),
    }
    let new = ask(&r, NOK_U2);
    show("NOK_U2 after the acceptance was taken back (a new cell)", &new);
    if !refused(&new) {
        wrong.push(format!("NOK_U2 after the revocation: {new:?} (want 403 unlicensed)"));
    }
    show("NOK_U after the acceptance was taken back (held before; not pinned)", &ask(&r, NOK_U));
    finish(wrong);
}
