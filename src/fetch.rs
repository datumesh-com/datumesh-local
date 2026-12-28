//! Explicit fetches and the import into the store (the `Foreign` layer pattern: the HTTP
//! client fetches and checks, then the store's `put_*` checks again and keeps), and the
//! runtime layer through which every evaluation reads: foreign inputs fetched when allowed,
//! and every input receipt shown to the licence gate before its value is used.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use datumesh_core::json::{self, Value};
use datumesh_core::{
    Arg, Args, Cell, ErrorCode, Fault, ForeignDetail, FunctionDescriptor, KeyDocument, Keys, LicenceReason, Receipt,
    Reference, Request, Scalar, Stopped, Type, Withdrawal,
};
use datumesh_engine::{
    Budget, Clock, EvalError, FnBinding, Input, Inputs, KeySet, Member, Pattern, Runtime, SlicePattern, Stopping,
};
use datumesh_http::client::{pct, Client, ClientError, Fetched};
use datumesh_store::Store;

use crate::acceptance::{accept_hint, is_restricted, Acceptance};
use crate::config::Config;
use crate::gate::{is_unrooted, GateDecision, LicenceGate, ReceiptTerms, Terms};
use crate::index::{HeldCell, Index};
use crate::key::MachineKey;

/// The latest instant.
pub(crate) const END: &str = "9999-12-31T23:59:59.999999Z";
/// The earliest instant.
pub(crate) const START: &str = "0001-01-01T00:00:00.000000Z";

/// What the resolver's parts share.
pub(crate) struct Shared {
    pub(crate) config: Config,
    /// Where every "now" of the resolver comes from (the system clock unless opened otherwise).
    pub(crate) clock: Arc<dyn Clock + Send + Sync>,
    /// This machine's key (replaced by a rotation).
    pub(crate) machine: RwLock<Arc<MachineKey>>,
    pub(crate) store: Arc<dyn Store + Send + Sync>,
    pub(crate) client: Client,
    pub(crate) index: Index,
    pub(crate) gate: LicenceGate,
    /// The licence and signer of the input receipts the gate has read, by receipt hash.
    pub(crate) terms: ReceiptTerms,
    /// The licences this machine accepted (`licences.json`, L4).
    pub(crate) acceptance: Acceptance,
    pub(crate) offline: AtomicBool,
    /// The files hosts read so far (9.10), by host.
    pub(crate) files: RwLock<BTreeMap<String, Arc<crate::files_read::FilesHost>>>,
    /// The files-host names whose binding this process has read (the answer of `import_name`: whether the host binds the
    /// name): a name's bindings file is read at most once per process, until `refresh` reads it again.
    pub(crate) refreshed: std::sync::Mutex<BTreeMap<String, bool>>,
    /// The bindings files of files-host names read in this process, by name (`None`: no such file): a bindings file is
    /// requested once per process, until `refresh` clears this.
    pub(crate) bindings_read: std::sync::Mutex<BTreeMap<String, Option<Vec<crate::files::Binding>>>>,
    /// The other hosts' classes whose checks were asked for (16.10): a class is asked for again after a minute, and after
    /// `refresh`.
    pub(crate) classes: datumesh_http::checks::ClassesThere,
    /// What there is to say beside the next answer that a person reads ([`Resolver::take_notes`](crate::Resolver)).
    pub(crate) notes: std::sync::Mutex<Vec<String>>,
}

/// The host of a function name or a URI rest.
pub(crate) fn host_of(name: &str) -> &str {
    name.split(['/', '?', '(', '@']).next().unwrap_or(name)
}

/// The function name of a request (a call or a URI rest): before `(`, `@` or `?`.
pub(crate) fn name_of(rest: &str) -> &str {
    let end = rest.find(['(', '@', '?']).unwrap_or(rest.len());
    rest[..end].trim()
}

pub(crate) fn store_err(e: impl std::fmt::Display) -> ClientError {
    ClientError { code: ErrorCode::InputUnavailable, detail: format!("store: {e}") }
}

/// The failure of a fetch that reached no answer (the network's, not another mesh's), named
/// as `E_FOREIGN_UNAVAILABLE`'s detail: `dns`, `tls`, `timeout`, `refused` or `network`.
/// `None` for an answer that came back (a status, a check that failed).
/// A client error of `code` with `detail`.
fn ce(code: ErrorCode, detail: impl Into<String>) -> ClientError {
    ClientError { code, detail: detail.into() }
}

/// The `pending` envelope of a `202` answer, if it is one.
fn pending_of(f: &Fetched) -> Option<datumesh_core::Pending> {
    if f.status != 202 {
        return None;
    }
    f.answer.pending.clone()
}

/// Whether a body is the mesh's `E_JOB_UNKNOWN` error envelope (a job it no longer holds).
fn is_job_unknown_body(body: &[u8]) -> bool {
    json::parse(body).ok().and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
        == Some(ErrorCode::JobUnknown.as_str().to_string())
}

/// Whether an answer is the mesh's `E_JOB_UNKNOWN` (a job it no longer holds).
fn is_job_unknown(f: &Fetched) -> bool {
    f.status == 400 && is_job_unknown_body(&f.body)
}

/// The test-only patience setting (datumesh-local 0.5.7): a number of milliseconds, read when a read starts. Unset, or
/// not a whole number, the patience is 60 s. Only the test suite sets it.
pub(crate) const PATIENCE_VAR: &str = "DATUMESH_TEST_RATE_PATIENCE_MS";

/// The code of a read refused for its rate limit (datumesh-local 0.5.7). Not a core error code: it is the local
/// resolver's own, as `E_FORMULA_ABSENT` is.
pub(crate) const RATE_LIMITED: &str = "E_RATE_LIMITED";

/// The marker of a refused read's detail: `<host> refused the read: rate limited (retry after N s)`.
const REFUSED: &str = " refused the read: rate limited (retry after ";

/// The patience of a read: 60 s, or [`PATIENCE_VAR`] when it is set to a whole number of milliseconds.
pub(crate) fn patience() -> Duration {
    std::env::var(PATIENCE_VAR)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(Duration::from_secs(60), Duration::from_millis)
}

/// One attempt at a read: its answer, or the mesh's rate limit with its `Retry-After` (when it gave one).
pub(crate) enum Attempt<T> {
    Answered(T),
    Limited(Option<u64>),
}

/// The one helper every read goes through (datumesh-local 0.5.7): a rate-limited attempt is waited out, each wait being
/// its `Retry-After` clamped to 1..60 s (the backoff, 1 s doubling to 60 s, when there is none), until [`patience`] has
/// passed since the first attempt. Then the read is refused: a [`ClientError`] whose detail is [`is_rate_limited`].
pub(crate) fn patient_read<T>(
    host: &str,
    attempt: impl Fn() -> Result<Attempt<T>, ClientError>,
) -> Result<T, ClientError> {
    let start = Instant::now();
    let patience = patience();
    let mut backoff = 1u64;
    loop {
        let after = match attempt()? {
            Attempt::Answered(v) => return Ok(v),
            Attempt::Limited(after) => after.unwrap_or(backoff).clamp(1, 60),
        };
        backoff = (backoff * 2).min(60);
        let elapsed = start.elapsed();
        if elapsed >= patience {
            return Err(ClientError {
                code: ErrorCode::InputUnavailable,
                detail: format!("{host}{REFUSED}{after} s)"),
            });
        }
        std::thread::sleep(Duration::from_secs(after).min(patience - elapsed));
    }
}

/// A range read's GET (`/x/interval`, datumesh-local 0.5.7), waited out on 429 (see [`patient_read`]): the status and
/// body, or the network's failure inside (`Ok(Err(_))`); `Err` is a refused read.
pub(crate) fn range_get(
    host: &str,
    url: &str,
    timeout: Duration,
) -> Result<Result<(u16, Vec<u8>), String>, ClientError> {
    patient_read(host, || match crate::net::get_retry(url, timeout) {
        Err(why) => Ok(Attempt::Answered(Err(why))),
        Ok((429, _, after)) => Ok(Attempt::Limited(after)),
        Ok((status, body, _)) => Ok(Attempt::Answered(Ok((status, body)))),
    })
}

/// Whether `e` is a read refused for its rate limit (see [`patient_read`]).
pub(crate) fn is_rate_limited(e: &ClientError) -> bool {
    refused_detail(&e.detail)
}

/// Whether a detail (an error's or a reply's) says a read was refused for its rate limit.
pub(crate) fn refused_detail(detail: &str) -> bool {
    detail.contains(REFUSED)
}

/// The code of a failed read: [`RATE_LIMITED`] for a refused one, else the client's.
pub(crate) fn code_name(e: &ClientError) -> &'static str {
    if is_rate_limited(e) {
        RATE_LIMITED
    } else {
        e.code.as_str()
    }
}

/// Whether the host's bindings resource answered `404`: it has no such name, which is its answer and no failure.
pub(crate) fn no_such_binding(e: &ClientError) -> bool {
    e.code == ErrorCode::InputUnavailable && e.detail.contains("?name=") && e.detail.ends_with(": status 404")
}

/// Records a failed read of the evaluation in progress.
fn note_remote(c: &mut Ctx, e: &ClientError) {
    if is_rate_limited(e) {
        c.rate_limited.get_or_insert(e.detail.clone());
    }
    c.remote.get_or_insert(e.clone());
}

pub(crate) fn network_failure(e: &ClientError) -> Option<String> {
    // A refused read is not a network failure (it reached the mesh, which refused it).
    if is_rate_limited(e) {
        return None;
    }
    // The client's own (typed) classification, where it gives one (http 0.2.1: the
    // publisher's key document): its detail starts with the kind. Its catch-all `network` is
    // refined by the text where that names the failure: http 0.2.2 calls the Windows
    // resolver's error (os error 11001-11004) `network`.
    if let Some(kind) = e.foreign_detail() {
        if kind == datumesh_core::ForeignDetail::Network {
            let why = e.detail.split_once(": ").map(|(_, w)| w).unwrap_or("");
            if let Some(better) = transport_kind(why).filter(|k| *k != kind) {
                return Some(format!("{}: {why}", better.as_str()));
            }
        }
        return Some(e.detail.clone());
    }
    if e.code != ErrorCode::InputUnavailable && e.code != ErrorCode::KeyUnavailable && e.code != ErrorCode::MeshDoc {
        return None;
    }
    // A file the host lists that it does not give: the host was reached (its documents were read), so the failure is
    // the host's files, `E_FILES_DOC`, not an unreachable host.
    if e.detail.starts_with("E_FILES_DOC") {
        return None;
    }
    let d = e.detail.to_ascii_lowercase();
    if d.contains("is not an allowed host") {
        return Some(format!("not allowed: {}", e.detail));
    }
    if d.contains(": status ") || d.contains("store:") || d.starts_with("store") {
        return None;
    }
    let kind = transport_kind(&e.detail)?.as_str();
    Some(format!("{kind}: {}", e.detail))
}

/// The failure of a fetch that reached no answer, from the client's error text
/// (`<url>: <ureq error>`; the URL does not count): `None` when an answer came back.
///
/// datumesh-http's client hands ureq's error over as text, so this reads the text: ureq's
/// own variants (`host not found`, `timeout: ...`, `rustls: ...`, `connection failed`) and
/// the standard library's I/O errors as each platform words them, with the Windows Sockets
/// codes (11001-11004 for the resolver, 10060 a timeout, 10061 refused).
pub(crate) fn transport_kind(detail: &str) -> Option<ForeignDetail> {
    let err = if detail.starts_with("http://") || detail.starts_with("https://") {
        detail.split_once(": ").map(|(_, e)| e).unwrap_or("")
    } else {
        detail
    };
    let d = err.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| d.contains(w));
    if has(&["status ", "store:", "history", "does not extend"]) || d.starts_with("store") {
        return None;
    }
    let kind = if has(&[
        "host not found",
        "failed to lookup address",
        "name or service not known",
        "name resolution",
        "nodename nor servname",
        "no address associated",
        "no such host",
        "hostname resolution",
        "no data of the requested type",
        "database lookup",
        "os error 11001",
        "os error 11002",
        "os error 11003",
        "os error 11004",
        "dns",
    ]) {
        ForeignDetail::Dns
    } else if has(&["rustls", "tls", "certificate"]) {
        ForeignDetail::Tls
    } else if has(&["timeout", "timed out", "did not properly respond", "os error 10060"]) {
        ForeignDetail::Timeout
    } else if has(&["refused", "os error 10061"]) {
        ForeignDetail::Refused
    } else if has(&["io:", "connection", "network", "unreachable", "reset", "forcibly closed"]) {
        ForeignDetail::Network
    } else {
        return None;
    };
    Some(kind)
}

/// What happened during one request's evaluation (per thread: the mesh evaluates a request
/// on the thread that asks).
#[derive(Default, Debug)]
pub(crate) struct Ctx {
    /// The gate forwards the request (a declared restricted input): why.
    pub(crate) refused: Option<String>,
    /// The gate refuses the request (`unlicensed` here): why.
    pub(crate) unlicensed: Option<String>,
    /// A foreign input could not be fetched: why.
    pub(crate) unavailable: Option<String>,
    /// Another mesh answered a fetch with a failure.
    pub(crate) remote: Option<ClientError>,
    /// A read of the evaluation was refused for its rate limit ([`is_rate_limited`]): the detail. Such a read is
    /// never an absent cell (datumesh-local 0.5.7).
    pub(crate) rate_limited: Option<String>,
    /// Cells whose versions were imported.
    pub(crate) added: Vec<String>,
    /// The restricted licences of the inputs the evaluation read (L4: the engine's acceptance rule
    /// needs every one of them accepted).
    pub(crate) restricted: Vec<String>,
    /// Members of foreign slices fetched for this evaluation and not yet kept (datumesh-local 0.5.2,
    /// item 12): read from memory by the run that fetched them, kept before the evaluation runs for good.
    pub(crate) pending: Vec<PendingSlice>,
    /// The members fetched for slices so far in this evaluation, summed (the bound's count).
    pub(crate) count: u64,
    /// The slices kept already by this evaluation (their keys): read from the store.
    pub(crate) satisfied: Vec<String>,
    /// A slice the run reads and has not fetched: the run stops, and this is fetched before it runs again.
    pub(crate) needed: Option<Need>,
    /// The run read a pending slice from memory: its answer is not kept (see [`Gated::evaluate`]).
    pub(crate) served: bool,
    /// What a Python function's evaluation says about its answer: the fault's or the failure's detail (the engine's
    /// answer carries only the code).
    pub(crate) py_detail: Option<String>,
    /// The last evaluation reached the limit of what one question may do, its fuel: the limit ([`over_the_limit`]).
    pub(crate) limit: Option<u64>,
    /// What the gate let this evaluation compute over, by function: the terms (licence and signer) of its inputs, each
    /// decided once. A refusal ends the evaluation and is not held, and nothing here outlives the evaluation: a changed
    /// acceptance or declaration is judged by the next one.
    pub(crate) gated: HashMap<String, HashSet<Arc<Terms>>>,
}

/// A listed name's refusal (spec-0.7.1 S3): the mesh that lists it (as its describe names it) and the detail a client
/// gives: the host is not allowed, and the command that allows it.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    pub(crate) mesh: String,
    pub(crate) detail: String,
}

/// Whether `mesh` is `https://<host>` (D126), or the origin the peer map gives `host` (the loopback of a test or a
/// local mesh): the only meshes a listed name may name.
pub(crate) fn names_host(mesh: &str, host: &str, peers: &BTreeMap<String, String>) -> bool {
    mesh == format!("https://{host}") || peers.get(host).is_some_and(|origin| origin == mesh)
}

/// A foreign slice a run reads and has not fetched (item 12).
#[derive(Debug, Clone)]
pub(crate) struct Need {
    /// The function (full name).
    pub(crate) fn_name: String,
    /// The read's pattern.
    pub(crate) pattern: SlicePattern,
    /// The read's key (the range's ends for a range, else the whole slice's rest).
    pub(crate) key: String,
    /// The whole slice's rest.
    pub(crate) whole: String,
    /// Fetched as a range (`/x/interval`) rather than the whole slice's pages.
    pub(crate) interval: bool,
}

/// Why an evaluation with slices stops short of an answer (item 12).
#[derive(Debug)]
pub(crate) enum Stop {
    /// The bound: why (`E_SLICE_FETCH_LIMIT`).
    Limit(String),
    /// No answer from the network: why.
    Unavailable(String),
    /// Another mesh's answer failed, or failed its check, or the store refused a kept member.
    Remote(ClientError),
}

impl Stop {
    /// The reply an endpoint or the tool gives for this stop: the limit's refusal (`E_SLICE_FETCH_LIMIT`, 422),
    /// the network's (`E_FOREIGN_UNAVAILABLE`), or another mesh's failure with its code.
    pub(crate) fn into_reply(self) -> crate::resolver::Reply {
        match self {
            Stop::Limit(why) => {
                let mut r = crate::resolver::Reply::new(
                    422,
                    br#"{"error":"E_SLICE_FETCH_LIMIT","outcome":"error"}"#.to_vec(),
                    crate::resolver::Source::Local,
                );
                r.detail = Some(why);
                r
            }
            Stop::Unavailable(why) => crate::resolver::Reply::unavailable(why),
            Stop::Remote(e) => crate::resolver::Reply::client_failure(&e),
        }
    }

    /// The error a tool or the CLI reports for this stop.
    pub(crate) fn into_error(self) -> crate::Error {
        match self {
            Stop::Limit(why) => crate::Error::Client { code: "E_SLICE_FETCH_LIMIT".into(), detail: why },
            Stop::Unavailable(why) => crate::Error::ForeignUnavailable(why),
            Stop::Remote(e) => crate::Error::Client { code: code_name(&e).to_string(), detail: e.detail },
        }
    }
}

/// The members one read of a foreign slice fetched, not yet kept.
#[derive(Debug)]
pub(crate) struct PendingSlice {
    /// The fetch's key: the slice's rest as it was asked (`name(*)` for a whole slice).
    pub(crate) key: String,
    /// The publisher's host.
    pub(crate) host: String,
    /// The function (full name).
    pub(crate) fn_name: String,
    /// Kept as a prefetched slice (`hold_slice`) when the whole slice was fetched.
    pub(crate) whole: Option<String>,
    /// The members, each verified.
    pub(crate) members: Vec<Receipt>,
}

/// The meshes of which this process said that their what-ifs follow an older rule: one for all its resolvers.
static OLDER_RULE: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
    /// The instant the evaluation in progress reads at (the request's as-of), if it has one.
    static EVAL_AT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The cells that the scenario in progress changes, by cell id.
    static CHANGED: RefCell<Option<Arc<HashSet<String>>>> = const { RefCell::new(None) };
    /// The function a receipt was last checked against (`Shared::check_value`), by its hash: a slice's are all one's.
    static RETURNS: RefCell<Option<(String, std::rc::Rc<datumesh_core::FunctionDescriptor>)>> = const { RefCell::new(None) };
}

/// Runs `f` with `at` as the instant its input fetches read at: a request's as-of is the instant of every input it reads
/// (5.5, 15.9), so an input is held, and fetched, as of it.
pub(crate) fn with_eval_at<T>(at: Option<String>, f: impl FnOnce() -> T) -> T {
    let saved = EVAL_AT.with(|c| c.replace(at));
    let out = f();
    EVAL_AT.with(|c| *c.borrow_mut() = saved);
    out
}

/// Runs `f`, a scenario that changes the cells `ids`: what another mesh has recorded for them is not asked.
pub(crate) fn with_changed<T>(ids: Arc<HashSet<String>>, f: impl FnOnce() -> T) -> T {
    let saved = CHANGED.with(|c| c.replace(Some(ids)));
    let out = f();
    CHANGED.with(|c| *c.borrow_mut() = saved);
    out
}

/// Whether the scenario in progress, if there is one, changes the cell `id`.
fn is_changed(id: &str) -> bool {
    CHANGED.with(|c| c.borrow().as_ref().is_some_and(|ids| ids.contains(id)))
}

/// The instant the evaluation in progress reads at, if it has one.
fn eval_at() -> Option<String> {
    EVAL_AT.with(|c| c.borrow().clone())
}

/// Runs `f` with a fresh context, returning what it noted.
pub(crate) fn with_ctx<T>(f: impl FnOnce() -> T) -> (T, Ctx) {
    with_ctx_from(Ctx::default(), f)
}

/// Runs `f` with the context `init`, returning what it noted.
fn with_ctx_from<T>(init: Ctx, f: impl FnOnce() -> T) -> (T, Ctx) {
    let saved = CTX.with(|c| c.borrow_mut().replace(init));
    let out = f();
    let ctx = CTX.with(|c| std::mem::replace(&mut *c.borrow_mut(), saved)).unwrap_or_default();
    (out, ctx)
}

pub(crate) fn note(f: impl FnOnce(&mut Ctx)) {
    CTX.with(|c| {
        if let Some(ctx) = c.borrow_mut().as_mut() {
            f(ctx)
        }
    })
}

/// What the evaluation in progress says, when one is in progress.
fn noted<T>(f: impl FnOnce(&Ctx) -> T) -> Option<T> {
    CTX.with(|c| c.borrow().as_ref().map(f))
}

/// The rest (without `cell://`) of a cell's URI, no pin, no asof.
pub(crate) fn cell_rest(cell: &Cell) -> String {
    let r = Reference::new(cell.ns.clone(), cell.fn_name.clone(), cell.args.clone());
    datumesh_core::format_reference(&r)["cell://".len()..].to_string()
}

impl Shared {
    pub(crate) fn now(&self) -> String {
        self.clock.now()
    }

    /// Says once in this process that the what-ifs of `host` follow the rule of before `whatif: every_list` (9.6).
    pub(crate) fn tell_older_rule(&self, host: &str) {
        if OLDER_RULE.lock().unwrap_or_else(|p| p.into_inner()).insert(host.to_string()) {
            self.notes.lock().unwrap_or_else(|p| p.into_inner()).push(format!(
                "{host} follows an older rule for what-ifs: a changed row may be missing from some of its totals."
            ));
        }
    }

    /// Whether the latest version of a cell is held and is the latest read: a stored latest that came from a read as of
    /// an instant is not (see `Index::mark_as_of`).
    pub(crate) fn latest_is_held(&self, cell_id: &str) -> Result<bool, String> {
        let held = self.store.latest(cell_id).map_err(|e| format!("store: {e}"))?.is_some();
        let marked = self.index.as_of_only(cell_id).map_err(|e| e.to_string())?;
        Ok(held && !marked)
    }

    /// This machine's current key.
    pub(crate) fn key(&self) -> Arc<MachineKey> {
        self.machine.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Whether fetching from `host` is allowed now: `Err` names why not.
    pub(crate) fn may_fetch(&self, host: &str) -> Result<(), String> {
        if self.offline.load(Ordering::Acquire) {
            return Err("offline: the resolver is offline".into());
        }
        if !self.client.allowed(host) {
            return Err(format!("not allowed: {host} is not in the allowlist"));
        }
        Ok(())
    }

    /// Whether the name is listed by the allowed forward mesh from another mesh (spec-0.7.1 S3), for a host that may not
    /// be fetched from. The forward mesh is asked for the name's description (its `listed` and `mesh`); the host is
    /// never asked. `None` when the forward mesh is not configured, not allowed, offline, or does not list the name, or
    /// names a `mesh` that is not the name's host's origin (D126) or the peer map's origin for it.
    pub(crate) fn listed_elsewhere(&self, name: &str) -> Option<Listed> {
        let host = host_of(name);
        let forward = self.config.forward_mesh.clone()?;
        self.may_fetch(&forward).ok()?;
        let doc = self.client.resolve(&forward).ok()?;
        let enc = pct(name);
        let url = doc.url("describe", &[("id", enc.as_str())])?;
        let (status, body) = self.client.get(&url, 16 << 20).ok()?;
        if status != 200 {
            return None;
        }
        let v = json::parse(&body).ok()?;
        if v.get("listed") != Some(&Value::Bool(true)) {
            return None;
        }
        let mesh = v.get("mesh").and_then(Value::as_str)?;
        if !names_host(mesh, host, &self.config.peers) {
            return None;
        }
        Some(Listed {
            mesh: mesh.to_string(),
            detail: format!(
                "not allowed: {host} is not in the allowlist; run `datumesh allow add {host}` to read it from {mesh}"
            ),
        })
    }

    /// Runs a fetch from `host` (an `Err` detail `status 429` is its rate limit), waiting it out (see [`patient_read`]).
    pub(crate) fn patient<T>(&self, host: &str, f: impl Fn() -> Result<T, ClientError>) -> Result<T, ClientError> {
        patient_read(host, || match f() {
            Ok(v) => Ok(Attempt::Answered(v)),
            Err(e) if e.detail.contains("status 429") => Ok(Attempt::Limited(None)),
            Err(e) => Err(e),
        })
    }

    /// A cell's envelope from `host`, waiting out its rate limit (see [`patient_read`]).
    fn send_cell(&self, host: &str, reference: &Reference) -> Result<Fetched, ClientError> {
        if let Some(files) = self.files_host(host).map_err(crate::files_read::client_err)? {
            return self.files_cell(&files, reference);
        }
        patient_read(host, || {
            let f = self.client.reference(host, reference)?;
            Ok(if f.status == 429 { Attempt::Limited(f.answer.retry_after_seconds) } else { Attempt::Answered(f) })
        })
    }

    /// A cell's envelope from `host`, following its job (CONTRACT-patch-0.6.1 4c).
    pub(crate) fn fetch_cell(&self, host: &str, reference: &Reference) -> Result<Fetched, ClientError> {
        self.follow_job(host, || self.send_cell(host, reference))
    }

    /// The one poll-following helper of `/cell` requests (4c). `send` makes the request. On a `202` with `poll`,
    /// the job's URL is polled, waiting the answer's estimate clamped to 1..10 s before each poll, until the job
    /// answers something else. The original request is not sent again while the job is known; when the mesh no
    /// longer knows the job (`E_JOB_UNKNOWN`, a restart), it is sent once more, and a second `E_JOB_UNKNOWN` ends
    /// the wait with that answer. At the configured `timeout` (counted from the first request) the last `202` is
    /// returned as it came.
    pub(crate) fn follow_job(
        &self,
        host: &str,
        send: impl Fn() -> Result<Fetched, ClientError>,
    ) -> Result<Fetched, ClientError> {
        let deadline = Instant::now() + self.config.timeout;
        let mut resent = false;
        let mut f = send()?;
        loop {
            let Some(mut pending) = pending_of(&f) else { return Ok(f) };
            let request = pending.request.clone();
            let mut last = f;
            let unknown = loop {
                let now = Instant::now();
                if now >= deadline {
                    return Ok(last);
                }
                let wait = Duration::from_secs(pending.estimate_seconds.clamp(1, 10)).min(deadline - now);
                std::thread::sleep(wait);
                if Instant::now() >= deadline {
                    return Ok(last);
                }
                let g = self.poll_job(host, &pending.poll, &request)?;
                if let Some(next) = pending_of(&g) {
                    pending = next;
                    last = g;
                    continue;
                }
                if is_job_unknown(&g) {
                    break g;
                }
                return Ok(g);
            };
            if resent {
                return Ok(unknown);
            }
            resent = true;
            f = send()?;
        }
    }

    /// A poll of a job's URL (through the client's peers, as any URL of `host`), its answer checked against the
    /// request the job answers.
    fn poll_job(&self, host: &str, url: &str, request: &Request) -> Result<Fetched, ClientError> {
        let (status, body) = self.client.get(url, 16 << 20).map_err(|m| ce(ErrorCode::InputUnavailable, m))?;
        let req = request.clone().with_mesh(host).map_err(|e| ce(ErrorCode::Envelope, format!("{e:?}")))?;
        // The mesh's `E_JOB_UNKNOWN` is a bad request with no receipt to check: it is its own answer.
        if status == 400 && is_job_unknown_body(&body) {
            let answer =
                datumesh_core::Answer::bad_request(ErrorCode::JobUnknown).map_err(|e| ce(e.code(), e.to_string()))?;
            return Ok(Fetched { status, body, answer });
        }
        let check = |b: &[u8]| datumesh_core::check_answer(status, b, &self.client.keys_for_body(b), &req);
        let answer = match check(&body) {
            Err(e) if matches!(e.code(), ErrorCode::KeyUnknown | ErrorCode::KeyNotValid) => {
                let _ = self.client.key_document(host, true);
                check(&body)
            }
            r => r,
        }
        .map_err(|e| ce(e.code(), e.to_string()))?;
        Ok(Fetched { status, body, answer })
    }

    /// Puts `host`'s key document (as the client fetched it from `host`) in the store unless
    /// the store's is the same. Never for an unrooted host.
    pub(crate) fn ensure_namespace(&self, host: &str) -> Result<(), ClientError> {
        if is_unrooted(host) {
            return Ok(());
        }
        let stored = self.store.namespace(host).map_err(store_err)?;
        if stored.is_some() && self.client.key_document_bytes(host).is_none() {
            // Held, and not fetched in this process: no request for it.
            return Ok(());
        }
        self.patient(host, || self.client.key_document(host, false))?;
        let bytes = self
            .client
            .key_document_bytes(host)
            .ok_or_else(|| ClientError { code: ErrorCode::KeyUnavailable, detail: host.to_string() })?;
        if stored.as_ref().map(|n| n.keydoc.as_slice()) != Some(bytes.as_slice()) {
            self.store.put_namespace(host, &bytes, &self.now()).map_err(store_err)?;
        }
        Ok(())
    }

    /// The key document of a function's publisher (the host of its namespace), fetched
    /// through the client and put in the store when it differs: its declarations (SPEC 9.2,
    /// 8.5) are what the engine's licence inheritance reads (as http's
    /// `Foreign::ensure_publisher`). On explicit fetches only: a name's import (get, prefetch,
    /// refresh) and a forward.
    pub(crate) fn ensure_publisher(&self, host: &str) -> Result<(), ClientError> {
        if is_unrooted(host) {
            return Ok(());
        }
        self.patient(host, || self.client.publisher_key_document(host))?;
        let bytes = self
            .client
            .key_document_bytes(host)
            .ok_or_else(|| ClientError { code: ErrorCode::KeyUnavailable, detail: host.to_string() })?;
        let stored = self.store.namespace(host).map_err(store_err)?;
        if stored.as_ref().map(|n| n.keydoc.as_slice()) != Some(bytes.as_slice()) {
            self.store.put_namespace(host, &bytes, &self.now()).map_err(store_err)?;
        }
        Ok(())
    }

    /// A descriptor by hash from `host`, into the store.
    pub(crate) fn import_descriptor(&self, host: &str, fn_hash: &str) -> Result<(), ClientError> {
        if self.store.descriptor(fn_hash).is_some() {
            return Ok(());
        }
        if let Some(files) = self.files_host(host).map_err(crate::files_read::client_err)? {
            return self.files_import_descriptor(&files, fn_hash);
        }
        // The client checks the hash (datumesh-http 0.7.1: on the JCS form for a Python function's descriptor, which a
        // build without the `python` feature does not parse); the store keeps such a one by that hash (store 0.8.2).
        let d = self.patient(host, || self.client.descriptor(host, fn_hash))?;
        if crate::files_read::unparsed_python_hash(&d).is_some() {
            self.store.put_descriptor_hashed(&d, fn_hash).map_err(store_err)?;
        } else {
            self.store.put_descriptor(&d).map_err(store_err)?;
        }
        Ok(())
    }

    /// Brings a foreign name's binding up to date from its host: the binding answering now,
    /// with its descriptor; bound in the store from the host's `since` unless already. `Ok(false)`
    /// when the host binds nothing to the name.
    pub(crate) fn import_name(&self, name: &str) -> Result<bool, ClientError> {
        let host = host_of(name).to_string();
        if let Some(files) = self.files_host(&host).map_err(crate::files_read::client_err)? {
            // The binding of a files-host name is read at most once per process (`refresh` reads it again).
            let seen = self.refreshed.lock().unwrap_or_else(|p| p.into_inner()).get(name).copied();
            if let Some(bound) = seen {
                return Ok(bound);
            }
            let bound = self.files_import_name(&files, name)?;
            self.refreshed.lock().unwrap_or_else(|p| p.into_inner()).insert(name.to_string(), bound);
            return Ok(bound);
        }
        let Some(b) = self.patient(&host, || self.client.binding(&host, name, None))? else {
            return Ok(false);
        };
        self.ensure_publisher(&host)?;
        self.import_descriptor(&host, &b.fn_hash)?;
        let local = self.store.resolve_binding(name, END).map_err(store_err)?;
        match local {
            Some(l) if l.fn_hash == b.fn_hash => {}
            Some(l) if l.tx.as_str() >= b.since.as_str() => {
                return Err(ClientError {
                    code: ErrorCode::InputUnavailable,
                    detail: format!("{name}: the host's binding (since {}) does not extend the one held", b.since),
                });
            }
            _ => self.store.bind_name(name, &b.fn_hash, &b.since).map_err(store_err)?,
        }
        self.index.hold_name(name, &host, &self.now()).map_err(store_err)?;
        Ok(true)
    }

    /// Imports a fetched receipt: its signer's key document, the receipt (verified again by
    /// the store) and, for a stored cell, the version (unless one at or after its `tx` is
    /// held). `Ok(true)` when a version was added.
    /// Stores a withdrawal (SPEC 8.1, store 0.6.0) as the version of its cell at its `tx`, with its cell held, as a
    /// receipt is: a cell withdrawn as of an instant has no value there, and its history stays (CONTRACT-round-0.7 R1).
    pub(crate) fn import_withdrawal(&self, w: &Withdrawal) -> Result<(), ClientError> {
        let cell = w.cell();
        let host = w.signer_host().to_string();
        self.ensure_namespace(&host)?;
        let id = cell.id();
        self.store_version(&id, w.tx(), w.canonical())?;
        let held = HeldCell { cell_id: id, host: host_of(&cell.ns).to_string(), rest: cell_rest(cell), slice: None };
        self.index.hold_cell(&held, &self.now()).map_err(store_err)?;
        Ok(())
    }

    /// Puts the bytes of a receipt or a withdrawal as the version of cell `id` at `tx`, unless that version is held.
    /// Unlike `import_receipt`, an older version is kept too (a read as of an earlier instant needs it).
    pub(crate) fn store_version(&self, id: &str, tx: &str, bytes: &[u8]) -> Result<(), ClientError> {
        let held = self.store.version_asof(id, tx).map_err(store_err)?;
        if held.is_some_and(|v| v.tx == tx) {
            return Ok(());
        }
        let h = self.store.put_receipt(bytes).map_err(store_err)?;
        self.store.put_version(id, tx, &h).map_err(store_err)
    }

    /// A value is of its function's type (8.1): a receipt another host serves or a bundle carries is held to its
    /// function's descriptor before it is stored, and refused with the code and the cell. One whose descriptor is not held
    /// here cannot be checked, and is not read by an evaluation, which needs the descriptor too.
    pub(crate) fn check_value(&self, r: &Receipt) -> Result<(), ClientError> {
        let hash = &r.cell().fn_hash;
        let held = RETURNS.with(|c| c.borrow().as_ref().filter(|(h, _)| h == hash).map(|(_, d)| d.clone()));
        let d = match held {
            Some(d) => d,
            None => {
                let Some(bytes) = self.store.descriptor(hash) else { return Ok(()) };
                let d =
                    parse_signature_of(&bytes).map_err(|e| ClientError { code: e.code(), detail: e.to_string() })?;
                let d = std::rc::Rc::new(d);
                RETURNS.with(|c| *c.borrow_mut() = Some((hash.clone(), d.clone())));
                d
            }
        };
        // The rule is for recorded values: a computed one is its evaluation's, typed there.
        if d.lang != "stored" {
            return Ok(());
        }
        datumesh_core::check_return_value(&d, r.value()).map_err(|e| ClientError {
            code: e.code(),
            detail: format!("{}: {}", crate::resolver::call_form(r.cell()), e.detail()),
        })
    }

    pub(crate) fn import_receipt(&self, r: &Receipt, stored: bool, slice: Option<&str>) -> Result<bool, ClientError> {
        self.check_value(r)?;
        let bytes = datumesh_http::publish::receipt_json(r);
        self.ensure_namespace(r.signer_host())?;
        let h = self.store.put_receipt(&bytes).map_err(store_err)?;
        if !stored {
            return Ok(false);
        }
        let cell = r.cell();
        let id = cell.id();
        let added = match self.store.latest(&id).map_err(store_err)? {
            Some(l) if l.tx.as_str() >= r.tx() => false,
            _ => {
                self.store.put_version(&id, r.tx(), &h).map_err(store_err)?;
                true
            }
        };
        let held = HeldCell {
            cell_id: id.clone(),
            host: host_of(&cell.ns).to_string(),
            rest: cell_rest(cell),
            slice: slice.map(str::to_string),
        };
        self.index.hold_cell(&held, &self.now()).map_err(store_err)?;
        if added {
            note(|c| c.added.push(id));
        }
        Ok(added)
    }

    /// The blob a receipt's value names, from `host`, unless held.
    pub(crate) fn import_blob(&self, host: &str, r: &Receipt) -> Result<bool, ClientError> {
        let v = r.value();
        if v.ty() != Type::Blob {
            return Ok(false);
        }
        let lex = v.lexical().to_string();
        let sha = lex.split(':').next().unwrap_or("");
        if self.store.blob(sha).map_err(store_err)?.is_some() {
            return Ok(false);
        }
        let bytes = self.patient(host, || self.client.blob(host, sha))?;
        self.store.put_blob(&bytes).map_err(store_err)?;
        Ok(true)
    }

    /// The gate's decision on an input receipt held in the store.
    fn gate_check(&self, function: &str, read_by: &mut dyn Inputs, receipt_hash: &str) -> Result<(), EvalError> {
        self.gate_check_all(function, read_by, std::iter::once(receipt_hash))
    }

    /// The gate's decision on input receipts held in the store, in order: decided once in an evaluation for each
    /// (function, licence, signer). The licence and signer come from the engine that read the receipt (`read_by`); it is
    /// opened here only to be judged, or when the engine does not say.
    fn gate_check_all<'h>(
        &self,
        function: &str,
        read_by: &mut dyn Inputs,
        receipt_hashes: impl Iterator<Item = &'h str>,
    ) -> Result<(), EvalError> {
        // The terms last let through: a slice's members mostly share them.
        let mut last: Option<Arc<Terms>> = None;
        for hash in receipt_hashes {
            if hash.starts_with("slice:") {
                continue;
            }
            let known = match self.terms.get(hash) {
                Some(t) => Some(t),
                // A receipt the engine cannot give is opened below, as one it was not asked for.
                None => {
                    read_by.receipt_terms(hash).ok().flatten().map(|t| self.terms.put(hash, &t.licence, &t.signer_host))
                }
            };
            if let Some(t) = known {
                if last.as_ref().is_some_and(|l| Arc::ptr_eq(l, &t)) {
                    continue;
                }
                if noted(|c| c.gated.get(function).is_some_and(|g| g.contains(&t))) == Some(true) {
                    last = Some(t);
                    continue;
                }
            }
            let Some(bytes) = self.store.receipt(hash) else { continue };
            let Ok(r) = Receipt::from_json(&bytes) else { continue };
            let t = self.terms.put(hash, r.licence(), r.signer_host());
            // A receipt not seen before, of terms this evaluation has judged already: opened, not judged again.
            if noted(|c| c.gated.get(function).is_some_and(|g| g.contains(&t))) != Some(true) {
                self.gate_receipt(function, &r)?;
                note(|c| {
                    c.gated.entry(function.to_string()).or_default().insert(t.clone());
                });
            }
            last = Some(t);
        }
        Ok(())
    }

    /// Keeps the members an evaluation fetched (datumesh-local 0.5.2, item 12), as a prefetch
    /// holds them: each member's receipt and version, its blob where it has one, and the slice held
    /// when the whole slice was fetched. Returns the cells whose versions were added.
    pub(crate) fn keep_slices(&self, pending: &[PendingSlice]) -> Result<Vec<String>, ClientError> {
        let (out, ctx) = with_ctx(|| -> Result<(), ClientError> {
            for p in pending {
                for r in &p.members {
                    self.import_receipt(r, true, p.whole.as_deref())?;
                    let _ = self.import_blob(&p.host, r);
                }
                if let Some(k) = &p.whole {
                    self.index.hold_slice(k, &p.host, p.members.len(), &self.now()).map_err(store_err)?;
                }
            }
            Ok(())
        });
        out?;
        Ok(ctx.added)
    }

    /// The gate's decision on an input receipt (the receipt itself, held or not yet).
    fn gate_receipt(&self, function: &str, r: &Receipt) -> Result<(), EvalError> {
        let publisher = host_of(function);
        let declarations = self
            .store
            .namespace(publisher)
            .ok()
            .flatten()
            .and_then(|n| datumesh_core::KeyDocument::from_json(publisher, &n.keydoc).ok())
            .and_then(|d| d.declarations);
        let input = format!("the input {}/{} under {}", r.cell().ns, r.cell().fn_name, r.licence());
        // L4: the licences this machine accepted (`licences.json`) decide what the gate's rule refuses.
        let accepted = self.acceptance.engine_set().map_err(|e| unavailable(e.to_string()))?;
        let licence = r.licence();
        if is_restricted(licence) {
            note(|c| {
                if !c.restricted.iter().any(|l| l == licence) {
                    c.restricted.push(licence.to_string());
                }
            });
        }
        let decision = match self.gate.permits(function, licence, r.signer_host(), declarations.as_ref(), &self.now()) {
            // A receipt this machine signed: a restricted licence is computed over only when accepted.
            GateDecision::Compute
                if is_unrooted(r.signer_host()) && is_restricted(licence) && !accepted.contains(licence) =>
            {
                GateDecision::Refuse(LicenceReason::NotDeclared)
            }
            // A restricted licence the publisher does not declare: computed here when accepted.
            GateDecision::Refuse(_) if accepted.contains(licence) => GateDecision::Compute,
            other => other,
        };
        match decision {
            GateDecision::Compute => Ok(()),
            GateDecision::Forward => {
                let why = format!(
                    "{input}, declared for {function} by its publisher: a restricted licence is not signed here"
                );
                note(|c| {
                    c.refused.get_or_insert(why.clone());
                });
                Err(EvalError::InvalidInput(datumesh_core::Error::new(ErrorCode::InputUnavailable, "$", why)))
            }
            GateDecision::Refuse(reason) => {
                let mut why =
                    format!("licence inheritance (SPEC 8.5) refuses {function}: {input}: {}", reason.as_str());
                if is_restricted(licence) && !accepted.contains(licence) {
                    why.push_str("; ");
                    why.push_str(&accept_hint(licence));
                }
                note(|c| {
                    c.unlicensed.get_or_insert(why.clone());
                });
                Err(EvalError::InvalidInput(datumesh_core::Error::new(ErrorCode::InputUnavailable, "$", why)))
            }
        }
    }
}

/// A runtime with the resolver's reads in front of it: foreign stored inputs fetched (when
/// allowed) and imported before they are read, and every input shown to the gate.
pub(crate) struct Gated {
    inner: Arc<dyn Runtime>,
    shared: Arc<Shared>,
}

impl Gated {
    pub(crate) fn new(inner: Arc<dyn Runtime>, shared: Arc<Shared>) -> Gated {
        Gated { inner, shared }
    }
}

/// The words of [`over_the_limit`] when asking again helps; the warm-up asks again while it reads them.
pub(crate) const GOES_ON: &str = "ask the same question again, and it goes on from there";

/// What a question says when it reached the limit of steps, having kept `kept` figures it had finished
/// (`datumesh_engine::kept_at_limit`). Asked again it goes on from those; with none it stops at the same place, so only a
/// part asked first helps.
pub(crate) fn over_the_limit(fuel: u64, kept: Option<u64>) -> String {
    let fuel = thousands(fuel);
    match kept {
        Some(n) if n > 0 => {
            let figures =
                if n == 1 { "The one figure".to_string() } else { format!("The {} figures", thousands(n)) };
            let are = if n == 1 { "is" } else { "are" };
            format!(
                "E_FORMULA_BUDGET: one question may take {fuel} steps, and this one needs more. {figures} it had finished \
                 {are} kept and not counted again: {GOES_ON}."
            )
        }
        Some(_) => format!(
            "E_FORMULA_BUDGET: one question may take {fuel} steps, and this one needs more. It had finished no figure on \
             the way, so asking the same again stops at the same place. Ask it in parts first (a shorter range of dates, \
             fewer rows): what a part works out is kept and not counted again."
        ),
        None => format!(
            "E_FORMULA_BUDGET: one question may take {fuel} steps, and this one needs more. Ask it in parts first (a \
             shorter range of dates, fewer rows): what a part works out is kept and not counted again."
        ),
    }
}

/// What a question as of a named time says when it reached the limit: such a question keeps nothing.
pub(crate) fn past_over_the_limit(fuel: u64) -> String {
    format!(
        "E_FORMULA_BUDGET: one question may take {} steps, and this one needs more. A question with an asof keeps nothing, \
         so asking the same again does the same work: ask for a part of it (a shorter range of dates, fewer rows).",
        thousands(fuel)
    )
}

/// What a figure of a `whatif` says when it reached the limit: a scenario keeps nothing, so no part asked first helps, and each
/// figure of a request has the limit to itself, so fewer of them do not help either.
pub(crate) fn scenario_over_the_limit(fuel: u64) -> String {
    format!(
        "E_FORMULA_BUDGET: one figure may take {} steps, and this one needs more. Ask for a part of it (a shorter range of \
         dates, fewer rows): a what-if keeps nothing, so asking the same again does the same work.",
        thousands(fuel)
    )
}

/// What a `whatif` with `solve` says when the limit ended its search. Its fault is `E_WHATIF_NO_SOLUTION`, as when there is
/// no solution within the bounds (5.9): the words tell the two apart.
pub(crate) fn search_over_the_limit(fuel: u64) -> String {
    format!(
        "E_WHATIF_NO_SOLUTION: the search stopped at the limit of one question, {} steps; there may be a solution. Give \
         bounds closer together, or a target that reads fewer rows.",
        thousands(fuel)
    )
}

/// `10000000` as `10,000,000`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Runtime for Gated {
    fn lang(&self) -> &str {
        self.inner.lang()
    }

    fn evaluate(
        &self,
        descriptor: &FunctionDescriptor,
        cell: &Cell,
        inputs: &mut dyn Inputs,
        budget: &mut Budget,
    ) -> Result<Scalar, EvalError> {
        let function = format!("{}/{}", cell.ns, cell.fn_name);
        let mut through = Through { inner: inputs, shared: &self.shared, function, served: false, said: None };
        let out = self.inner.evaluate(descriptor, cell, &mut through, budget);
        // The engine's own reason: the fuel, and not the work, which is another bound. The request's own cell is evaluated
        // last, so what stands is why the request stopped.
        let stopped = matches!(out, Err(EvalError::BudgetExceeded { .. })) && budget.is_out_of_fuel();
        note(|c| c.limit = stopped.then(|| budget.limit()));
        // An answer that read fetched members from memory is not the engine's to keep: its stored
        // inputs would omit them. The evaluation runs again once they are kept (item 12).
        let (served, said) = (through.served, through.said.take());
        if let Some(said) = said {
            // Another mesh said that a cell read stopped: so has this one, whatever the runtime made of it; but a time after
            // the asof comes before the cells (15.13).
            if !matches!(out, Err(EvalError::Fault(Fault::Future))) {
                // An answer that depends on the asof is not kept for a later one: that mesh is asked again.
                inputs.asof();
                return Err(EvalError::StoppedElsewhere(said));
            }
        }
        match out {
            Ok(_) if served => Err(EvalError::Runtime("read fetched members not yet kept".into())),
            other => other,
        }
    }

    fn asof_dependent(&self, descriptor: &FunctionDescriptor) -> bool {
        self.inner.asof_dependent(descriptor)
    }

    fn stopping(&self, descriptor: &FunctionDescriptor) -> Stopping {
        self.inner.stopping(descriptor)
    }

    fn catches(&self, descriptor: &FunctionDescriptor) -> bool {
        self.inner.catches(descriptor)
    }
}

struct Through<'a> {
    inner: &'a mut dyn Inputs,
    shared: &'a Shared,
    /// The function evaluated (its full name): its publisher's declarations decide.
    function: String,
    /// A read took members from the fetched, not yet kept (item 12).
    served: bool,
    /// What another mesh said of a cell read that stopped there (SPEC 9.6, 15.12).
    said: Option<Stopped>,
}

fn unavailable(why: String) -> EvalError {
    note(|c| {
        c.unavailable.get_or_insert(why.clone());
    });
    EvalError::InvalidInput(datumesh_core::Error::new(ErrorCode::InputUnavailable, "$", why))
}

/// Whether the arguments of a cell take the pattern (every argument of it, by name).
pub(crate) fn matches_pattern(pattern: &SlicePattern, args: &Args) -> bool {
    pattern.iter().all(|(k, p)| match (p, args.get(k)) {
        (Pattern::Open, Some(Arg::Value(_))) => true,
        (Pattern::Value(v), Some(Arg::Value(x))) => v == x,
        (Pattern::Range { lo, hi }, Some(Arg::Value(x))) => {
            scalar_cmp(lo, x) != std::cmp::Ordering::Greater && scalar_cmp(x, hi) != std::cmp::Ordering::Greater
        }
        _ => false,
    })
}

/// The `keep` test of a files host's members file for a slice: whether a member's arguments (as the members file
/// gives them) take the pattern, so only the slice's members are fetched.
pub(crate) fn slice_keep<'a>(
    name: &'a str,
    fn_hash: &'a str,
    pattern: &'a SlicePattern,
) -> impl Fn(&datumesh_core::json::Value) -> bool + 'a {
    use datumesh_core::json::Value as J;
    let (ns, fn_name) = name.rsplit_once('/').unwrap_or(("", name));
    move |args: &J| {
        let cell = J::Object(vec![
            ("args".into(), args.clone()),
            ("fn".into(), J::String(fn_name.to_string())),
            ("fn_hash".into(), J::String(fn_hash.to_string())),
            ("ns".into(), J::String(ns.to_string())),
        ]);
        datumesh_core::Cell::from_value(&cell).is_ok_and(|c| matches_pattern(pattern, &c.args))
    }
}

/// The order of two scalars of one type: numbers by value, the rest by their lexical form (dates
/// and instants sort as they read).
fn scalar_cmp(a: &Scalar, b: &Scalar) -> std::cmp::Ordering {
    match (a, b) {
        (Scalar::Number(x), Scalar::Number(y)) => match (x.parse::<f64>(), y.parse::<f64>()) {
            (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
            _ => x.cmp(y),
        },
        _ => a.cmp(b),
    }
}

/// The members' arguments in key order (their values in the order of their names).
fn cmp_args(a: &Args, b: &Args) -> std::cmp::Ordering {
    for ((_, x), (_, y)) in a.iter().zip(b.iter()) {
        let o = match (x, y) {
            (Arg::Value(x), Arg::Value(y)) => scalar_cmp(x, y),
            _ => x.cmp(y),
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

/// A slice's rest as its fetch names it: the canonical URI form without `cell://` (core's
/// `format_uri`, as prefetch holds it), each open argument `*` (a range's too: production has no
/// URI for a ranged slice).
fn slice_rest(fn_name: &str, pattern: &SlicePattern) -> String {
    let (ns, f) = fn_name.rsplit_once('/').unwrap_or(("", fn_name));
    let args: Args = pattern
        .iter()
        .map(|(k, p)| {
            let a = match p {
                Pattern::Value(v) => Arg::Value(v.clone()),
                _ => Arg::Slice,
            };
            (k.clone(), a)
        })
        .collect();
    let uri = datumesh_core::format_uri(&datumesh_core::CellRef {
        ns: ns.to_string(),
        fn_name: f.to_string(),
        args,
        asof: None,
    });
    uri["cell://".len()..].to_string()
}

/// The peer origin a `https://<host>/...` URL is reached at (the configured peer's, else as it is).
fn reached_at(config: &Config, url: &str, host: &str) -> String {
    match (url.strip_prefix(&format!("https://{host}")), config.peers.get(host)) {
        (Some(rest), Some(origin)) => format!("{origin}{rest}"),
        _ => url.to_string(),
    }
}

/// The key of a read of a foreign slice (item 12): the range's key (its ends; no slice URI names a range)
/// for one range, else the whole slice's rest, which every other read of it is held by. Returns
/// (key, whole rest, whether it is a range).
pub(crate) fn slice_key(fn_name: &str, pattern: &SlicePattern) -> (String, String, bool) {
    let whole = slice_rest(fn_name, pattern);
    let ends: Vec<String> = pattern
        .values()
        .filter_map(|p| match p {
            Pattern::Range { lo, hi } => Some(format!("{}..{}", lo.lexical(), hi.lexical())),
            _ => None,
        })
        .collect();
    let interval = ends.len() == 1;
    let key = if interval { format!("{whole} within {}", ends.join(",")) } else { whole.clone() };
    (key, whole, interval)
}

impl Through<'_> {
    /// A read of a stored foreign slice: when the members it takes are not in memory, nor kept, nor the
    /// whole slice held, the run stops here (the slice is fetched, then the evaluation runs again). A read
    /// of members in memory is served from them (the run's answer is then not kept): then true.
    fn reach_slice(&mut self, fn_name: &str, pattern: &SlicePattern) -> Result<bool, EvalError> {
        let (key, whole, interval) = slice_key(fn_name, pattern);
        let (in_memory, kept) = noted(|c| {
            let in_memory = c.pending.iter().any(|p| p.key == key || p.key == whole);
            let kept = c.satisfied.contains(&key) || c.satisfied.contains(&whole);
            (in_memory, kept)
        })
        .unwrap_or((false, false));
        if in_memory {
            self.served = true;
            note(|c| c.served = true);
            return Ok(true);
        }
        if kept {
            return Ok(false);
        }
        if self.shared.index.slice_held(&whole).map_err(|e| unavailable(format!("index: {e}")))? {
            return Ok(false);
        }
        note(|c| {
            if c.needed.is_none() {
                c.needed = Some(Need {
                    fn_name: fn_name.to_string(),
                    pattern: pattern.clone(),
                    key: key.clone(),
                    whole: whole.clone(),
                    interval,
                });
            }
        });
        Err(EvalError::InvalidInput(datumesh_core::Error::new(
            ErrorCode::InputUnavailable,
            "$",
            format!("{key}: not held; fetched before it is read"),
        )))
    }

    /// Before a list of `fn_name` is read, whole, by value or at keys: the name, and of another mesh's recorded function the
    /// whole list, held ([`Through::reach_slice`]). Which rows have a value, or which cells stand at a key, only the
    /// whole list says. True when its members are in memory and not yet kept.
    fn reach_list(&mut self, fn_name: &str, pattern: &SlicePattern) -> Result<bool, EvalError> {
        self.name(fn_name)?;
        // A stored foreign slice is read only once it is held (datumesh-local 0.5.2, item 12): fetched first.
        if !is_unrooted(host_of(fn_name)) {
            if let Some(b) = self.inner.binding_peek(fn_name, None)? {
                if b.descriptor.lang == "stored" {
                    return self.reach_slice(fn_name, pattern);
                }
            }
        }
        Ok(false)
    }

    /// The members read, shown to the gate: their licences and no other row's count (SPEC 8.5, 15.13).
    fn gated(&mut self, members: Vec<Member>) -> Result<Vec<Member>, EvalError> {
        self.shared.gate_check_all(
            &self.function,
            &mut *self.inner,
            members.iter().map(|m| m.input.receipt_hash.as_str()),
        )?;
        Ok(members)
    }
}

/// Why a slice's members were not fetched.
enum FetchFail {
    /// The bound: why, naming the slice, its size so far and the bound.
    Limit(String),
    /// No answer from the network: why.
    Unavailable(String),
    /// Another mesh's answer failed, or failed its check.
    Remote(ClientError),
}

impl From<FetchFail> for Stop {
    fn from(f: FetchFail) -> Stop {
        match f {
            FetchFail::Limit(why) => Stop::Limit(why),
            FetchFail::Unavailable(why) => Stop::Unavailable(why),
            FetchFail::Remote(e) => Stop::Remote(e),
        }
    }
}

impl Shared {
    /// Checks `size` members (the evaluation's count, this fetch included) against the bound.
    fn charge(&self, fn_name: &str, pattern: &SlicePattern, size: u64) -> Result<(), FetchFail> {
        let max = self.config.slice_fetch_max;
        if size > max {
            let rest = slice_rest(fn_name, pattern);
            return Err(FetchFail::Limit(format!(
                "{rest}: {size} members so far, over slice_fetch_max {max} (config.json): prefetch '{rest}' to hold it first, or raise slice_fetch_max"
            )));
        }
        Ok(())
    }

    /// Fetches the members one need asks for into the context `acc` (pending, not kept), counting them
    /// against the bound. Nothing is kept here: a refusal later leaves the store as it was (item 12).
    pub(crate) fn fetch_need(&self, need: &Need, acc: &mut Ctx) -> Result<(), Stop> {
        let host = host_of(&need.fn_name).to_string();
        self.may_fetch(&host).map_err(Stop::Unavailable)?;
        if let Some(files) = self.files_host(&host).map_err(|f| Stop::Remote(crate::files_read::client_err(f)))? {
            if need.interval {
                return Err(Stop::Unavailable("a range read of a files host is not supported yet".into()));
            }
            if let Some(at) = eval_at() {
                if let Some(why) = self.files_slice_as_of_refusal(&files, &need.fn_name, &at) {
                    return Err(Stop::Unavailable(why));
                }
            }
            let fn_hash = self
                .store
                .resolve_binding(&need.fn_name, "9999-12-31T23:59:59.999999Z")
                .ok()
                .flatten()
                .map(|b| b.fn_hash)
                .unwrap_or_else(|| "0".repeat(64));
            let keep = slice_keep(&need.fn_name, &fn_hash, &need.pattern);
            let members = self
                .files_members_where(&files, &need.fn_name, &keep)
                .map_err(|f| Stop::Remote(crate::files_read::client_err(f)))?;
            acc.count += members.len() as u64;
            acc.pending.push(PendingSlice {
                key: need.whole.clone(),
                host,
                fn_name: need.fn_name.clone(),
                whole: Some(need.whole.clone()),
                members,
            });
            return Ok(());
        }
        let base = acc.count;
        let members = if need.interval {
            self.fetch_range(&host, &need.fn_name, &need.pattern, base)?
        } else {
            self.fetch_whole(&host, &need.whole, &need.pattern, base)?
        };
        acc.count += members.len() as u64;
        acc.pending.push(PendingSlice {
            key: if need.interval { need.key.clone() } else { need.whole.clone() },
            host,
            fn_name: need.fn_name.clone(),
            whole: (!need.interval).then(|| need.whole.clone()),
            members,
        });
        Ok(())
    }

    /// The whole of a foreign slice a `get` reads and does not hold (datumesh-local 0.5.3): fetched as calc's read
    /// fetches it, counted page by page against `slice_fetch_max` (a refusal keeps nothing), then kept as a prefetch
    /// holds it. `rest` is the slice's rest as the mesh names it (`ns/fn(args, *)`), the key it is held by.
    pub(crate) fn fetch_slice_read(&self, fn_name: &str, args: &Args, rest: &str) -> Result<(), Stop> {
        let pattern: SlicePattern = args
            .iter()
            .map(|(k, a)| (k.clone(), if let Arg::Value(v) = a { Pattern::Value(v.clone()) } else { Pattern::Open }))
            .collect();
        let need = Need {
            fn_name: fn_name.to_string(),
            pattern,
            key: rest.to_string(),
            whole: rest.to_string(),
            interval: false,
        };
        let mut acc = Ctx::default();
        self.fetch_need(&need, &mut acc)?;
        self.keep_slices(&acc.pending).map_err(Stop::Remote)?;
        Ok(())
    }

    /// Another mesh's list `fn_name(args)`, whole: fetched and kept when it is not held. The cells kept.
    pub(crate) fn hold_list(&self, fn_name: &str, args: &Args) -> Result<Vec<String>, Stop> {
        let pattern: SlicePattern = args
            .iter()
            .map(|(k, a)| (k.clone(), if let Arg::Value(v) = a { Pattern::Value(v.clone()) } else { Pattern::Open }))
            .collect();
        let whole = slice_rest(fn_name, &pattern);
        if self.index.slice_held(&whole).map_err(|e| Stop::Unavailable(format!("index: {e}")))? {
            return Ok(Vec::new());
        }
        let need = Need { fn_name: fn_name.to_string(), pattern, key: whole.clone(), whole, interval: false };
        let mut acc = Ctx::default();
        self.fetch_need(&need, &mut acc)?;
        self.keep_slices(&acc.pending).map_err(Stop::Remote)
    }

    /// The evaluation `run` as an answer (item 12): a run that needs a slice fetches it and runs again; a run
    /// that read fetched members is run again once they are kept, so the engine records the inputs it read from
    /// the store; the last run's context is returned, with the cells kept on the way.
    pub(crate) fn evaluating<T>(&self, run: impl Fn() -> T) -> Result<(T, Ctx), Stop> {
        let mut pending: Vec<PendingSlice> = Vec::new();
        let mut count = 0u64;
        let mut satisfied: Vec<String> = Vec::new();
        let mut added: Vec<String> = Vec::new();
        loop {
            let init =
                Ctx { pending: std::mem::take(&mut pending), count, satisfied: satisfied.clone(), ..Ctx::default() };
            let (out, mut ctx) = with_ctx_from(init, &run);
            pending = std::mem::take(&mut ctx.pending);
            count = ctx.count;
            if let Some(need) = ctx.needed.take() {
                let mut acc = Ctx { pending, count, ..Ctx::default() };
                self.fetch_need(&need, &mut acc)?;
                pending = acc.pending;
                count = acc.count;
                continue;
            }
            if ctx.served && !pending.is_empty() {
                added.extend(self.keep_slices(&pending).map_err(Stop::Remote)?);
                for p in pending.drain(..) {
                    satisfied.push(p.key.clone());
                    if let Some(w) = p.whole {
                        satisfied.push(w);
                    }
                }
                continue;
            }
            ctx.added.extend(added);
            return Ok((out, ctx));
        }
    }

    /// Verifies a member's receipt against its signer's key document, as held (the store's key).
    fn verify_member(&self, r: &Receipt) -> Result<(), FetchFail> {
        let signer = r.signer_host().to_string();
        self.ensure_namespace(&signer).map_err(FetchFail::Remote)?;
        let doc = self
            .store
            .namespace(&signer)
            .map_err(|e| FetchFail::Remote(store_err(e)))?
            .and_then(|n| KeyDocument::from_json(&signer, &n.keydoc).ok())
            .ok_or_else(|| {
                FetchFail::Remote(ClientError {
                    code: ErrorCode::KeyUnavailable,
                    detail: format!("{signer}: no key document to check {} by", r.hash()),
                })
            })?;
        let mut keys = Keys::new();
        keys.insert_document(doc);
        let v = datumesh_core::verify(&datumesh_http::publish::receipt_json(r), &keys, None, None);
        if v.ok {
            Ok(())
        } else {
            Err(FetchFail::Remote(ClientError {
                code: ErrorCode::InputUnavailable,
                detail: format!("member {} of {} does not verify: {}", r.hash(), r.cell().ns, v.detail),
            }))
        }
    }

    /// The members of a range, from production's `/x/interval` (`from`, `to` and the value arguments as
    /// keys), each verified. `base` is the evaluation's count before this fetch.
    fn fetch_range(&self, host: &str, fn_name: &str, pattern: &SlicePattern, base: u64) -> Result<Vec<Receipt>, Stop> {
        let mut query = Vec::new();
        let (mut from, mut to) = (String::new(), String::new());
        for (k, p) in pattern {
            match p {
                Pattern::Range { lo, hi } => {
                    from = lo.lexical().to_string();
                    to = hi.lexical().to_string();
                }
                Pattern::Value(v) => query.push(format!("{}={}", pct(k), pct(v.lexical()))),
                _ => {}
            }
        }
        query.push(format!("from={}", pct(&from)));
        query.push(format!("to={}", pct(&to)));
        let url = reached_at(&self.config, &format!("https://{host}/x/interval/{fn_name}?{}", query.join("&")), host);
        let (status, bytes) = match range_get(host, &url, self.config.timeout) {
            Err(e) => return Err(Stop::Remote(e)),
            Ok(answer) => answer.map_err(Stop::Unavailable)?,
        };
        let v = json::parse(&bytes)
            .map_err(|e| Stop::Remote(ClientError { code: ErrorCode::Envelope, detail: format!("{url}: {e}") }))?;
        if status != 200 {
            return Err(Stop::Remote(ClientError {
                code: ErrorCode::InputUnavailable,
                detail: format!("{url}: status {status}"),
            }));
        }
        let Some(Value::Array(members)) = v.get("members") else {
            return Err(Stop::Remote(ClientError { code: ErrorCode::Envelope, detail: format!("{url}: no members") }));
        };
        self.charge(fn_name, pattern, base + members.len() as u64)?;
        let mut out = Vec::new();
        for m in members {
            let r = m.get("receipt").and_then(|x| Receipt::from_value(x).ok()).ok_or_else(|| {
                Stop::Remote(ClientError {
                    code: ErrorCode::Envelope,
                    detail: format!("{url}: a member has no receipt"),
                })
            })?;
            self.verify_member(&r)?;
            out.push(r);
        }
        Ok(out)
    }

    /// The members of a whole slice, from the slice's pages (`next` followed, every page checked by the
    /// client), counted page by page against the bound. `base` is the evaluation's count before this fetch.
    fn fetch_whole(&self, host: &str, rest: &str, pattern: &SlicePattern, base: u64) -> Result<Vec<Receipt>, Stop> {
        let fn_name = rest.split('?').next().unwrap_or(rest).to_string();
        let open: Vec<String> = pattern
            .iter()
            .filter(|(_, p)| matches!(p, Pattern::Open | Pattern::Range { .. }))
            .map(|(k, _)| k.clone())
            .collect();
        let doc =
            self.patient(host, || self.client.resolve(host)).map_err(|e| Stop::from(remote_or_unavailable(&e)))?;
        let first = doc.url("slice", &[("cell", rest)]).ok_or_else(|| {
            Stop::Remote(ClientError { code: ErrorCode::MeshDoc, detail: format!("{host} has no slice endpoint") })
        })?;
        let mut url = Some(first);
        let mut after: Option<BTreeMap<String, Scalar>> = None;
        let mut out: Vec<Receipt> = Vec::new();
        while let Some(u) = url.take() {
            let f = patient_read(host, || {
                let f = self.client.slice_page(host, rest, Some(&u), after.clone())?;
                Ok(if f.status == 429 { Attempt::Limited(f.answer.retry_after_seconds) } else { Attempt::Answered(f) })
            })
            .map_err(|e| Stop::from(remote_or_unavailable(&e)))?;
            let Some(p) = f.answer.page.as_ref() else {
                return Err(Stop::Remote(ClientError {
                    code: f.answer.error.unwrap_or(ErrorCode::InputUnavailable),
                    detail: format!("{rest}: {}", f.answer.outcome.as_str()),
                }));
            };
            for m in &p.members {
                if let Some(r) = m.receipt.as_ref() {
                    out.push(r.clone());
                }
            }
            self.charge(&fn_name, pattern, base + out.len() as u64)?;
            match (&p.next, p.members.last().and_then(|m| m.receipt.as_ref())) {
                (Some(next), Some(last)) => {
                    after = Some(
                        open.iter()
                            .filter_map(|k| match last.cell().args.get(k) {
                                Some(Arg::Value(v)) => Some((k.clone(), v.clone())),
                                _ => None,
                            })
                            .collect(),
                    );
                    url = Some(next.clone());
                }
                // A page with no member and a `next` (5.6): the list goes on, after the same member.
                (Some(next), None) if *next != u => url = Some(next.clone()),
                (Some(_), None) => {
                    return Err(Stop::Remote(ClientError {
                        code: ErrorCode::Envelope,
                        detail: format!("{rest}: a page with no member names itself as the next"),
                    }))
                }
                (None, _) => break,
            }
        }
        Ok(out)
    }
}

/// A client failure as a fetch's: the network's (unavailable), else another mesh's (remote).
fn remote_or_unavailable(e: &ClientError) -> FetchFail {
    match network_failure(e) {
        Some(w) => FetchFail::Unavailable(w),
        None => FetchFail::Remote(e.clone()),
    }
}

impl Through<'_> {
    /// A foreign name not held: fetched when allowed.
    fn name(&mut self, fn_name: &str) -> Result<(), EvalError> {
        let host = host_of(fn_name);
        if is_unrooted(host) {
            return Ok(());
        }
        let held = self.shared.store.resolve_binding(fn_name, END).map_err(|e| unavailable(format!("store: {e}")))?;
        if held.is_some() {
            return Ok(());
        }
        self.shared.may_fetch(host).map_err(unavailable)?;
        match self.shared.import_name(fn_name) {
            Ok(_) => Ok(()),
            Err(e) => match network_failure(&e) {
                Some(why) => Err(unavailable(why)),
                None => {
                    note(|c| note_remote(c, &e));
                    Err(EvalError::InvalidInput(datumesh_core::Error::new(e.code, "$", e.detail)))
                }
            },
        }
    }

    /// A foreign stored cell not held: fetched when allowed.
    fn cell(&mut self, fn_name: &str, args: &Args) -> Result<(), EvalError> {
        self.cell_of(fn_name, None, args, false)
    }

    /// A foreign stored cell not held: fetched when allowed. `pinned` is the function hash of a pinned read
    /// (`super`, 16.3), whose cell is that function's, whatever the name is bound to now: the descriptor is the
    /// store's by that hash (one that is not stored is the engine's to refuse), no binding is looked at or
    /// imported, and a receipt of another function hash is refused. A cell the scenario in progress changes is not fetched,
    /// unless its `versions` are read, which stay as recorded.
    fn cell_of(&mut self, fn_name: &str, pinned: Option<&str>, args: &Args, versions: bool) -> Result<(), EvalError> {
        let host = host_of(fn_name).to_string();
        if is_unrooted(&host) {
            return Ok(());
        }
        if pinned.is_none() {
            self.name(fn_name)?;
        }
        let at = eval_at();
        let (ns, f) = fn_name.rsplit_once('/').unwrap_or((fn_name, ""));
        let mut rechecked = false;
        let cell = loop {
            let (fn_hash, stored) = match pinned {
                Some(h) => {
                    let Some(bytes) = self.shared.store.descriptor(h) else { return Ok(()) };
                    (h.to_string(), is_stored_descriptor(&bytes))
                }
                None => {
                    let Some(b) = self.inner.binding_peek(fn_name, None)? else { return Ok(()) };
                    (b.fn_hash.clone(), b.descriptor.lang == "stored")
                }
            };
            if !stored {
                return Ok(());
            }
            let cell = Cell { ns: ns.to_string(), fn_name: f.to_string(), fn_hash, args: args.clone() };
            if !versions && is_changed(&cell.id()) {
                return Ok(());
            }
            let held = match &at {
                Some(t) => self
                    .shared
                    .store
                    .version_asof(&cell.id(), t)
                    .map_err(|e| unavailable(format!("store: {e}")))?
                    .is_some(),
                None => self.shared.latest_is_held(&cell.id()).map_err(unavailable)?,
            };
            if held {
                return Ok(());
            }
            // A read with no asof the home does not answer checks the name's binding at a files host, once in a process,
            // and takes a newer one as `refresh` does: the cell is then the new function's.
            if rechecked || pinned.is_some() || at.is_some() || self.shared.files_host(&host).ok().flatten().is_none() {
                break cell;
            }
            rechecked = true;
            self.shared.may_fetch(&host).map_err(unavailable)?;
            let _ = self.shared.import_name(fn_name);
        };
        self.shared.may_fetch(&host).map_err(unavailable)?;
        let mut reference = Reference::new(cell.ns.clone(), cell.fn_name.clone(), cell.args.clone());
        let at_of_read = at.is_some();
        reference.asof = at;
        reference.fn_hash = pinned.map(str::to_string);
        // A files host's versions are stored by the files reader itself (no namespace step here).
        let files = self.shared.files_host(&host).ok().flatten().is_some();
        let mut said = None;
        let fetched = self.shared.fetch_cell(&host, &reference).and_then(|f| {
            said = f.answer.stop.clone();
            if let (Some(want), Some(r)) = (pinned, f.answer.receipt.as_ref()) {
                if r.cell().fn_hash != want {
                    return Err(ce(
                        ErrorCode::FnHashMismatch,
                        format!(
                            "{fn_name}: the receipt is for the function {}, not the pinned {want}",
                            r.cell().fn_hash
                        ),
                    ));
                }
            }
            if let Some(r) = f.answer.receipt.as_ref().filter(|_| !files) {
                self.shared.import_receipt(r, true, None)?;
                // Content for text_of; a failure here is the blob's, at evaluation.
                let _ = self.shared.import_blob(&host, r);
            }
            Ok(())
        });
        if let Some(said) = said {
            // Not a missing input, nor a failure to reach the mesh.
            self.said = Some(said);
            return Err(EvalError::Fault(Fault::Stop));
        }
        match fetched {
            Ok(()) => {
                // A read as of an instant leaves the cell's stored latest possibly not the latest; a read of the latest
                // makes it so.
                let marked = if at_of_read {
                    self.shared.index.mark_as_of(&cell.id(), &self.shared.now())
                } else {
                    self.shared.index.clear_as_of(&cell.id())
                };
                marked.map_err(|e| unavailable(e.to_string()))
            }
            Err(e) => match network_failure(&e) {
                Some(why) => Err(unavailable(why)),
                None => {
                    note(|c| note_remote(c, &e));
                    Err(EvalError::InvalidInput(datumesh_core::Error::new(e.code, "$", e.detail)))
                }
            },
        }
    }
}

impl Inputs for Through<'_> {
    fn read(&mut self, fn_name: &str, args: &Args) -> Result<Scalar, EvalError> {
        self.read_cell(fn_name, args).map(|i| i.value)
    }

    fn read_cell(&mut self, fn_name: &str, args: &Args) -> Result<Input, EvalError> {
        self.cell(fn_name, args)?;
        let i = self.inner.read_cell(fn_name, args)?;
        self.shared.gate_check(&self.function, &mut *self.inner, &i.receipt_hash)?;
        Ok(i)
    }

    fn read_pinned(&mut self, fn_name: &str, fn_hash: &str, args: &Args) -> Result<Input, EvalError> {
        self.cell_of(fn_name, Some(fn_hash), args, false)?;
        let i = self.inner.read_pinned(fn_name, fn_hash, args)?;
        self.shared.gate_check(&self.function, &mut *self.inner, &i.receipt_hash)?;
        Ok(i)
    }

    fn read_asof(&mut self, fn_name: &str, args: &Args, t: &str) -> Result<Input, EvalError> {
        self.cell(fn_name, args)?;
        let i = self.inner.read_asof(fn_name, args, t)?;
        self.shared.gate_check(&self.function, &mut *self.inner, &i.receipt_hash)?;
        Ok(i)
    }

    fn read_slice(&mut self, fn_name: &str, pattern: &SlicePattern) -> Result<Vec<Member>, EvalError> {
        self.reach_list(fn_name, pattern)?;
        let members = self.inner.read_slice(fn_name, pattern)?;
        let mut members = self.gated(members)?;
        // The fetched members the pattern takes (not held: the store's are read above); of a cell the scenario changes it
        // is the scenario's word, above, that counts.
        let fetched: Vec<Receipt> = noted(|c| {
            c.pending
                .iter()
                .filter(|p| p.fn_name == fn_name)
                .flat_map(|p| p.members.iter())
                .filter(|r| matches_pattern(pattern, &r.cell().args) && !is_changed(&r.cell().id()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
        if !fetched.is_empty() {
            self.served = true;
        }
        for r in fetched {
            if members.iter().any(|m| m.args == r.cell().args) {
                continue;
            }
            self.shared.gate_receipt(&self.function, &r)?;
            let input = Input::new(r.value().clone(), r.hash(), r.tx(), r.asof());
            members.push(Member::new(r.cell().args.clone(), input));
        }
        members.sort_by(|a, b| cmp_args(&a.args, &b.args));
        Ok(members)
    }

    fn read_slice_at(
        &mut self,
        fn_name: &str,
        pattern: &SlicePattern,
        cells: &[Args],
    ) -> Result<Vec<Member>, EvalError> {
        self.name(fn_name)?;
        let members = self.inner.read_slice_at(fn_name, pattern, cells)?;
        self.gated(members)
    }

    fn read_where(&mut self, fn_name: &str, pattern: &SlicePattern, value: &Scalar) -> Result<Vec<Member>, EvalError> {
        if self.reach_list(fn_name, pattern)? {
            // Fetched and not yet kept: the rows are taken from the whole list. This run's answer is not kept, and the next
            // one reads them by value from the store.
            let mut members = self.read_slice(fn_name, pattern)?;
            members.retain(|m| m.input.value == *value);
            return Ok(members);
        }
        let members = self.inner.read_where(fn_name, pattern, value)?;
        self.gated(members)
    }

    fn read_slice_at_keys(
        &mut self,
        fn_name: &str,
        pattern: &SlicePattern,
        keys: &KeySet,
    ) -> Result<Vec<Member>, EvalError> {
        if self.reach_list(fn_name, pattern)? {
            // As in `read_where`.
            let mut members = self.read_slice(fn_name, pattern)?;
            members.retain(|m| keys.contains(&m.args));
            let with: HashSet<Vec<Scalar>> = members.iter().filter_map(|m| keys.key_of(&m.args)).collect();
            return if with.len() < keys.len() { Err(EvalError::Fault(Fault::Absent)) } else { Ok(members) };
        }
        let members = self.inner.read_slice_at_keys(fn_name, pattern, keys)?;
        self.gated(members)
    }

    fn read_versions(&mut self, fn_name: &str, args: &Args, from: &str, to: &str) -> Result<Vec<Input>, EvalError> {
        self.cell_of(fn_name, None, args, true)?;
        let vs = self.inner.read_versions(fn_name, args, from, to)?;
        self.shared.gate_check_all(&self.function, &mut *self.inner, vs.iter().map(|i| i.receipt_hash.as_str()))?;
        Ok(vs)
    }

    fn binding(&mut self, fn_name: &str, at: Option<&str>) -> Result<Option<FnBinding>, EvalError> {
        self.name(fn_name)?;
        self.inner.binding(fn_name, at)
    }

    fn asof(&mut self) -> String {
        self.inner.asof()
    }

    fn binding_peek(&mut self, fn_name: &str, at: Option<&str>) -> Result<Option<FnBinding>, EvalError> {
        self.name(fn_name)?;
        self.inner.binding_peek(fn_name, at)
    }

    fn asof_compare(&mut self, t: &str) -> Result<std::cmp::Ordering, EvalError> {
        self.inner.asof_compare(t)
    }

    fn receipt_terms(&mut self, receipt: &str) -> Result<Option<datumesh_engine::ReceiptTerms>, EvalError> {
        self.inner.receipt_terms(receipt)
    }

    fn read_blob(&mut self, sha256: &str, length: u64) -> Result<Vec<u8>, EvalError> {
        self.inner.read_blob(sha256, length)
    }
}

/// Whether a stored descriptor's `code.lang` is `stored`: read from the JSON, so that a Python function's, which a
/// build without the `python` feature does not parse, is not taken for a stored one.
pub(crate) fn is_stored_descriptor(bytes: &[u8]) -> bool {
    json::parse(bytes)
        .ok()
        .is_some_and(|d| d.get("code").and_then(|c| c.get("lang")).and_then(Value::as_str) == Some("stored"))
}

/// The descriptor value of a stored function with `signature`.
pub(crate) fn stored_descriptor(signature: &Value) -> Value {
    Value::Object(vec![
        (
            "code".into(),
            Value::Object(vec![
                ("body".into(), Value::String(String::new())),
                ("lang".into(), Value::String("stored".into())),
            ]),
        ),
        ("inputs".into(), Value::Array(vec![])),
        ("signature".into(), signature.clone()),
    ])
}

/// A stored function's descriptor for its signature and inputs. A Python function's descriptor, in a build without the
/// `python` feature (core refuses to parse one), is read with a stand-in `code` of a stored function: the signature, the
/// inputs and the rest are the descriptor's own, but its `hash()` is not the function's (use the stored hash for that).
pub(crate) fn parse_signature_of(bytes: &[u8]) -> datumesh_core::Result<datumesh_core::FunctionDescriptor> {
    let err = match datumesh_core::FunctionDescriptor::from_json(bytes) {
        Ok(d) => return Ok(d),
        Err(e) => e,
    };
    if cfg!(feature = "python") || crate::files_read::unparsed_python_hash(bytes).is_none() {
        return Err(err);
    }
    let Ok(Value::Object(members)) = json::parse(bytes) else { return Err(err) };
    let signature = members.iter().find(|(k, _)| k == "signature").map(|(_, v)| v.clone());
    let inputs = members.iter().find(|(k, _)| k == "inputs").map(|(_, v)| v.clone());
    let (Some(signature), Some(inputs)) = (signature, inputs) else { return Err(err) };
    let mut stand_in = stored_descriptor(&signature);
    if let Value::Object(m) = &mut stand_in {
        m.retain(|(k, _)| k != "inputs");
        m.push(("inputs".into(), inputs));
    }
    datumesh_core::FunctionDescriptor::from_value(&stand_in).map_err(|_| err)
}

#[cfg(test)]
mod transport_tests {
    //! The failure of a fetch that got no answer, named as `E_FOREIGN_UNAVAILABLE`'s
    //! `detail`, from the client's error text as each platform words it. datumesh-http's
    //! client hands the transport error over as text (`<url>: <ureq error>`), so the
    //! classification is of that text; these are the shapes ureq 3.4 and the standard
    //! library produce on Linux, macOS and Windows.

    use super::transport_kind;
    use datumesh_core::ForeignDetail::{self, Dns, Network, Refused, Timeout, Tls};

    const URL: &str = "https://mesh-test.datumesh.com/.well-known/datumesh.json";

    fn kind(err: &str) -> Option<ForeignDetail> {
        transport_kind(&format!("{URL}: {err}"))
    }

    #[test]
    fn dns_on_every_platform() {
        for e in [
            // Linux (glibc getaddrinfo, through std's lookup error).
            "io: failed to lookup address information: Temporary failure in name resolution",
            "io: failed to lookup address information: Name or service not known",
            "io: failed to lookup address information: No address associated with hostname",
            // macOS.
            "io: failed to lookup address information: nodename nor servname provided, or not known",
            // Windows (WSAHOST_NOT_FOUND, WSATRY_AGAIN, WSANO_DATA, WSANO_RECOVERY).
            "io: No such host is known. (os error 11001)",
            "io: This is usually a temporary error during hostname resolution and means that the local server did not receive a response from an authoritative server. (os error 11002)",
            "io: The requested name is valid, but no data of the requested type was found. (os error 11004)",
            "io: A non-recoverable error occurred during a database lookup. (os error 11003)",
            // ureq's own: a name that resolved to no address.
            "host not found",
        ] {
            assert_eq!(kind(e), Some(Dns), "{e}");
        }
    }

    #[test]
    fn refused_timeout_tls_network() {
        for (e, k) in [
            ("io: Connection refused (os error 111)", Refused),
            ("io: Connection refused (os error 61)", Refused),
            (
                "io: No connection could be made because the target machine actively refused it. (os error 10061)",
                Refused,
            ),
            ("timeout: global", Timeout),
            ("io: Connection timed out (os error 110)", Timeout),
            ("io: Operation timed out (os error 60)", Timeout),
            (
                "io: A connection attempt failed because the connected party did not properly respond after a period of time, or established connection failed because connected host has failed to respond. (os error 10060)",
                Timeout,
            ),
            ("rustls: invalid peer certificate: UnknownIssuer", Tls),
            ("io: Network is unreachable (os error 101)", Network),
            ("io: A socket operation was attempted to an unreachable network. (os error 10051)", Network),
            ("io: Connection reset by peer (os error 104)", Network),
            ("io: An existing connection was forcibly closed by the remote host. (os error 10054)", Network),
            ("connection failed", Network),
        ] {
            assert_eq!(kind(e), Some(k), "{e}");
        }
    }

    #[test]
    fn the_url_does_not_count_and_answers_are_not_failures() {
        // A host whose name has the words in it: the error decides.
        assert_eq!(
            transport_kind("https://dns.tls.timeout.example/x: io: Connection refused (os error 111)"),
            Some(Refused)
        );
        assert_eq!(transport_kind("https://refused.example/x: io: No such host is known. (os error 11001)"), Some(Dns));
        // An answer came back: not a transport failure.
        assert_eq!(transport_kind(&format!("{URL}: status 404")), None);
        assert_eq!(transport_kind("store: database is locked"), None);
        assert_eq!(transport_kind("mesh-test.datumesh.com/ecb/fx_rate: the other mesh's history does not end"), None);
    }

    #[test]
    fn the_clients_catch_all_network_is_refined_by_the_text() {
        // datumesh-http 0.2.2's typed classification names only the Linux resolver's wording
        // `dns`; the Windows resolver's failure reaches it as an I/O error it calls `network`
        // (the v0.2.1 release run on windows-latest). The text decides where it can.
        use datumesh_core::ErrorCode;
        use datumesh_http::client::ClientError;
        let e = |detail: &str| ClientError { code: ErrorCode::ForeignUnavailable, detail: detail.to_string() };
        let win = format!("network: {URL}: io: No such host is known. (os error 11001)");
        assert_eq!(
            super::network_failure(&e(&win)),
            Some(format!("dns: {URL}: io: No such host is known. (os error 11001)"))
        );
        // A specific kind from the client stays, and a network failure the text cannot name stays network.
        let tls = format!("tls: {URL}: rustls: invalid peer certificate");
        assert_eq!(super::network_failure(&e(&tls)), Some(tls.clone()));
        let reset = format!("network: {URL}: io: Connection reset by peer (os error 104)");
        assert_eq!(super::network_failure(&e(&reset)), Some(reset.clone()));
        let odd = format!("network: {URL}: something else");
        assert_eq!(super::network_failure(&e(&odd)), Some(odd.clone()));
    }
}
