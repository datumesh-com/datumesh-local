//! Classes in requests and describe (spec-0.5.0, 5.8, 9.7, 16.3, 16.7, 16.8; CONTRACT-local-0.5.0
//! items 1, 2 and 5).
//!
//! A request in the call form (`N(keys).m(args)`, `N[label]`, a bare name through the alias map, a
//! defaulted `asof`) is parsed by formula 0.3.0's `parse_call` against this resolver: the aliases of
//! the alias map (with its `tx`), the bindings and descriptors of the store, the classes and the
//! lookup cells of the store, and the mesh's now. What the parse needs and the store does not hold
//! is fetched from the forward mesh (the bindings resource names a class by its `class_hash`, the
//! describe endpoint gives its flattened descriptor, which is checked against that hash, and the
//! method functions are imported); the second call of the same class is answered from the store.
//!
//! `describe` answers from the mesh over the local store (local classes, and what the store holds),
//! else from the forward mesh's describe endpoint, the answer checked with core's
//! `check_describe_with` against the classes it names.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use datumesh_core::json::{self, Value};
use datumesh_core::{
    check_describe_with, Arg, CellRef, ClassDescriptor, ErrorCode, FunctionDescriptor, Resolution, ResolutionKind,
    Resolved, Scalar,
};
use datumesh_formula::call::{parse_call, CallEnv, CallError};
use datumesh_http::client::{pct, ClientError};

use crate::alias::{request_asof, request_head, AliasMap};
use crate::checks::Ask;
use crate::fetch::{host_of, name_of, network_failure, Shared, END};
use crate::gate::is_unrooted;
use crate::resolver::{call_form_of, client_error, listed_error, Callees, Reply, Resolver, Source};
use crate::testcases::TestsListing;
use crate::{Error, FOREIGN_UNAVAILABLE_STATUS};

/// The most classes one above the other that a fetch of a class holds with it.
const PARENTS_MAX: usize = 16;

/// The largest document a class or describe fetch reads.
const MAX: u64 = 16 << 20;

/// What a request in the call form came to.
pub(crate) enum Parse {
    /// A call: the cell URI's rest, its canonical call (16.7, the call form with the asof, the pin
    /// as written), what it resolved (`resolved`), and whether it fetched.
    Call { rest: String, canonical: String, resolved: Option<Resolved>, fetched: bool },
    /// Answered without a parse: the class or a function was not held and could not be fetched.
    Answered(Reply),
    /// A call that does not parse or bind: the mesh's own answer to it (no network).
    Malformed,
    /// A bare name for a class not under `datumesh.com/std/`: refused, with the reason (a local error).
    Refused(String),
    /// Not a call (a cell URI, a bare name): the request as the cell path reads it.
    Plain,
}

/// The call environment of this resolver: what the store holds, and what it fetches when it does not.
pub(crate) struct Env<'a> {
    resolver: &'a Resolver,
    fetched: Cell<bool>,
    unavailable: RefCell<Option<Reply>>,
    /// The alias map as it stands at the request's asof.
    aliases: AliasMap,
    /// The request's asof (`?asof=`), when it has one.
    asof: Option<String>,
    /// The refusal of a bare class name, when the call resolved one (see [`Env::alias`]).
    refused: RefCell<Option<String>>,
    /// A function whose descriptor is given before it is bound (a definition's own tests name it
    /// before its binding is written, CONTRACT-build2-part3 E6): its name and descriptor.
    overlay: Option<(String, FunctionDescriptor)>,
}

/// The refusal of a bare name for a class outside `datumesh.com/std/` (the user's rule, item 8):
/// a local error (not an envelope: a define code is not an answer's error, SPEC 5.5).
fn bare_class_error(alias: &str, full: &str) -> String {
    format!("{alias} is {full}, a class: a bare class name resolves only to datumesh.com/std/ names")
}

impl Env<'_> {
    fn shared(&self) -> &Shared {
        &self.resolver.shared
    }

    /// Records the answer the request must give (`E_FOREIGN_UNAVAILABLE`), and says why to the parse.
    fn unavailable(&self, reply: Reply) -> String {
        let why = reply.detail.clone().unwrap_or_default();
        *self.unavailable.borrow_mut() = Some(reply);
        why
    }

    /// A fetch's failure: unavailable when it reached no answer, else its detail.
    fn failed(&self, e: ClientError) -> String {
        if crate::files_read::files_code(&e).is_some() {
            return self.unavailable(crate::files_read::error_reply(&e));
        }
        // An answer that could not be read is told as that, never as a name that is not bound.
        self.unavailable(match network_failure(&e) {
            Some(why) => Reply::unavailable(why),
            None => Reply::client_failure(&e),
        })
    }

    /// Whether `name` (of `host`) may be fetched: a refusal is the answer the request gives. A name the allowed
    /// forward mesh lists from another mesh gives that mesh's refusal (spec-0.7.1 S3), never `E_FOREIGN_UNAVAILABLE`.
    fn may_fetch(&self, host: &str, name: &str) -> Result<(), String> {
        match self.shared().may_fetch(host) {
            Ok(()) => Ok(()),
            Err(why) => Err(match self.shared().listed_elsewhere(name) {
                Some(listed) => self.unavailable(Reply::listed(name, &listed)),
                None => self.unavailable(Reply::unavailable(why)),
            }),
        }
    }
}

/// A fetch's failure with its code and detail (the client's own constructor is not public).
fn ce(code: ErrorCode, detail: impl Into<String>) -> ClientError {
    ClientError { code, detail: detail.into() }
}

fn store(e: impl std::fmt::Display) -> String {
    format!("store: {e}")
}

impl CallEnv for Env<'_> {
    fn alias(&self, alias: &str) -> Result<Option<String>, String> {
        let Some(full) = self.aliases.bare().get(alias).cloned() else { return Ok(None) };
        // A bare name for a class resolves only to a datumesh.com/std/ class (the user's rule; a bare
        // name for a function is not a class name and is not limited).
        if !full.starts_with("datumesh.com/std/") && self.bound_class(&full, self.asof.as_deref())?.is_some() {
            let why = bare_class_error(alias, &full);
            *self.refused.borrow_mut() = Some(why.clone());
            return Err(why);
        }
        Ok(Some(full))
    }

    fn bound(&self, name: &str, asof: Option<&str>) -> Result<Option<FunctionDescriptor>, String> {
        if let Some((n, d)) = &self.overlay {
            if n == name {
                return Ok(Some(d.clone()));
            }
        }
        let s = self.shared();
        let at = asof.unwrap_or(END);
        let host = host_of(name);
        if !is_unrooted(host) && s.store.resolve_binding(name, at).map_err(store)?.is_none() {
            // A method of a class (16.3) is bound by its class, in the class's transaction: the class
            // is held first, so its methods are bound by it, never imported as names of their own.
            if let Some((class, method)) = name.rsplit_once('/') {
                if let Some(cd) = self.bound_class(class, asof)? {
                    if let Some(h) = cd.methods.get(method) {
                        let bytes = s.store.descriptor(h).ok_or_else(|| format!("descriptor {h} is not stored"))?;
                        return crate::fetch::parse_signature_of(&bytes).map(Some).map_err(|e| e.to_string());
                    }
                }
            }
            self.may_fetch(host, name)?;
            match s.import_name(name) {
                Ok(_) => self.fetched.set(true),
                Err(e) if e.code == ErrorCode::NameUnbound || crate::fetch::no_such_binding(&e) => {}
                Err(e) => return Err(self.failed(e)),
            }
        }
        match s.store.resolve_binding(name, at).map_err(store)? {
            Some(b) => {
                let bytes =
                    s.store.descriptor(&b.fn_hash).ok_or_else(|| format!("descriptor {} is not stored", b.fn_hash))?;
                crate::fetch::parse_signature_of(&bytes).map(Some).map_err(|e| e.to_string())
            }
            None => Ok(None),
        }
    }

    fn bound_class(&self, name: &str, asof: Option<&str>) -> Result<Option<ClassDescriptor>, String> {
        let s = self.shared();
        let at = asof.unwrap_or(END);
        // Not a function name (a DNS name as its last segment, spec-0.6.1 2.3): no class, and the
        // store is not asked, since it refuses such a class name.
        if !datumesh_formula::names::is_function_name(name) {
            return Ok(None);
        }
        if let Some(d) = s.held_class(name, at).map_err(|e| e.detail)? {
            return Ok(Some(d));
        }
        let host = host_of(name);
        // A name held as a function is no class. Any other name under another host is asked for its
        // class once (the bindings resource names a class by its class hash, 9.7); a function not
        // held costs that one request before its own import.
        if is_unrooted(host)
            || !datumesh_formula::names::is_function_name(name)
            || s.store.resolve_binding(name, END).map_err(store)?.is_some()
        {
            return Ok(None);
        }
        self.may_fetch(host, name)?;
        // A host of plain files holds no classes (9.10: its classes are not published there).
        if s.files_host(host).map_err(|f| self.unavailable(crate::files_read::files_reply(f.code, f.detail)))?.is_some()
        {
            return Ok(None);
        }
        match s.hold_class(host, name) {
            Ok(Some(d)) => {
                self.fetched.set(true);
                Ok(Some(d))
            }
            Ok(None) => Ok(None),
            Err(e) => Err(self.failed(e)),
        }
    }

    fn pinned(&self, fn_hash: &str) -> Result<Option<FunctionDescriptor>, String> {
        match self.shared().store.descriptor(fn_hash) {
            Some(b) => crate::fetch::parse_signature_of(&b).map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    fn aliases_tx(&self) -> Result<Option<String>, String> {
        let tx = self.aliases.tx();
        Ok((!tx.is_empty()).then(|| tx.to_string()))
    }

    fn now(&self) -> Result<Option<String>, String> {
        Ok(Some(self.shared().now()))
    }

    /// The first name the store binds the class hash to as of `asof` (K5: an inherited method is read from the class that
    /// defines it, found through the parent hashes).
    fn class_name_of(&self, class_hash: &str, asof: Option<&str>) -> Result<Option<String>, String> {
        let names = self.shared().store.class_names_bound_to(class_hash, asof.unwrap_or(END)).map_err(store)?;
        Ok(names.into_iter().next())
    }

    /// The class the store holds under the hash, bound or not (K5).
    fn class_descriptor_of(&self, class_hash: &str, _asof: Option<&str>) -> Result<Option<ClassDescriptor>, String> {
        match self.shared().store.class(class_hash).map_err(store)? {
            Some(bytes) => ClassDescriptor::from_json(&bytes).map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    /// A chain link's cell as of `asof`, read as the answer of the cell path (fetched, evaluated and gated as any request):
    /// the key encoding it holds. A cell with no value is `None` (as the mesh's chain answers). An answer that is not the
    /// cell's (unavailable, a licence refusal, payment, the mesh's own failures), or a stop (15.12), is the answer of the
    /// whole request: it is recorded as `unavailable` is, so the parse stops and the request gives that reply.
    fn chain(&self, cell: &CellRef, asof: &str) -> Result<Option<String>, String> {
        let mut at = cell.clone();
        at.asof = Some(asof.to_string());
        let uri = datumesh_core::format_uri(&at);
        let rest = uri.strip_prefix("cell://").unwrap_or(&uri);
        let reply =
            self.resolver.answer(rest, &self.fetched, Ask::plain(crate::calc::PAGE)).map_err(|e| e.to_string())?;
        if let Some(r) = reply.receipt() {
            return Ok(match r.value() {
                Scalar::String(k) => Some(k.clone()),
                _ => None,
            });
        }
        let outcome = reply.outcome();
        let carried = reply.status == FOREIGN_UNAVAILABLE_STATUS
            || refused_value(&reply)
            || reply.stopped().is_some()
            || matches!(outcome.as_deref(), Some("unlicensed" | "payment_required"))
            || (outcome.as_deref() == Some("error")
                && matches!(
                    reply
                        .envelope()
                        .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
                        .as_deref(),
                    Some(
                        "E_INPUT_UNAVAILABLE"
                            | "E_KEY_UNAVAILABLE"
                            | "E_MESH_DOC"
                            | "E_EVAL_UNAVAILABLE"
                            | "E_RATE_LIMITED"
                    )
                ));
        if carried {
            return Err(self.unavailable(reply));
        }
        Ok(None)
    }

    /// The lookup method's cell at the label, read as the answer of the cell path (so a stored cell
    /// is fetched and a formula is evaluated as any request is).
    fn lookup(&self, class: &str, label: &str, asof: &str) -> Result<Option<String>, String> {
        let Some(d) = self.bound_class(class, Some(asof))? else { return Ok(None) };
        let Some(method) = d.lookup.clone() else { return Ok(None) };
        let rest = format!("{class}/{method}?label={}&asof={asof}", pct(label));
        let reply =
            self.resolver.answer(&rest, &self.fetched, Ask::plain(crate::calc::PAGE)).map_err(|e| e.to_string())?;
        if reply.status == FOREIGN_UNAVAILABLE_STATUS || refused_value(&reply) || reply.stopped().is_some() {
            return Err(self.unavailable(reply));
        }
        if reply.status != 200 {
            return Ok(None);
        }
        Ok(reply.receipt().and_then(|r| match r.value() {
            Scalar::String(k) => Some(k.clone()),
            _ => None,
        }))
    }
}

/// Whether the answer refuses a recorded value that is not of its function's type, or not the key of an object of a class it
/// declares (8.1): the request says so, not that nothing is recorded there.
fn refused_value(reply: &Reply) -> bool {
    let envelope = reply.envelope();
    let code = envelope.as_ref().and_then(|v| v.get("error")).and_then(Value::as_str);
    matches!(code, Some("E_RETURN_TYPE" | "E_KEY_ENCODING"))
}

/// `resolved` as an envelope member (5.5, 16.7), when the answer's outcome may carry one.
pub(crate) fn with_resolved(mut reply: Reply, resolved: &Resolved) -> Reply {
    let Some(member) = crate::resolved_member(resolved) else { return reply };
    let Ok(Value::Object(mut members)) = json::parse(&reply.body) else { return reply };
    let outcome = members.iter().find(|(k, _)| k == "outcome").and_then(|(_, v)| v.as_str());
    if !matches!(outcome, Some("ok" | "stale" | "not_covered" | "unlicensed" | "payment_required" | "error")) {
        return reply;
    }
    members.retain(|(k, _)| k != "resolved");
    members.push(("resolved".into(), member));
    reply.body = Value::Object(members).to_jcs();
    reply
}

/// A call whose prefix alias (`fx/fx_rate`, the `fx/` entry) was expanded before the parse
/// (`text` is the expanded request, `request` as written): the parse's `resolved` gets that
/// alias resolution first, and the snapshot's `aliases_tx` (16.7; CONTRACT-1.8b L6).
pub(crate) fn note_prefix(parse: Parse, request: &str, text: &str, aliases: &AliasMap) -> Parse {
    let (written, expanded) = (request_head(request), request_head(text));
    if written == expanded {
        return parse;
    }
    let Ok(alias) = Resolution::new(written, ResolutionKind::Alias, expanded) else { return parse };
    let with_tx = |r: Resolved| match aliases.tx() {
        "" => Some(r),
        tx => r.with_aliases_tx(tx).ok(),
    };
    match parse {
        Parse::Call { rest, canonical, resolved, fetched } => {
            let resolved = match resolved {
                Some(mut r) => {
                    r.resolutions.insert(0, alias);
                    Some(r)
                }
                None => Resolved::new(&canonical, vec![alias]).ok(),
            };
            Parse::Call { rest, canonical, resolved: resolved.and_then(with_tx), fetched }
        }
        // Answered before the call could be parsed (the function's signature is not known, for
        // example offline before it was ever fetched): no canonical call can be printed, so no
        // `resolved` (SPEC 16.7 names the full canonical call).
        Parse::Answered(reply) => Parse::Answered(reply),
        other => other,
    }
}

/// A transport failure of a fetch, as the envelope's detail names it.
fn transport(url: &str, e: String) -> Reply {
    let c = ce(ErrorCode::InputUnavailable, format!("{url}: {e}"));
    Reply::unavailable(network_failure(&c).unwrap_or_else(|| format!("network: {url}: {e}")))
}

impl Shared {
    /// The class `name` is bound to in the store as of `at`, flattened, or `None`.
    pub(crate) fn held_class(&self, name: &str, at: &str) -> Result<Option<ClassDescriptor>, ClientError> {
        let Some(b) = self.store.resolve_class_binding(name, at).map_err(crate::fetch::store_err)? else {
            return Ok(None);
        };
        let bytes = self
            .store
            .class(&b.class_hash)
            .map_err(crate::fetch::store_err)?
            .ok_or_else(|| crate::fetch::store_err(format!("class {} is bound but not stored", b.class_hash)))?;
        ClassDescriptor::from_json(&bytes).map(Some).map_err(|e| ce(e.code(), e.to_string()))
    }

    /// Holds the class `name` of `host` (SPEC 9.7, 16.8): the class hash and its binding from the
    /// host's bindings resource, the flattened descriptor from its describe endpoint (checked against
    /// that hash), the method functions, then the class bound in the store from the host's `since`. The classes it
    /// inherits methods from are held first ([`Shared::hold_parent`]).
    /// `Ok(None)` when the host binds no class to the name (a function, or nothing).
    pub(crate) fn hold_class(&self, host: &str, name: &str) -> Result<Option<ClassDescriptor>, ClientError> {
        self.hold_class_at(host, name, 0)
    }

    /// Holds the classes that the class answer `answer` of `name` (its descriptor `d`) names as the ones that define
    /// its inherited methods (16.8: the `fn` of a method), `depth` classes below the one asked for. The store tells an
    /// inherited method from the class's own by the parent's descriptor (16.3): without it every method would be bound
    /// as the class's own, so a class whose parent is still not known is refused
    /// (a parent that writes no method that the class inherits: the answer then names the parent's own ancestor).
    fn hold_parent(&self, name: &str, d: &ClassDescriptor, answer: &Value, depth: usize) -> Result<(), ClientError> {
        let Some(parent) = &d.parent else { return Ok(()) };
        let known = || self.store.class(parent).map(|c| c.is_some()).map_err(crate::fetch::store_err);
        if known()? {
            return Ok(());
        }
        let methods = answer.get("methods").and_then(Value::as_object).unwrap_or_default();
        let defining: std::collections::BTreeSet<&str> = methods
            .iter()
            .filter_map(|(_, e)| e.get("fn")?.as_str()?.rsplit_once('/').map(|(class, _)| class))
            .filter(|class| *class != name)
            .collect();
        for class in defining {
            let host = host_of(class);
            // A host that may not be read, or one of plain files (9.10: no classes there), gives none.
            if depth >= PARENTS_MAX
                || self.may_fetch(host).is_err()
                || self.files_host(host).map_err(crate::files_read::client_err)?.is_some()
            {
                continue;
            }
            self.hold_class_at(host, class, depth + 1)?;
            if known()? {
                return Ok(());
            }
        }
        Err(ce(
            ErrorCode::InputUnavailable,
            format!(
                "{name} cannot be read here: {} gives its parent class by its hash only ({parent}), and none of its \
                 methods names that class. Ask for the parent by its name first (describe <parent class>), then again",
                host_of(name)
            ),
        ))
    }

    fn hold_class_at(&self, host: &str, name: &str, depth: usize) -> Result<Option<ClassDescriptor>, ClientError> {
        if let Some(d) = self.held_class(name, END)? {
            return Ok(Some(d));
        }
        let doc = self.client.resolve(host)?;
        let url = format!("{}?name={}", doc.bindings, pct(name));
        let (status, body) = crate::fetch::patient_read(host, || {
            self.get_text(&url).map(|(s, b)| {
                if s == 429 {
                    crate::fetch::Attempt::Limited(None)
                } else {
                    crate::fetch::Attempt::Answered((s, b))
                }
            })
        })?;
        // The host has no such name: an answer, not a failure.
        if status == 404 {
            return Ok(None);
        }
        if status != 200 {
            return Err(ce(ErrorCode::InputUnavailable, format!("{url}: status {status}")));
        }
        let v = json::parse(&body).map_err(|e| ce(ErrorCode::InputUnavailable, format!("{url}: {e}")))?;
        let Some(b) = v.get("bindings").and_then(|b| b.get(name)) else { return Ok(None) };
        let Some(class_hash) = b.get("class_hash").and_then(Value::as_str) else { return Ok(None) };
        let since = b.get("since").and_then(Value::as_str).unwrap_or("").to_string();
        let enc = pct(name);
        let describe = doc
            .url("describe", &[("id", enc.as_str())])
            .ok_or_else(|| ce(ErrorCode::MeshDoc, format!("{host} has no describe endpoint")))?;
        let (status, answer) = crate::fetch::patient_read(host, || {
            self.get_text(&describe).map(|(s, b)| {
                if s == 429 {
                    crate::fetch::Attempt::Limited(None)
                } else {
                    crate::fetch::Attempt::Answered((s, b))
                }
            })
        })?;
        if status != 200 {
            return Err(ce(ErrorCode::InputUnavailable, format!("{describe}: status {status}")));
        }
        check_describe_with(&answer, &BTreeMap::new(), &[]).map_err(|e| ce(e.code(), e.to_string()))?;
        let doc_answer = json::parse(&answer).map_err(|e| ce(ErrorCode::Describe, e.to_string()))?;
        let descriptor = match (doc_answer.get("kind").and_then(Value::as_str), doc_answer.get("descriptor")) {
            (Some("class"), Some(d)) => ClassDescriptor::from_value(d).map_err(|e| ce(e.code(), e.to_string()))?,
            _ => return Ok(None),
        };
        if descriptor.hash() != class_hash {
            return Err(ce(ErrorCode::Describe, format!("{describe}: not the class {host} binds")));
        }
        self.hold_parent(name, &descriptor, &doc_answer, depth)?;
        self.ensure_publisher(host)?;
        self.store.put_class(&descriptor.canonical()).map_err(crate::fetch::store_err)?;
        for h in descriptor.methods.values() {
            self.import_descriptor(host, h)?;
        }
        // From the host's own `since`, as its bindings resource says it. A method read by its plain name before its class
        // is bound already, from that same instant, and the store leaves it so.
        self.store.bind_class(name, class_hash, &since).map_err(crate::fetch::store_err)?;
        self.index.hold_name(name, host, &self.now()).map_err(crate::fetch::store_err)?;
        Ok(Some(descriptor))
    }

    fn get_text(&self, url: &str) -> Result<(u16, Vec<u8>), ClientError> {
        self.client.get(url, MAX).map_err(|e| ce(ErrorCode::InputUnavailable, format!("{url}: {e}")))
    }
}

/// The days a class's overrides apply from, as its author writes them (`applies_from`, 16.3), by method, for the answer of
/// a definition: no descriptor holds them but in the bodies. `None` when there is none.
pub(crate) fn days_of(descriptor: &Value) -> Option<Value> {
    let methods = descriptor.get("methods").and_then(Value::as_object)?;
    let days: Vec<(String, Value)> =
        methods.iter().filter_map(|(m, v)| Some((m.clone(), v.get("applies_from")?.clone()))).collect();
    (!days.is_empty()).then_some(Value::Object(days))
}

/// Whether a class descriptor names a parent.
fn members_have_parent(descriptor: &[u8]) -> bool {
    json::parse(descriptor).is_ok_and(|v| v.get("parent").is_some())
}

impl Resolver {
    /// The call `request` denotes (a call, with its arguments typed by the callee's signature),
    /// parsed by this resolver's environment: the names it needs are fetched when allowed. With
    /// `overlay`, that function's descriptor is taken as given (a definition not yet bound).
    pub(crate) fn call_of(
        &self,
        request: &str,
        overlay: Option<(&str, &FunctionDescriptor)>,
    ) -> Result<datumesh_formula::call::Call, Error> {
        let aliases = self.aliases_at(request_asof(request).as_deref());
        let text = aliases.expand_prefix(request);
        let env = Env {
            resolver: self,
            fetched: Cell::new(false),
            unavailable: RefCell::new(None),
            aliases: aliases.clone(),
            asof: request_asof(&text),
            refused: RefCell::new(None),
            overlay: overlay.map(|(n, d)| (n.to_string(), d.clone())),
        };
        match parse_call(&text, &env) {
            Ok(call) => Ok(call),
            Err(e) => {
                if let Some(why) = env.refused.into_inner() {
                    return Err(Error::Request(why));
                }
                if let Some(reply) = env.unavailable.into_inner() {
                    if reply.is_listed() {
                        return Err(listed_error(&reply));
                    }
                    return Err(Error::ForeignUnavailable(reply.detail.unwrap_or_else(|| request.to_string())));
                }
                Err(match e {
                    // Nothing is wrong with the call: this home could not be read, and the text says how.
                    CallError::Env(why) => {
                        Error::Store(format!("{request}: {}", why.strip_prefix("store: ").unwrap_or(&why)))
                    }
                    e => Error::Request(format!("{request}: {}", e.code())),
                })
            }
        }
    }

    /// Parses a request in the call form (see the module documentation).
    pub(crate) fn parse_request(&self, text: &str, aliases: &AliasMap) -> Parse {
        let env = Env {
            resolver: self,
            fetched: Cell::new(false),
            unavailable: RefCell::new(None),
            aliases: aliases.clone(),
            asof: request_asof(text),
            refused: RefCell::new(None),
            overlay: None,
        };
        match parse_call(text, &env) {
            Ok(call) => {
                if call.cell.args.values().any(|a| matches!(a, Arg::Slice)) {
                    return Parse::Plain;
                }
                Parse::Call {
                    rest: call.uri()["cell://".len()..].to_string(),
                    canonical: call_form_of(
                        &call.cell.ns,
                        &call.cell.fn_name,
                        &call.cell.args,
                        call.fn_hash.as_deref(),
                        call.cell.asof.as_deref(),
                    ),
                    resolved: call.resolved,
                    fetched: env.fetched.get(),
                }
            }
            Err(_) => {
                if let Some(why) = env.refused.into_inner() {
                    return Parse::Refused(why);
                }
                if let Some(reply) = env.unavailable.into_inner() {
                    return Parse::Answered(reply);
                }
                if text.contains('(') {
                    Parse::Malformed
                } else {
                    Parse::Plain
                }
            }
        }
    }

    /// A bare name `alias` that the expansion `full` gives, at `asof`: refused when `full` is a class
    /// not under `datumesh.com/std/` (the same rule as a call's bare name, [`Env::alias`]). Names
    /// with a `/` are not bare and pass.
    pub(crate) fn check_bare_class(&self, alias: &str, full: &str, asof: Option<&str>) -> Result<(), Error> {
        if alias.contains('/')
            || full.starts_with("datumesh.com/std/")
            || !datumesh_formula::names::is_function_name(full)
        {
            return Ok(());
        }
        let env = Env {
            resolver: self,
            fetched: Cell::new(false),
            unavailable: RefCell::new(None),
            aliases: self.aliases_at(asof),
            asof: asof.map(str::to_string),
            refused: RefCell::new(None),
            overlay: None,
        };
        match env.bound_class(full, asof) {
            Ok(Some(_)) => Err(Error::Request(bare_class_error(alias, full))),
            Ok(None) => Ok(()),
            Err(e) => Err(Error::Request(e)),
        }
    }

    /// Checks a describe answer from the forward mesh: the class it names is held (fetched, and
    /// bound to its hash), then core's check against what is held (16.8). A failed check is an error.
    fn hold_described(&self, host: &str, answer: &[u8]) -> Result<(), Error> {
        let s = &self.shared;
        let bad = |d: String| Error::Client { code: ErrorCode::Describe.as_str().into(), detail: d };
        let v = json::parse(answer).map_err(|e| bad(e.to_string()))?;
        // A function answer (spec-0.6.0 16.8, `publisher` since 0.6.1): checked by core, against the
        // function's descriptor when it is held; it names no class.
        if v.get("kind").and_then(Value::as_str) == Some("function") {
            let held_fn: Vec<FunctionDescriptor> = v
                .get("fn_hash")
                .and_then(Value::as_str)
                .and_then(|h| s.store.descriptor(h))
                .and_then(|b| FunctionDescriptor::from_json(&b).ok())
                .into_iter()
                .collect();
            // datumesh-http 0.5.3 (H1) adds `order` to a function's describe, outside the descriptor:
            // core's check rejects a member it does not know, so the check is of the answer without it
            // (L6: the order of a positional call comes from the descriptor's signature).
            let checked = match &v {
                Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| k != "order").cloned().collect()).to_jcs(),
                _ => answer.to_vec(),
            };
            check_describe_with(&checked, &BTreeMap::new(), &held_fn)
                .map_err(|e| Error::Client { code: e.code_str().into(), detail: e.to_string() })?;
            return Ok(());
        }
        // The catalogue root (spec-0.7.0 C7, 16.8): the host's domains and its rule. It names no class and no
        // function to check against; it is answered for the host asked, with its domains as a list.
        if v.get("kind").and_then(Value::as_str) == Some("catalog") {
            if v.get("host").and_then(Value::as_str) != Some(host) || !matches!(v.get("domains"), Some(Value::Array(_)))
            {
                return Err(bad(format!("the catalogue of {host} names its host and its domains")));
            }
            return Ok(());
        }
        let class = match v.get("kind").and_then(Value::as_str) {
            Some("class") => v.get("class"),
            Some("object") => v.get("object").and_then(|o| o.get("class")),
            _ => None,
        }
        .and_then(Value::as_str)
        .ok_or_else(|| bad("a describe answer names its class".into()))?
        .to_string();
        let d = s
            .hold_class(host, &class)
            .map_err(|e| client_error(&e))?
            .ok_or_else(|| bad(format!("{class} is not bound at {host}")))?;
        let functions: Vec<FunctionDescriptor> = d
            .methods
            .values()
            .filter_map(|h| s.store.descriptor(h))
            .filter_map(|b| FunctionDescriptor::from_json(&b).ok())
            .collect();
        let held = BTreeMap::from([(class, d)]);
        check_describe_with(answer, &held, &functions)
            .map_err(|e| Error::Client { code: e.code_str().into(), detail: e.to_string() })?;
        Ok(())
    }

    /// Defines a class from its descriptor (JSON, as an author writes it, 16.1) as `name`, under
    /// `local/` only (owner `local.invalid`): `define_class`, `put_class`, `bind_class` from now.
    /// [`crate::Defined::fn_hash`] is the class hash. Since spec-0.5.0. The descriptor is the class file form `publish`
    /// takes (methods as hashes, `{"stored": ..}` or `{"formula": .., "signature": ..}`, an override with an `applies_from` or not; the parent a hash or a bound
    /// class's name), in one step.
    pub fn define_class(&self, name: &str, descriptor: &[u8]) -> Result<crate::Defined, Error> {
        self.define_class_noting(name, descriptor).map(|(d, _)| d)
    }

    /// [`Resolver::define_class`], and the parent when it was given by name: its full name and its class hash.
    ///
    /// A descriptor of hashes only is defined by the library's `define_class`, put and bound as ever. One with inline
    /// methods goes through the library `publish` uses (`datumesh_http::publish::publish_stored_with`, one class line):
    /// the methods, the class and its binds are planned first and written in one transaction, so nothing is bound when
    /// any part fails (CONTRACT-classes-round K7).
    pub(crate) fn define_class_noting(
        &self,
        name: &str,
        descriptor: &[u8],
    ) -> Result<(crate::Defined, Option<(String, String)>), Error> {
        let s = &self.shared;
        let aliases = self.aliases_at(None);
        let full = aliases.expand(name);
        let host = s.config.host.as_str();
        if host_of(&full) != host || !datumesh_formula::names::is_function_name(&full) {
            return Err(Error::Request(format!("{name}: a class is defined under local/ only")));
        }
        // The parent given by a name is looked up among the bound classes and written as its hash (16.2).
        let mut written = descriptor.to_vec();
        let mut parent = None;
        let mut inline = false;
        if let Ok(Value::Object(mut members)) = json::parse(descriptor) {
            for (k, v) in members.iter_mut() {
                if k == "parent" {
                    let Some(p) = v.as_str().filter(|p| !is_hex(p, 64)).map(str::to_string) else { continue };
                    let pfull = aliases.expand(&p);
                    let hash =
                        s.store.resolve_class(&pfull, END).map_err(|e| Error::Store(e.to_string()))?.ok_or_else(
                            || Error::Define(format!("the parent {p} is not a class bound here ({pfull})")),
                        )?;
                    parent = Some((pfull, hash.clone()));
                    *v = Value::String(hash);
                } else if k == "methods" {
                    if let Value::Object(ms) = v {
                        inline = ms.iter().any(|(_, m)| matches!(m, Value::Object(_)));
                    }
                }
            }
            if parent.is_some() {
                written = Value::Object(members).to_jcs();
            }
            // A subclass goes the same way, whatever form its methods have: what its overrides reach in the parent's
            // formulas is defined again with it (16.3, the class layer).
            inline |= members_have_parent(&written);
        }
        let now = s.now();
        if inline {
            return self.define_class_inline(&full, &written, &now).map(|d| (d, parent));
        }
        let def = datumesh_formula::definition::define_class(&full, &written, host, &Callees::new(s), &now)
            .map_err(|e| Error::Define(e.to_string()))?;
        let h = s.store.put_class(&def.bytes).map_err(|e| Error::Store(e.to_string()))?;
        let mut warnings = Vec::new();
        let bound = match s.store.resolve_class(&full, END).map_err(|e| Error::Store(e.to_string()))? {
            Some(x) if x == h => false,
            before => {
                s.store.bind_class(&full, &h, &now).map_err(|e| Error::Store(e.to_string()))?;
                if let Some(old) = before {
                    // The class is bound: a warning that cannot be worked out refuses nothing.
                    warnings = datumesh_http::publish::list_warnings(&*s.store, &full, &old, &def.descriptor)
                        .unwrap_or_else(|e| vec![format!("{full}: whether it still lists objects: {e}")]);
                }
                true
            }
        };
        s.index.hold_name(&full, host, &now)?;
        self.class_changed();
        Ok((crate::Defined { name: full, fn_hash: h, bound, warnings }, parent))
    }

    /// A class was bound: what is in memory goes, the lists kept over computed functions too (a member may have been
    /// reached through the class as it was).
    fn class_changed(&self) {
        let mesh = self.mesh();
        mesh.clear_memo();
        mesh.engine().clear_kept();
    }

    /// A class file with inline methods: one class line to the publish library (the one call that builds the whole
    /// class), then the same index and memo upkeep as a class of hashes.
    fn define_class_inline(&self, full: &str, descriptor: &[u8], now: &str) -> Result<crate::Defined, Error> {
        let s = &self.shared;
        let host = s.config.host.as_str();
        let descriptor = json::parse(descriptor).map_err(|e| Error::Define(e.to_string()))?;
        let line = Value::Object(vec![
            ("class".to_string(), Value::String(full.to_string())),
            ("descriptor".to_string(), descriptor),
        ]);
        let mut text = String::from_utf8_lossy(&line.to_jcs()).into_owned();
        text.push('\n');
        let before = s.store.resolve_class(full, END).map_err(|e| Error::Store(e.to_string()))?;
        // One file for each definition: two requests of one process may define at once.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = s.config.data_dir.join(format!("define-class-{}-{n}.jsonl", std::process::id()));
        std::fs::write(&tmp, text).map_err(|e| Error::Request(e.to_string()))?;
        let out = crate::resolver::publish_local(s, &tmp);
        let _ = std::fs::remove_file(&tmp);
        let published = out.map_err(|e| match e {
            Error::Request(m) => Error::Define(m),
            other => other,
        })?;
        let h = s
            .store
            .resolve_class(full, END)
            .map_err(|e| Error::Store(e.to_string()))?
            .ok_or_else(|| Error::Define(format!("{full}: the class is not bound after its definition")))?;
        s.index.hold_name(full, host, now)?;
        self.class_changed();
        let bound = before.as_deref() != Some(h.as_str());
        // The one line is this library's own: no line of the class file is named.
        let warnings = published.warnings.iter().map(|w| w.replace("(the first: line 1, ", "(the first: ")).collect();
        Ok(crate::Defined { name: full.to_string(), fn_hash: h, bound, warnings })
    }

    /// describe (SPEC 16.8): `id` is a class name, a cell id, an object id, a short id or an
    /// object's key encoding (short names through the alias map). Answered by the mesh over the
    /// local store when it can (a held class, object or cell); else by the forward mesh's describe
    /// endpoint (the host of a name or an encoding, else the configured forward mesh), whose answer
    /// is checked before it is returned. Since spec-0.5.0.
    pub fn describe(&self, id: &str) -> Result<Reply, Error> {
        let s = &self.shared;
        let asof = request_asof(id);
        let full = self.aliases_at(asof.as_deref()).expand(id);
        self.check_bare_class(request_head(id), request_head(&full), asof.as_deref())?;
        let local = self.mesh().describe(&full);
        if local.status != 404 {
            if local.status == 200 && full.contains('(') {
                self.remember_object(&full, &local.body)?;
            }
            return Ok(self.mesh_reply(local, Source::Local));
        }
        // A short id or an object id of an object this machine described by its encoding: the mesh
        // knows objects by their cells only, so the encoding is answered again.
        if is_hex(&full, 64) || is_hex(&full, 12) {
            let encodings = s.index.objects_with(&full)?;
            if let [encoding] = encodings.as_slice() {
                let again = self.mesh().describe(encoding);
                if again.status == 200 {
                    return Ok(self.mesh_reply(again, Source::Local));
                }
            }
        }
        let name = name_of(&full);
        let target = if datumesh_formula::names::is_function_name(name) {
            host_of(name).to_string()
        } else {
            match &s.config.forward_mesh {
                Some(m) => m.clone(),
                None => return Ok(self.mesh_reply(local, Source::Local)),
            }
        };
        if target == s.config.host {
            return Ok(self.mesh_reply(local, Source::Local));
        }
        if let Err(why) = s.may_fetch(&target) {
            let listed = if target == host_of(name) { s.listed_elsewhere(name) } else { None };
            return Ok(match listed {
                Some(listed) => Reply::listed(name, &listed),
                None => Reply::unavailable(why),
            });
        }
        let doc = match s.client.resolve(&target) {
            Ok(d) => d,
            Err(e) => {
                return Ok(match network_failure(&e) {
                    Some(w) => Reply::unavailable(w),
                    None => return Err(client_error(&e)),
                })
            }
        };
        let enc = pct(&full);
        let Some(url) = doc.url("describe", &[("id", enc.as_str())]) else {
            return Err(Error::Client {
                code: ErrorCode::MeshDoc.as_str().into(),
                detail: format!("{target} has no describe endpoint"),
            });
        };
        let (status, body) = match s.client.get(&url, MAX) {
            Ok(x) => x,
            Err(e) => return Ok(transport(&url, e)),
        };
        if status == 200 {
            self.hold_described(&target, &body)?;
            if full.contains('(') {
                self.remember_object(&full, &body)?;
            }
        }
        Ok(Reply::new(status, body, Source::Forwarded { mesh: target }))
    }

    /// [`Resolver::describe`] and, for a function, its tests (datumesh-local 0.4.3, L1): a local
    /// function's own tests, a public function's from its function page. `None` for an answer that
    /// is not a function.
    pub(crate) fn describe_listing(&self, id: &str) -> Result<(Reply, Option<TestsListing>), Error> {
        let reply = self.describe(id)?;
        let kind =
            json::parse(&reply.body).ok().and_then(|v| v.get("kind").and_then(Value::as_str).map(str::to_string));
        if reply.status != 200 || kind.as_deref() != Some("function") {
            return Ok((reply, None));
        }
        let full = self.aliases_at(request_asof(id).as_deref()).expand(id);
        let name = name_of(&full);
        let listing = if host_of(name) == self.shared.config.host {
            let hash = json::parse(&reply.body)
                .ok()
                .and_then(|v| v.get("fn_hash").and_then(Value::as_str).map(str::to_string));
            match hash {
                Some(hash) => self.local_tests_listing(&hash)?,
                None => TestsListing::unread("the answer names no function hash"),
            }
        } else {
            self.public_tests_listing(name)
        };
        Ok((reply, Some(listing)))
    }

    /// The sentence that says a describe's `404` is an unbound name (CONTRACT-round-0.7 R2, SPEC 16.8): the mesh answers
    /// `404` for a name it does not bind (a closed one too), and local says so in words. `None` for any other answer,
    /// an object id's `404` included (the mesh's own).
    pub fn describe_unbound(&self, id: &str, status: u16) -> Option<String> {
        if status != 404 {
            return None;
        }
        let full = self.aliases_at(request_asof(id).as_deref()).expand(id);
        let name = name_of(&full);
        let object = full.contains(['(', '[']) || is_hex(&full, 64) || is_hex(&full, 12);
        if object || !datumesh_formula::names::is_function_name(name) {
            return None;
        }
        Some(format!("E_NAME_UNBOUND: {name} is unbound on this mesh: it is not bound, or it has been closed."))
    }

    /// Remembers the object an answer describes, by its key encoding (for its short id later).
    fn remember_object(&self, encoding: &str, body: &[u8]) -> Result<(), Error> {
        let Ok(v) = json::parse(body) else { return Ok(()) };
        if v.get("kind").and_then(Value::as_str) != Some("object") {
            return Ok(());
        }
        let Some(id) = v.get("object_id").and_then(Value::as_str) else { return Ok(()) };
        self.shared.index.hold_object(id, encoding, &self.shared.now())
    }
}

/// Whether `text` is `n` hex digits.
fn is_hex(text: &str, n: usize) -> bool {
    text.len() == n && text.bytes().all(|b| b.is_ascii_hexdigit())
}
