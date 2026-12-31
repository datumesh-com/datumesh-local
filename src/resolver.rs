//! The resolver: answers, definitions, prefetch and refresh, verification.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use datumesh_core::json::{self, Value};
use datumesh_core::{Arg, ErrorCode, Fault, FunctionDescriptor, Receipt, Request, Scalar, Stopped, Type};
use datumesh_http::client::{Client, ClientConfig, ClientError};
use datumesh_http::{Config as MeshConfig, Mesh};
use datumesh_store::{SqliteOptions, SqliteStore, Store};

use crate::acceptance::{accept_hint, Acceptance};
use crate::alias::{request_asof, request_head, AliasMap};
use crate::checks::{Ask, Said};
use crate::classes::{with_resolved, Parse};
use crate::config::Config;
use crate::fetch::{self, host_of, name_of, network_failure, Gated, Shared, END};
use crate::gate::{is_unrooted, LicenceGate};
use crate::index::{Forwarded, Index};
use crate::key::{key_entries, local_key_document, retired_entries, write_private, MachineKey, RETIRED_KEYS};
use crate::trust;
use crate::{foreign_unavailable_envelope, Error, FOREIGN_UNAVAILABLE_STATUS, LOCAL_LABEL};

/// Where an answer came from.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The local store, without a fetch (a cell held, or evaluated here).
    Local,
    /// Fetched from its host now, imported, and answered from the store.
    Fetched,
    /// Forwarded by the licence gate to this mesh (now, or cached from before): its answer.
    Forwarded {
        /// The mesh.
        mesh: String,
    },
    /// Not held and could not be fetched: `E_FOREIGN_UNAVAILABLE`.
    Unavailable,
    /// Read from a host of plain files (9.10) at its origin, as published.
    Files {
        /// The origin of the files host, `https://<host>`.
        origin: String,
    },
}

/// An answer: the HTTP status and the envelope (SPEC 5.5) exactly as the localhost endpoint
/// serves them, with where it came from and how to label its signer.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// The envelope (canonical JSON).
    pub body: Vec<u8>,
    /// Where it came from.
    pub source: Source,
    /// The signer's label when this machine's key (or a trusted machine key) signed the
    /// receipt: [`LOCAL_LABEL`].
    pub label: Option<String>,
    /// Why, for an answer that is not the cell's (`E_FOREIGN_UNAVAILABLE`'s failure, the
    /// gate's reason to forward).
    pub detail: Option<String>,
    /// The `Link: rel="canonical"` target of an answer about now (the as-of form of the cell,
    /// on `https://<host>/cell/...`, name-based): as the mesh gives it. `None` otherwise.
    pub canonical: Option<String>,
    /// What the checks beside its figure say, when they were asked for ([`Reply::checks`]).
    pub(crate) said: Option<Said>,
}

impl Reply {
    pub(crate) fn new(status: u16, body: Vec<u8>, source: Source) -> Reply {
        Reply { status, body, source, label: None, detail: None, canonical: None, said: None }
    }

    /// The `not_covered` answer of a listed name (spec-0.7.1 S3, 5.5): `E_LISTED_ELSEWHERE` with the mesh that holds
    /// the name's cells and the name, and the detail a client gives (no `detail` member in the envelope).
    pub(crate) fn listed(name: &str, listed: &crate::fetch::Listed) -> Reply {
        let body = Value::Object(vec![
            ("outcome".into(), Value::String("not_covered".into())),
            ("error".into(), Value::String("E_LISTED_ELSEWHERE".into())),
            ("mesh".into(), Value::String(listed.mesh.clone())),
            ("name".into(), Value::String(name.into())),
        ]);
        Reply {
            status: 404,
            body: body.to_jcs(),
            source: Source::Unavailable,
            label: None,
            detail: Some(listed.detail.clone()),
            canonical: None,
            said: None,
        }
    }

    /// Whether this answer is a listed name's refusal (`E_LISTED_ELSEWHERE`).
    pub(crate) fn is_listed(&self) -> bool {
        matches!(json::parse(&self.body), Ok(v) if v.get("error").and_then(Value::as_str) == Some("E_LISTED_ELSEWHERE"))
    }

    /// [`crate::FOREIGN_UNAVAILABLE`], core's envelope.
    pub(crate) fn unavailable(detail: String) -> Reply {
        Reply {
            status: FOREIGN_UNAVAILABLE_STATUS,
            body: foreign_unavailable_envelope(kind_of(&detail)),
            source: Source::Unavailable,
            label: None,
            detail: Some(detail),
            canonical: None,
            said: None,
        }
    }

    /// The reply of a read refused for its rate limit (datumesh-local 0.5.7): `E_RATE_LIMITED`, with the detail
    /// naming the host and the last Retry-After. It is never an absent cell.
    pub(crate) fn refused_read(detail: String) -> Reply {
        Reply {
            status: 429,
            body: br#"{"error":"E_RATE_LIMITED","outcome":"error"}"#.to_vec(),
            source: Source::Local,
            label: None,
            detail: Some(detail),
            canonical: None,
            said: None,
        }
    }

    /// The reply of a failed read: a refused one is `E_RATE_LIMITED` ([`Reply::refused_read`]), any other its code.
    pub(crate) fn client_failure(e: &ClientError) -> Reply {
        if fetch::is_rate_limited(e) {
            Reply::refused_read(e.detail.clone())
        } else {
            Reply::error(e.code, rejection_detail(e))
        }
    }

    pub(crate) fn error(code: ErrorCode, detail: String) -> Reply {
        let r = if code == ErrorCode::NameUnbound {
            datumesh_http::envelope::name_unbound_reply(0)
        } else {
            datumesh_http::envelope::error_reply(code)
        };
        Reply {
            status: r.status,
            body: r.body.to_vec(),
            source: Source::Local,
            label: None,
            detail: Some(detail),
            canonical: None,
            said: None,
        }
    }

    /// The envelope, parsed.
    pub fn envelope(&self) -> Option<Value> {
        json::parse(&self.body).ok()
    }

    /// The envelope's `outcome`.
    pub fn outcome(&self) -> Option<String> {
        self.envelope().and_then(|v| v.get("outcome").and_then(Value::as_str).map(str::to_string))
    }

    /// What the checks beside the figure say (SPEC 16.10), as an envelope's `checks`, when they were asked for
    /// ([`Resolver::get_with_checks`]) and it has a value; for a list those of all its members together, each check once. The
    /// envelope does not have them. Provisional.
    pub fn checks(&self) -> Option<Value> {
        self.said.as_ref().and_then(Said::value)
    }

    /// What a formula that stopped said, when that is the answer (SPEC 5.5, 15.12).
    pub(crate) fn stopped(&self) -> Option<Stopped> {
        self.envelope().as_ref().and_then(stop_of)
    }

    /// The receipt, parsed, when the envelope has one.
    pub fn receipt(&self) -> Option<Receipt> {
        let v = self.envelope()?;
        Receipt::from_value(v.get("receipt")?).ok()
    }
}

/// The stop an envelope carries (5.5): with the fault `E_FORMULA_STOP`, its text and, when it says it, the cell.
pub(crate) fn stop_of(envelope: &Value) -> Option<Stopped> {
    if envelope.get("fault").and_then(Value::as_str) != Some(Fault::Stop.as_str()) {
        return None;
    }
    let stop = envelope.get("stop")?;
    let said = Stopped::new(stop.get("text")?.as_str()?).ok()?;
    match stop.get("cell").and_then(Value::as_str) {
        Some(cell) => said.with_cell(cell).ok(),
        None => Some(said),
    }
}

/// A stop as an envelope's `stop` member.
pub(crate) fn stop_value(said: &Stopped) -> Value {
    let mut m = vec![("text".to_string(), Value::String(said.text.clone()))];
    if let Some(cell) = &said.cell {
        m.push(("cell".into(), Value::String(cell.clone())));
    }
    Value::Object(m)
}

/// The engine's answer that a cell stopped, as an error: what another mesh said, as it said it; else the text, and the
/// canonical call of the cell whose own formula stopped (the owner of this home may see every cell held here).
pub(crate) fn stopped_error(s: &datumesh_engine::Stopped) -> Error {
    if let Some(said) = &s.said {
        return Error::Stopped(said.clone());
    }
    // As `call_form`, in the order of the names (16.7).
    let args: Vec<String> = s
        .cell
        .args
        .iter()
        .map(|(k, a)| match a {
            Arg::Value(v @ (Scalar::String(_) | Scalar::Blob(_))) => {
                format!("{k}: \"{}\"", v.lexical().replace('"', "\"\""))
            }
            Arg::Value(v) => format!("{k}: {}", v.lexical()),
            Arg::Slice => format!("{k}: *"),
        })
        .collect();
    let call = format!("{}/{}({})", s.cell.ns, s.cell.fn_name, args.join(", "));
    match Stopped::new(&s.text).and_then(|said| said.with_cell(&call)) {
        Ok(said) => Error::Stopped(said),
        Err(e) => Error::Client { code: "E_EVAL_UNAVAILABLE".into(), detail: e.to_string() },
    }
}

/// What `get` gives the MCP tool (CONTRACT-build2-part2-read R4): an answer, a plain reference read
/// through `/find` (exact), or the reference's candidates, range refusal or nothing found.
pub(crate) enum Got {
    /// An answer to a call or a cell URI.
    Reply(Reply),
    /// A plain reference that resolved exactly: its answer, with the label and the canonical call
    /// it resolved to.
    Read {
        /// The answer to `call`.
        reply: Reply,
        /// The resolution's label.
        label: String,
        /// The resolution's canonical call.
        call: String,
    },
    /// Several resolutions: the candidates as the find mesh gave them (no value is read).
    Ambiguous(Vec<Value>),
    /// A range, which is refused (`E_RANGE_REFUSED`).
    Range,
    /// Nothing resolved: the find results, as suggestions.
    NotCovered(Vec<Value>),
}

/// A text blob's content, as `get` gives it (CONTRACT-1.7a-text L1).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlobContent {
    /// The content, checked: its SHA-256 and length are the value's, and it is UTF-8.
    Text(String),
    /// Not text, or over the text limit: no content is read.
    NotText,
    /// Text, but its content can't be had here (offline, not held, the mesh unreachable): why.
    Unavailable(String),
    /// Content that disagrees with the value, or is not UTF-8: why.
    Mismatch(String),
}

/// The blob a reply's receipt names: its value's parts, where its content comes from, and the
/// content (see [`BlobContent`]).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlobAnswer {
    /// The SHA-256 of the content, lowercase hex.
    pub sha256: String,
    /// The content's length in bytes, as the value states it.
    pub length: u64,
    /// The media type, as the value states it.
    pub media_type: String,
    /// The host whose `/blob/<sha256>` serves the content (`None` for an unrooted name).
    pub host: Option<String>,
    /// The content, or why there is none.
    pub content: BlobContent,
}

/// What `datumesh run <name>` did.
#[cfg(feature = "python")]
#[derive(Debug)]
pub(crate) enum RunAnswer {
    /// The name is not a Python function (the text to say; exit 2).
    NotPython(String),
    /// The job was evaluated and `rows` rows stored.
    Written { rows: usize, secs: f64, fuel: u64, asof: String },
    /// The table was current: nothing evaluated or stored.
    Current { rows: usize, asof: String },
    /// A fault or a failure: the text after `run <name>: ` (exit 1).
    Failed(String),
}

/// A definition made: the name (full) and the function hash it is bound to.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defined {
    /// The full name.
    pub name: String,
    /// The function hash.
    pub fn_hash: String,
    /// Whether the name was newly bound (false: already bound to this function).
    pub bound: bool,
    /// What the definition did that its author may not have meant, in words: a class whose list of objects
    /// (`extent.objects_from`, 16.1) has lost its recorded values. Never a refusal.
    pub warnings: Vec<String>,
}

/// What a prefetch pulled.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prefetched {
    /// The slice (its URI rest) or function prefetched.
    pub target: String,
    /// Pages fetched.
    pub pages: usize,
    /// Members (cells) seen.
    pub members: usize,
    /// Cells of a computed method's slice left out by its mesh, having no value (`left_out`, 5.6; provisional).
    pub omitted: usize,
    /// Versions newly added to the store.
    pub versions: usize,
    /// Blobs fetched.
    pub blobs: usize,
    /// Function names held (bindings and descriptors).
    pub names: usize,
}

/// What a refresh pulled.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Names whose binding was checked.
    pub names: usize,
    /// Slices fetched again.
    pub slices: usize,
    /// Single cells checked.
    pub cells: usize,
    /// Versions newly added.
    pub versions: usize,
    /// Forwarded answers fetched again.
    pub forwarded: usize,
    /// Failures (what, why); the rest was refreshed.
    pub failed: Vec<(String, String)>,
}

/// A name `find` found (CONTRACT-1.7a L2).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The full name.
    pub name: String,
    /// The function hash it is bound to now (here, or on the mesh asked); a class's class hash.
    pub fn_hash: String,
    /// Held here (false: found on a mesh only).
    pub held: bool,
    /// `function`, `class` or `method`.
    pub kind: String,
    /// The description the mesh or the stored descriptor gives; empty when none.
    pub description: String,
    /// For a function or method found on a mesh: its arguments, (name, type), in order.
    pub args: Vec<(String, String)>,
    /// For a class found on a mesh: its methods (kind `method`), in the mesh's order.
    pub methods: Vec<Found>,
    /// The publisher: the host of the name's namespace (spec-0.6.1, 16.8), the mesh's own member
    /// when it gave one. A domain inside the name is never the publisher.
    pub publisher: String,
    /// For a relayed function found on a mesh: the domain its values come from (the mesh's
    /// `source`). Always apart from the publisher.
    pub source: Option<String>,
    /// Listed by its mesh from another mesh (spec-0.7.1 S3): the mesh holds its description, not its cells.
    pub listed: bool,
    /// For a listed result: the mesh that holds its cells, as the mesh gave it (`https://<host of the name>`).
    pub mesh: Option<String>,
}

/// A place `find` looked (CONTRACT-1.7a L2).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Searched {
    /// `local`, or a mesh's find endpoint (its URL without the query).
    pub place: String,
    /// For a mesh: `ok`, `cached`, `not allowed`, `offline` or `<error code>: <detail>`; `None`
    /// for the local names.
    pub status: Option<String>,
    /// For a mesh that is unavailable (datumesh-local 0.5.2, item 39): whether a retry is worth it. `true`
    /// for a network failure, a timeout or a 5xx; `false` for not allowed, offline, a 4xx and a TLS
    /// failure. `None` for a mesh that answered, and for the local names.
    pub retry: Option<bool>,
}

/// What `find` says when nothing is held for a query and no mesh was unavailable (item 39).
pub const NOTHING_MATCHES: &str = "nothing on this mesh matches; look elsewhere";

/// Whether a failure's text is one a retry may cure (item 39): a network failure or a timeout, or a 5xx.
/// A 4xx, not allowed, offline and a TLS failure are not.
fn transport_retry(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    if t.contains("status 5") {
        return true;
    }
    if t.contains("status 4") || t.contains("not allowed") || t.contains("offline") || t.contains("tls:") {
        return false;
    }
    ["timeout", "timed out", "refused", "dns:", "network:", "io:", "reset", "unreachable"].iter().any(|w| t.contains(w))
}

/// What `find` gave: the names found and the places searched, in the order searched.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindAnswer {
    /// The names found: held here first, then the meshes' in the order asked.
    pub results: Vec<Found>,
    /// `local` first, then each mesh asked or not asked.
    pub searched: Vec<Searched>,
}

impl FindAnswer {
    /// Whether nothing matches and every place searched answered (none unavailable): the definite answer
    /// of item 39, `NOTHING_MATCHES`.
    pub fn nothing_matches(&self) -> bool {
        self.results.is_empty() && self.searched.iter().all(|x| x.retry.is_none())
    }
}

/// An imported receipt kept aside: signed by another machine's local key, not trusted.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quarantined {
    /// The receipt hash.
    pub hash: String,
    /// The signing key's id (the other machine).
    pub key_id: String,
    /// [`crate::UNVERIFIABLE_LABEL`].
    pub label: String,
    /// The receipt.
    pub bytes: Vec<u8>,
}

/// A key rotation made: the key it retired, the key it began, and the instant (CONTRACT-1.8b L4).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rotated {
    /// The key retired (its file is kept as `<key file>.retired-<id>`).
    pub old_key_id: String,
    /// The key now signing.
    pub new_key_id: String,
    /// When the new key began (its `valid_from`, and the old key's `valid_to`).
    pub at: String,
}

/// A cell line published: its call form, its URI and the hash of its receipt.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedCell {
    /// The call form (`<ns>/<fn>(k: v, ...)`, every argument labelled).
    pub call: String,
    /// The cell's URI (`cell://...`, no asof).
    pub uri: String,
    /// The hash of the receipt published for it.
    pub receipt_hash: String,
}

/// What a publish did: its counts (as [`datumesh_http::publish::Published`]) and each cell
/// line in file order.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedCells {
    /// The counts of the publish.
    pub counts: datumesh_http::publish::Published,
    /// The cell lines, in file order.
    pub cells: Vec<PublishedCell>,
}

/// The local resolver (see the crate documentation). Blocking; cheap to share behind an
/// `Arc`.
pub struct Resolver {
    pub(crate) shared: Arc<Shared>,
    aliases: RwLock<Arc<AliasMap>>,
    mesh: RwLock<Mesh>,
    base_url: RwLock<Option<String>>,
    /// The licences the mesh's engine was last given (L4), to give it again only when they change.
    applied: Mutex<Option<BTreeSet<String>>>,
    /// The store's order-number horizon ([`datumesh_store::Store::seq_horizon`]) the memo has caught up with
    /// (0.7.1, the stale read): every stored version at or below it was written before the memo was last
    /// cleared, or told to it. `None`: not known, so the next request clears.
    seen: Mutex<Option<i64>>,
}

impl std::fmt::Debug for Resolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resolver").field("key_id", &self.key_id()).finish_non_exhaustive()
    }
}

/// The megabytes of the home's store that each of its connections keeps in memory once read
/// ([`SqliteOptions::sqlite_cache_mb`]); with SQLite's own 2 MB, lists of 5,000 rows were read from the file over and over.
/// A question reads with one connection at a time.
const STORE_PAGES_MB: usize = 32;
/// The connections to it that stay open when idle, so 64 MB of pages at most, beside what `cache_mb` allows. It bounds
/// these alone: a question that finds none idle opens its own and never waits for one.
const STORE_IDLE: usize = 2;

fn open_store(config: &Config) -> Result<Arc<dyn Store + Send + Sync>, Error> {
    let target =
        config.store.clone().unwrap_or_else(|| config.data_dir.join("store.sqlite").to_string_lossy().into_owned());
    if target.starts_with("postgres://") || target.starts_with("postgresql://") {
        let s = datumesh_store::PgStore::connect(&target).map_err(|e| Error::Store(e.to_string()))?;
        datumesh_store::migrate::apply(&s).map_err(|e| Error::Store(e.to_string()))?;
        return Ok(Arc::new(s));
    }
    let path = target.strip_prefix("sqlite://").unwrap_or(&target);
    let options = SqliteOptions::new().sqlite_cache_mb(STORE_PAGES_MB).max_size(STORE_IDLE);
    let s = SqliteStore::open_with(path, options).map_err(|e| Error::Store(format!("{path}: {e}")))?;
    datumesh_store::migrate::sqlite::apply(&s).map_err(|e| Error::Store(e.to_string()))?;
    Ok(Arc::new(s))
}

/// The most bytes a text blob may have to be returned as text (CONTRACT-1.7a-text L1).
pub(crate) const TEXT_LIMIT: u64 = 65_536;

/// Whether `bytes` are the blob `sha256` of `length` bytes, and valid UTF-8: the text.
fn check_text(bytes: &[u8], sha256: &str, length: u64) -> BlobContent {
    let hash = datumesh_core::sha256_hex(bytes);
    if hash != sha256 {
        return BlobContent::Mismatch(format!("the content hashes to {hash}, not to the value's {sha256}"));
    }
    if bytes.len() as u64 != length {
        return BlobContent::Mismatch(format!("the content is {} bytes, the value states {length}", bytes.len()));
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => BlobContent::Text(text.to_string()),
        Err(_) => BlobContent::Mismatch("the content is not valid UTF-8, under a text media type".into()),
    }
}

pub(crate) fn rejection_detail(e: &ClientError) -> String {
    format!("{}: {}", e.code.as_str(), e.detail)
}

impl Resolver {
    /// Opens the resolver: the machine key (made at first run), the store (migrated), the
    /// index, the alias map, and this machine's key document in the store for `local.invalid`
    /// (this key and the trusted ones).
    pub fn open(config: Config) -> Result<Resolver, Error> {
        Self::open_with_clock(config, Arc::new(datumesh_engine::SystemClock))
    }

    /// As [`Resolver::open`], with `clock` for every "now" the resolver uses: signing, binding
    /// starts (a definition's, a publish line's left out), key rotation, trust and the MCP
    /// endpoint.
    pub fn open_with_clock(
        config: Config,
        clock: Arc<dyn datumesh_engine::Clock + Send + Sync>,
    ) -> Result<Resolver, Error> {
        crate::config::check_host(&config.host)?;
        let key = MachineKey::load_or_create_at(&config.key_file, clock.as_ref())?;
        let store = open_store(&config)?;
        let index = Index::open(&config.data_dir.join("index.sqlite"))?;
        let aliases = AliasMap::load(&config.aliases_file)?.for_host(&config.host);
        let mut cc = ClientConfig::default();
        cc.peers = config.peers.clone();
        cc.allowed = Some(config.allowlist.clone());
        cc.timeout = config.timeout;
        let client = Client::new(cc);
        let gate = LicenceGate::new();
        let acceptance = Acceptance::new(&config.config_dir);
        let offline = AtomicBool::new(config.offline);
        let shared = Arc::new(Shared {
            config,
            clock,
            machine: RwLock::new(Arc::new(key)),
            store,
            client,
            index,
            gate,
            terms: Default::default(),
            acceptance,
            offline,
            files: std::sync::RwLock::new(std::collections::BTreeMap::new()),
            refreshed: std::sync::Mutex::new(std::collections::BTreeMap::new()),
            bindings_read: std::sync::Mutex::new(std::collections::BTreeMap::new()),
            classes: datumesh_http::checks::ClassesThere::new(std::time::Duration::from_secs(60)),
            notes: std::sync::Mutex::new(Vec::new()),
        });
        publish_key_document(&shared)?;
        let r = Resolver {
            mesh: RwLock::new(build_mesh(&shared, &aliases.at(&shared.now()), None)?),
            shared,
            aliases: RwLock::new(Arc::new(aliases)),
            base_url: RwLock::new(None),
            applied: Mutex::new(None),
            seen: Mutex::new(None),
        };
        r.sync_acceptance();
        Ok(r)
    }

    /// What there is to say beside the answer just given, each once in this process: that a mesh which worked a what-if out
    /// follows an older rule for them (5.9, 9.6).
    pub(crate) fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.notes.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// The machine id: the key id of this machine's current key.
    pub fn key_id(&self) -> String {
        self.shared.key().key_id().to_string()
    }

    /// This machine's key document (its host's: this machine's keys, retired ones included) as
    /// verification uses it. Trusted machines' documents are not in it.
    pub fn key_document(&self) -> Vec<u8> {
        self.shared.store.namespace(&self.shared.config.host).ok().flatten().map(|n| n.keydoc).unwrap_or_default()
    }

    /// Rotates this machine's key (`datumesh key rotate`, CONTRACT-1.8b L4): a new key from now;
    /// the old key file is renamed `<key file>.retired-<old id>` (mode kept, never deleted) and
    /// its public entry, with `valid_to` now, is appended to `retired-keys.json`. Refused unless
    /// now is later than the current key's `valid_from`. Receipts from now on are signed by the
    /// new key; the old one verifies up to its `valid_to`.
    pub fn rotate_key(&self) -> Result<Rotated, Error> {
        let s = &self.shared;
        let now = s.now();
        let old = s.key();
        if now.as_str() <= old.valid_from() {
            return Err(Error::Key(format!(
                "rotation at {now} refused: the current key began at {} (a rotation must be later)",
                old.valid_from()
            )));
        }
        let dir = s.config.config_dir.clone();
        // The old public entry, retired at now: recorded before anything moves.
        let mut retired = retired_entries(&dir)?;
        let Value::Object(mut entry) = old.entry() else { unreachable!("a key entry is an object") };
        entry.push(("valid_to".into(), Value::String(now.clone())));
        retired.push(Value::Object(entry));
        write_private(&dir.join(RETIRED_KEYS), &Value::Array(retired).to_jcs())
            .map_err(|e| Error::Key(format!("{RETIRED_KEYS}: {e}")))?;
        // The old key file kept beside the new one.
        let mut kept = s.config.key_file.clone().into_os_string();
        kept.push(format!(".retired-{}", old.key_id()));
        std::fs::rename(&s.config.key_file, &kept)
            .map_err(|e| Error::Key(format!("{}: {e}", kept.to_string_lossy())))?;
        let new = MachineKey::load_or_create_at(&s.config.key_file, s.clock.as_ref())?;
        let new_id = new.key_id().to_string();
        *s.machine.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(new);
        publish_key_document(s)?;
        self.rebuild_mesh()?;
        Ok(Rotated { old_key_id: old.key_id().to_string(), new_key_id: new_id, at: now })
    }

    /// Builds the mesh again (its signing key, its aliases, its links): after a key change.
    fn rebuild_mesh(&self) -> Result<(), Error> {
        let base = self.base_url.read().unwrap_or_else(|p| p.into_inner()).clone();
        let mesh = build_mesh(&self.shared, &self.aliases_at(None), base)?;
        *self.mesh.write().unwrap_or_else(|p| p.into_inner()) = mesh;
        *self.applied.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.sync_acceptance();
        Ok(())
    }

    /// Gives the mesh's engine the licences in force (L4, engine 0.6.1 E1) when they changed since
    /// it was last given. A `licences.json` that cannot be read gives none (refused, not guessed).
    fn sync_acceptance(&self) {
        let set = match self.shared.acceptance.engine_set() {
            Ok(set) => set,
            Err(_) => BTreeSet::from([datumesh_engine::LOCAL_DERIVATION_LICENCE.to_string()]),
        };
        let mut applied = self.applied.lock().unwrap_or_else(|p| p.into_inner());
        if applied.as_ref() != Some(&set) {
            let mesh = self.mesh.read().unwrap_or_else(|p| p.into_inner()).clone();
            mesh.engine().set_accepted_licences(set.clone());
            *applied = Some(set);
        }
    }

    /// The resolver's clock now (a canonical instant).
    /// For a Python function, the line `describe` adds after its answer: the code member of its descriptor (language,
    /// sandbox checksum, source), as stored.
    pub(crate) fn python_code_of(&self, id: &str) -> Option<String> {
        let name = self.expand_name(id);
        let hash = self.shared.store.resolve_name(&name, END).ok().flatten()?;
        let d = FunctionDescriptor::from_json(&self.shared.store.descriptor(&hash)?).ok()?;
        if d.lang != "python" {
            return None;
        }
        let code = Value::Object(vec![
            ("body".into(), Value::String(d.body)),
            ("lang".into(), Value::String(d.lang)),
            (crate::python::SANDBOX_CHECKSUM_MEMBER.into(), Value::String(d.sandbox_checksum.unwrap_or_default())),
        ]);
        Some(String::from_utf8_lossy(&Value::Object(vec![("code".into(), code)]).to_jcs()).into_owned())
    }

    /// A name as the store has it: aliases and `local/` expanded.
    pub(crate) fn expand_name(&self, name: &str) -> String {
        self.aliases_at(None).expand(name.strip_prefix('@').unwrap_or(name))
    }

    pub(crate) fn clock_now(&self) -> String {
        self.shared.now()
    }

    /// The configuration.
    pub fn config(&self) -> &Config {
        &self.shared.config
    }

    /// The store.
    pub fn store(&self) -> &Arc<dyn Store + Send + Sync> {
        &self.shared.store
    }

    /// The mesh (the handlers over the local store), its memo first caught up with the store: when another
    /// process wrote since the last request, the memo is cleared (0.7.1, see `Resolver::catch_up`). Every
    /// read that reaches the engine takes the mesh here.
    pub fn mesh(&self) -> Mesh {
        self.sync_acceptance();
        let mesh = self.mesh_now();
        self.catch_up(&mesh);
        mesh
    }

    /// The mesh as it is, not caught up: for this process's own writes, which tell the mesh of each version
    /// they add and then account for them ([`Resolver::own_writes_told`], [`Resolver::clear_caught_up`]).
    pub(crate) fn mesh_now(&self) -> Mesh {
        self.mesh.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// The stale read (0.7.1, item 1). A long-lived process (`serve`, `mcp`) holds answers in the engine's memo
    /// and the mesh's latest-answer cache; another process sharing the store (a publish, an import) writes
    /// versions this one is not told of. So each request first reads the store's order-number horizon (the
    /// highest version order number, one indexed statement) and compares it with the one the memo caught up
    /// with: if it moved, the memo and the cache are cleared. The engine is then told the horizon
    /// ([`datumesh_engine::Engine::memo_known_through`]), so what the request computes is born no later than it,
    /// and a version written after this check is judged by the lineage check of later reads. This process's own
    /// writes tell the mesh of each version they add and are accounted for without a clear when they are the only
    /// versions since ([`Resolver::own_writes_told`]). A horizon that cannot be read, or is 0
    /// (PostgreSQL: a writer is in flight), clears every time.
    fn catch_up(&self, mesh: &Mesh) {
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        match self.shared.store.seq_horizon() {
            Ok(h) if h > 0 => {
                if *seen != Some(h) {
                    mesh.clear_memo();
                    *seen = Some(h);
                }
                mesh.engine().memo_known_through(h);
            }
            // 0 says nothing (a writer of a PostgreSQL store is in flight, or the store is empty): two of them in a row
            // are not "nothing moved".
            Ok(_) | Err(_) => {
                mesh.clear_memo();
                *seen = None;
            }
        }
    }

    /// After this process wrote versions of `cells` and told the mesh of each (`stored_version_added`): when
    /// the versions recorded since the horizon the memo caught up with are exactly the latest versions of those
    /// cells, the memo knows them all, and the horizon moves without a clear. Otherwise (another process wrote
    /// meanwhile, or the order numbers have gaps) nothing moves, and the next request clears. Order numbers are
    /// unique and, on SQLite, without gaps (the single writer takes max + 1), so the count proves it.
    pub(crate) fn own_writes_told(&self, mesh: &Mesh, cells: &[String]) {
        if cells.is_empty() {
            return;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        let Some(from) = *seen else { return };
        let Ok(to) = self.shared.store.seq_horizon() else { return };
        if to <= from {
            return;
        }
        let n = usize::try_from(to - from).unwrap_or(usize::MAX);
        if n > cells.len() {
            return;
        }
        let ids: Vec<&str> = cells.iter().map(String::as_str).collect();
        let Ok(latest) = self.shared.store.latest_many(&ids) else { return };
        let ours: BTreeSet<i64> = latest.iter().flatten().map(|v| v.seq).filter(|q| *q > from && *q <= to).collect();
        if ours.len() == n {
            *seen = Some(to);
            mesh.engine().memo_known_through(to);
        }
    }

    /// Clears the memo after this process's own writes, caught up: the horizon is read before the clear, so
    /// every version at or below it is behind the clear.
    pub(crate) fn clear_caught_up(&self, mesh: &Mesh) {
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        let h = self.shared.store.seq_horizon().ok().filter(|h| *h > 0);
        mesh.clear_memo();
        *seen = h;
        if let Some(h) = h {
            mesh.engine().memo_known_through(h);
        }
    }

    /// The alias map in use.
    pub fn aliases(&self) -> Arc<AliasMap> {
        self.aliases.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// The alias map as it stands at `asof` (a request's `?asof=`; `None`: now).
    pub(crate) fn aliases_at(&self, asof: Option<&str>) -> AliasMap {
        let now = self.shared.now();
        self.aliases().at(asof.unwrap_or(&now))
    }

    /// Reads the alias map's file again (a refreshed snapshot).
    pub fn reload_aliases(&self) -> Result<(), Error> {
        let m = AliasMap::load(&self.shared.config.aliases_file)?.for_host(&self.shared.config.host);
        let base = self.base_url.read().unwrap_or_else(|p| p.into_inner()).clone();
        let mesh = build_mesh(&self.shared, &m.at(&self.shared.now()), base)?;
        *self.aliases.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(m);
        *self.mesh.write().unwrap_or_else(|p| p.into_inner()) = mesh;
        *self.applied.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.sync_acceptance();
        Ok(())
    }

    /// The base URL the endpoint serves on, when one is served (`serve`): the origin of the
    /// loopback links (CONTRACT-1.8b L7).
    pub(crate) fn loopback_origin(&self) -> Option<String> {
        self.base_url.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Serves the mesh's links under this base URL (`serve`: `http://127.0.0.1:<port>`).
    pub(crate) fn set_base_url(&self, base: Option<String>) -> Result<(), Error> {
        let mesh = build_mesh(&self.shared, &self.aliases_at(None), base.clone())?;
        *self.base_url.write().unwrap_or_else(|p| p.into_inner()) = base;
        *self.mesh.write().unwrap_or_else(|p| p.into_inner()) = mesh;
        // A new mesh has a new engine: it is given the licences in force again (L4), whatever the last one got.
        *self.applied.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.sync_acceptance();
        Ok(())
    }

    /// Whether the resolver is offline.
    pub fn offline(&self) -> bool {
        self.shared.offline.load(Ordering::Acquire)
    }

    /// Goes offline (no fetch at all) or online.
    pub fn set_offline(&self, offline: bool) {
        self.shared.offline.store(offline, Ordering::Release);
    }

    /// Whether held figures are what the recorded cells give (`datumesh recheck`; see [`datumesh_http::recheck`]):
    /// those of `words` (functions or cells), else any. Offline while it runs, since a fetch would write what it brought.
    /// Provisional.
    pub fn recheck(
        &self,
        mut options: datumesh_http::recheck::Options,
        words: &[String],
    ) -> Result<datumesh_http::recheck::Report, Error> {
        let was = self.shared.offline.swap(true, Ordering::AcqRel);
        let checked = (|| {
            let mesh = self.mesh();
            let now = self.shared.now();
            let aliases = self.aliases();
            let words: Vec<String> = words.iter().map(|w| aliases.expand_request(w)).collect();
            options.name(&mesh, &now, &words)?;
            datumesh_http::recheck::check(mesh.engine(), &**mesh.store(), &now, &options)
        })();
        self.shared.offline.store(was, Ordering::Release);
        checked.map_err(Error::Request)
    }

    fn label_of(&self, reply: &mut Reply) {
        let Some(r) = reply.receipt() else { return };
        reply.label = self.signer_label(&r);
    }

    /// The label of a receipt's signer here: this machine's host is [`LOCAL_LABEL`], a trusted
    /// machine's host is `trusted machine <host>` (CONTRACT-1.8b L4); none otherwise.
    pub(crate) fn signer_label(&self, r: &Receipt) -> Option<String> {
        let s = &self.shared;
        if r.signer_host() == s.config.host {
            return Some(LOCAL_LABEL.to_string());
        }
        // An unreadable trust file labels nothing: the receipt verifies or not on its own.
        match trust::trusted(&s.config.config_dir, r.signer_host()) {
            Ok(true) => Some(format!("trusted machine {}", r.signer_host())),
            _ => None,
        }
    }

    pub(crate) fn mesh_reply(&self, r: datumesh_http::envelope::Reply, source: Source) -> Reply {
        let mut reply = Reply::new(r.status, r.body.to_vec(), source);
        reply.canonical = r.canonical;
        self.label_of(&mut reply);
        reply
    }

    /// The answer to `request`: a call (`name(arg: value, ...)`, `name@<hash>(...)`, with
    /// `?asof=`), a cell URI, or the rest of one; short names expanded by the alias map. See
    /// the crate documentation for where answers come from.
    pub fn get(&self, request: &str) -> Result<Reply, Error> {
        self.get_asking(request, Ask::plain(crate::calc::PAGE))
    }

    /// As [`Resolver::get`], the same envelope, with what the checks on the way of the figure say beside it (SPEC 16.10):
    /// [`Reply::checks`]. An answer without a value has none. Provisional.
    pub fn get_with_checks(&self, request: &str) -> Result<Reply, Error> {
        self.get_asking(request, Ask { members: crate::calc::PAGE, checks: true })
    }

    fn get_asking(&self, request: &str, ask: Ask) -> Result<Reply, Error> {
        match self.get_or_refer(request, false, ask)? {
            Got::Reply(reply) | Got::Read { reply, .. } => Ok(reply),
            // Only a reference is answered otherwise, and `references` is off here.
            _ => Err(Error::Request(format!("{request}: not a call or a cell URI"))),
        }
    }

    /// `get` of the MCP tool (CONTRACT-build2-part2-read R4): as [`Resolver::get`], and a plain
    /// reference (no call, no cell URI, such as "John 3:16 in Greek") is resolved through the first
    /// find mesh's `/find` ([`Got`]). A query-string form (`name?key=value`) is refused as a call
    /// (`E_PARSE_URI`) before anything is parsed further, and never sent to `/find`.
    pub(crate) fn get_request(&self, request: &str, ask: Ask) -> Result<Got, Error> {
        self.get_or_refer(request, true, ask)
    }

    fn get_or_refer(&self, request: &str, references: bool, ask: Ask) -> Result<Got, Error> {
        // A quoted canonical date and date(y, m, d) are the dates a call's date argument takes (datumesh-local 0.5.5,
        // items 20 and 24).
        let request: &str = &canonical_dates(request);
        let trimmed = request.trim();
        if !trimmed.starts_with("cell://")
            && !trimmed.contains('(')
            && trimmed.contains('?')
            && request_asof(trimmed).is_none()
        {
            return Err(Error::Client {
                code: "E_PARSE_URI".into(),
                detail: format!("{trimmed}: a query string is not a call; write the call as name(key: value, ...)"),
            });
        }
        // `dm_checks=1` is an endpoint's parameter (16.10), which `serve` takes off: in a request it is as reserved a name as
        // any `dm_` one.
        if datumesh_http::call::split_checks(trimmed).1 {
            let refusal = datumesh_http::envelope::bad_request_reply(datumesh_http::call::reserved_code(trimmed));
            return Ok(Got::Reply(self.mesh_reply(refusal, Source::Local)));
        }
        let aliases = self.aliases_at(request_asof(request).as_deref());
        let text = aliases.expand_prefix(request);
        // An object named inside a key of this machine that is no class bound here: the error names that part, not
        // the whole request.
        for inner in AliasMap::inner_calls(&text) {
            if host_of(&inner) == s_host(self) && self.shared.store.resolve_class(&inner, END).ok().flatten().is_none()
            {
                return Err(Error::Request(format!(
                    "{inner}: no class of that name is bound here (inside a key of {trimmed})"
                )));
            }
        }
        // A page past the first of a slice (`<slice>?page=<n>`, datumesh-local 0.5.3, A3): the slice's own answer,
        // which cuts the page. The call's parse does not take the query, so the request is not parsed as a call.
        if is_slice_page(&text) {
            return Ok(Got::Reply(self.answer(&aliases.expand_request(request), &Cell::new(false), ask)?));
        }
        let parsed = crate::classes::note_prefix(self.parse_request(&text, &aliases), request, &text, &aliases);
        let reply = match parsed {
            Parse::Call { rest, resolved, fetched, .. } => {
                let reply = self.answer(&rest, &Cell::new(fetched), ask)?;
                match resolved {
                    Some(r) => with_resolved(reply, &r),
                    None => reply,
                }
            }
            Parse::Answered(reply) => reply,
            // A call the parse refuses: the mesh's own answer to it, which needs no network.
            Parse::Refused(why) => return Err(Error::Request(why)),
            Parse::Malformed => match canon_refusal(&text) {
                Some(detail) => Reply::error(ErrorCode::CanonName, detail),
                None => {
                    // A call whose name is unbound: read from the files when its host is one (the answer says so).
                    let (source, detail) = self.unbound_source(text.split('(').next().unwrap_or("").trim());
                    let mut reply = self.mesh_reply(self.mesh().cell(&text, None), source);
                    reply.detail = detail;
                    reply
                }
            },
            Parse::Plain if references && !text.trim_start().starts_with("cell://") && !text.contains('(') => {
                return self.reference(trimmed, ask);
            }
            Parse::Plain => self.answer(&aliases.expand_request(request), &Cell::new(false), ask)?,
        };
        Ok(Got::Reply(if ask.checks { self.with_said(reply, request_asof(request).as_deref()) } else { reply }))
    }

    /// The source and the detail of an unbound name's answer. A host of plain files (9.10) gives `Source::Files`, and a
    /// binding that starts later than now (held once imported) says when it starts.
    fn unbound_source(&self, name: &str) -> (Source, Option<String>) {
        let s = &self.shared;
        let host = host_of(name);
        if is_unrooted(host) || !datumesh_formula::names::is_function_name(name) || s.may_fetch(host).is_err() {
            return (Source::Local, None);
        }
        let files = match s.files_host(host) {
            Ok(Some(f)) => f,
            _ => return (Source::Local, None),
        };
        let detail = match s.store.resolve_binding(name, END) {
            Ok(Some(l)) if l.tx.as_str() > s.now().as_str() => {
                Some(format!("E_NAME_UNBOUND: {name} is bound from {}", l.tx))
            }
            // No bindings file (404): the answer names the file and the status.
            _ => s.files_unbound_detail(&files, name),
        };
        (Source::Files { origin: format!("https://{host}") }, detail)
    }

    /// A plain reference read through the first find mesh (R4): its resolution, `exact` read in
    /// this call, `ambiguous` and `range` and `none` (with the find results as suggestions) given
    /// as they are.
    fn reference(&self, text: &str, ask: Ask) -> Result<Got, Error> {
        let answer = self.find_json(&format!("q={}", datumesh_http::client::pct(text)))?;
        let resolution = answer.get("resolution");
        let member =
            |k: &str| resolution.and_then(|r| r.get(k)).and_then(Value::as_str).unwrap_or_default().to_string();
        let list = |v: Option<&Value>, k: &str| match v.and_then(|r| r.get(k)) {
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        Ok(match member("status").as_str() {
            "exact" => {
                let call = member("call");
                if call.is_empty() {
                    return Err(Error::Client {
                        code: "E_INPUT_UNAVAILABLE".into(),
                        detail: format!("{text}: the find mesh's exact resolution names no call"),
                    });
                }
                let label = match member("label") {
                    l if l.is_empty() => call.clone(),
                    l => l,
                };
                let reply = self.get_asking(&call, ask)?;
                Got::Read { reply, label, call }
            }
            "ambiguous" => Got::Ambiguous(list(resolution, "candidates")),
            "range" => Got::Range,
            _ => Got::NotCovered(list(Some(&answer), "results")),
        })
    }

    /// The first find mesh's `GET /find` with `query` (`q=<text>`, or `summary=1`), its answer
    /// parsed. Not allowed, offline, unreachable or not a 200: `E_INPUT_UNAVAILABLE`.
    pub(crate) fn find_json(&self, query: &str) -> Result<Value, Error> {
        let s = &self.shared;
        let unavailable = |detail: String| Error::Client { code: "E_INPUT_UNAVAILABLE".into(), detail };
        let Some(mesh) = s.config.find_meshes.first().cloned() else {
            return Err(unavailable("no find mesh is configured".into()));
        };
        if !s.client.allowed(&mesh) {
            return Err(unavailable(format!("{mesh}: not allowed")));
        }
        if s.offline.load(Ordering::Acquire) {
            return Err(unavailable(format!("{mesh}: offline")));
        }
        let doc = s.client.resolve(&mesh).map_err(|e| client_error(&e))?;
        let place = doc.url("find", &[]).unwrap_or_else(|| format!("https://{mesh}/find")).to_string();
        let url = format!("{place}?{query}");
        let body = match s.client.get(&url, 16 << 20) {
            Err(e) => return Err(unavailable(format!("{url}: {e}"))),
            Ok((200, body)) => body,
            Ok((status, _)) => return Err(unavailable(format!("{url}: status {status}"))),
        };
        json::parse(&body).map_err(|e| unavailable(format!("{url}: {e}")))
    }

    /// The catalogue root of the find mesh (`GET /describe/datumesh.com/catalog`, SPEC 16.8): its domains'
    /// `top` subjects, each `{subject, label, source}` (datumesh-local 0.5.2, item 38).
    pub(crate) fn catalogue_subjects(&self) -> Result<Value, Error> {
        let s = &self.shared;
        let unavailable = |detail: String| Error::Client { code: "E_INPUT_UNAVAILABLE".into(), detail };
        let Some(mesh) = s.config.find_meshes.first().cloned() else {
            return Err(unavailable("no find mesh is configured".into()));
        };
        if !s.client.allowed(&mesh) {
            return Err(unavailable(format!("{mesh}: not allowed")));
        }
        if s.offline.load(Ordering::Acquire) {
            return Err(unavailable(format!("{mesh}: offline")));
        }
        let url = format!("https://{mesh}/describe/datumesh.com/catalog");
        let body = match s.client.get(&url, 16 << 20) {
            Err(e) => return Err(unavailable(format!("{url}: {e}"))),
            Ok((200, body)) => body,
            Ok((status, _)) => return Err(unavailable(format!("{url}: status {status}"))),
        };
        json::parse(&body).map_err(|e| unavailable(format!("{url}: {e}")))
    }

    /// The blob a reply's receipt names (its value is `<sha256>:<length>:<media_type>`), with its
    /// content when it is text within the limit (CONTRACT-1.7a-text L1). `None` for a reply
    /// without a receipt or whose value is not a blob. A text blob is held or fetched from the
    /// answering mesh (the forward mesh when forwarded, else the cell's host), and checked.
    pub fn blob_of(&self, reply: &Reply) -> Result<Option<BlobAnswer>, Error> {
        let Some(r) = reply.receipt() else { return Ok(None) };
        let value = r.value();
        if value.ty() != Type::Blob {
            return Ok(None);
        }
        let mut parts = value.lexical().splitn(3, ':');
        let (Some(sha256), Some(len), Some(media)) = (parts.next(), parts.next(), parts.next()) else {
            return Ok(None);
        };
        let Ok(length) = len.parse::<u64>() else { return Ok(None) };
        let (sha256, media_type) = (sha256.to_string(), media.to_string());
        let host = self.blob_source(reply, &r);
        let content = if media_type.starts_with("text/") && length <= TEXT_LIMIT {
            self.blob_text(host.as_deref(), &sha256, length)?
        } else {
            BlobContent::NotText
        };
        Ok(Some(BlobAnswer { sha256, length, media_type, host, content }))
    }

    /// The mesh a reply's blob comes from: the forward mesh when forwarded, else the host of the
    /// cell's name (`None` for an unrooted name: nothing to fetch from).
    fn blob_source(&self, reply: &Reply, r: &Receipt) -> Option<String> {
        match &reply.source {
            Source::Forwarded { mesh } => Some(mesh.clone()),
            _ => {
                let h = host_of(&r.cell().ns);
                (!is_unrooted(h)).then(|| h.to_string())
            }
        }
    }

    /// The content of a text blob: held, else fetched from `source` (when allowed) and stored;
    /// then checked against its value.
    fn blob_text(&self, source: Option<&str>, sha256: &str, length: u64) -> Result<BlobContent, Error> {
        let s = &self.shared;
        let held = s.store.blob(sha256).map_err(|e| Error::Store(e.to_string()))?;
        let bytes = match held {
            Some(b) => b.into_owned(),
            None => {
                let Some(host) = source else {
                    return Ok(BlobContent::Unavailable("not held here, and no mesh to fetch it from".into()));
                };
                if let Err(why) = s.may_fetch(host) {
                    return Ok(BlobContent::Unavailable(why));
                }
                match s.patient(host, || s.client.blob(host, sha256)) {
                    Ok(b) => {
                        s.store.put_blob(&b).map_err(|e| Error::Store(e.to_string()))?;
                        b
                    }
                    Err(e) if e.code == ErrorCode::BlobMismatch => {
                        return Ok(BlobContent::Mismatch(e.detail.clone()));
                    }
                    Err(e) => {
                        return Ok(BlobContent::Unavailable(
                            network_failure(&e).unwrap_or_else(|| rejection_detail(&e)),
                        ))
                    }
                }
            }
        };
        Ok(check_text(&bytes, sha256, length))
    }

    /// The answer to a cell URI's rest (or a URI, `cell://`), fetching what it needs from its host
    /// when it is not held (`fetched` notes that a fetch happened).
    pub(crate) fn answer(&self, text: &str, fetched: &Cell<bool>, ask: Ask) -> Result<Reply, Error> {
        let s = &self.shared;
        let rest = text.strip_prefix("cell://").unwrap_or(text).to_string();
        let name = name_of(&rest).to_string();
        let host = host_of(&name).to_string();
        let mesh = self.mesh();
        let foreign = !is_unrooted(&host) && datumesh_formula::names::is_function_name(&name);
        if foreign {
            let pin = pin_of(&rest);
            let missing = match &pin {
                Some(p) => s.store.descriptor(p).is_none(),
                None => s.store.resolve_binding(&name, END).map_err(|e| Error::Store(e.to_string()))?.is_none(),
            };
            if missing {
                if let Err(why) = s.may_fetch(&host) {
                    return Ok(Reply::unavailable(why));
                }
                let r = match &pin {
                    Some(p) => s.import_descriptor(&host, p).map(|_| true),
                    None => s.import_name(&name),
                };
                match r {
                    Ok(_) => fetched.set(true),
                    Err(e) => {
                        if let Some(why) = network_failure(&e) {
                            return Ok(Reply::unavailable(why));
                        }
                        if e.code != ErrorCode::NameUnbound {
                            return Ok(crate::files_read::error_reply(&e));
                        }
                    }
                }
            }
        }
        // A host of plain files (9.10) reads its names through the files; its answers say so.
        let files = if foreign && s.may_fetch(&host).is_ok() {
            match s.files_host(&host) {
                Ok(f) => f,
                Err(f) => return Ok(crate::files_read::files_reply(f.code, f.detail)),
            }
        } else {
            None
        };
        let files_source = files.as_ref().map(|f| Source::Files { origin: f.origin() });
        // A slice: its members (C4), a computed method's over the ids its definition lists.
        if rest.contains('*') {
            if let Some(reply) = self.slice_answer(&rest, ask)? {
                return Ok(reply);
            }
        }
        let target = match mesh.resolve(&rest, false) {
            Ok(t) => t,
            Err(_) => {
                // A name not bound as of now: read from the files when the host is one, which the answer says; a binding
                // that starts later says when (the store holds it once imported).
                let mut reply = self.mesh_reply(mesh.cell(&rest, None), files_source.clone().unwrap_or(Source::Local));
                if files_source.is_some() {
                    if let Some(l) = s.store.resolve_binding(&name, END).map_err(|e| Error::Store(e.to_string()))? {
                        let now = s.now();
                        if l.tx.as_str() > now.as_str() {
                            reply.detail = Some(format!("E_NAME_UNBOUND: {name} is bound from {}", l.tx));
                        }
                    }
                }
                return Ok(reply);
            }
        };
        // A read with no asof of a stored cell of a files host that the home does not hold: the name's binding is checked at
        // the host once in a process, and a newer one is taken as `refresh` does, so the cell read is the new function's.
        let target = if files_source.is_some()
            && target.pinned_reference().asof.is_none()
            && target.bound.descriptor.lang == "stored"
            && !s.latest_is_held(target.cell_id()).map_err(Error::Store)?
            && s.may_fetch(&host).is_ok()
            && s.import_name(&name).is_ok()
        {
            mesh.resolve(&rest, false).unwrap_or(target)
        } else {
            target
        };
        if let Some(f) = s.index.forwarded(target.rest())? {
            let mut reply = Reply::new(f.status, f.body, Source::Forwarded { mesh: f.mesh });
            reply.detail = Some("forwarded by the licence gate (cached)".into());
            return Ok(reply);
        }
        let stored = target.bound.descriptor.lang == "stored";
        if foreign && stored {
            let id = target.cell_id().to_string();
            let requested = target.pinned_reference().asof;
            if !s.latest_is_held(&id).map_err(Error::Store)? {
                if let Err(why) = s.may_fetch(&host) {
                    return Ok(Reply::unavailable(why));
                }
                let mut reference = target.pinned_reference();
                reference.asof = None;
                // Read as of an instant, the cell is the one of the function bound then (a files host may have rebound it
                // since): the reference is pinned to it.
                if files_source.is_some() && requested.is_some() {
                    reference.fn_hash = Some(target.cell.fn_hash.clone());
                }
                let f = match s.fetch_cell(&host, &reference) {
                    Ok(f) => f,
                    Err(e) => {
                        return Ok(match network_failure(&e) {
                            Some(why) => Reply::unavailable(why),
                            None => crate::files_read::error_reply(&e),
                        })
                    }
                };
                match f.answer.receipt.as_ref() {
                    Some(r) => {
                        let (imported, _) = fetch::with_ctx(|| {
                            s.import_receipt(r, true, None)?;
                            s.import_blob(&host, r)
                        });
                        if let Err(e) = imported {
                            return Ok(match network_failure(&e) {
                                Some(why) => Reply::unavailable(why),
                                None => crate::files_read::error_reply(&e),
                            });
                        }
                        s.index.clear_as_of(&id)?;
                        mesh.stored_version_added(&id);
                        self.own_writes_told(&mesh, std::slice::from_ref(&id));
                        fetched.set(true);
                    }
                    // A withdrawn latest version: stored as the version it is, with no value (R1).
                    None => match f.answer.withdrawn.as_ref() {
                        Some(w) => {
                            if let Err(e) = s.import_withdrawal(w) {
                                return Ok(match network_failure(&e) {
                                    Some(why) => Reply::unavailable(why),
                                    None => crate::files_read::error_reply(&e),
                                });
                            }
                            mesh.stored_version_added(&id);
                            self.own_writes_told(&mesh, std::slice::from_ref(&id));
                            fetched.set(true);
                        }
                        // The host's answer without a receipt (not_covered, unlicensed, ...).
                        None => {
                            return Ok(Reply::new(f.status, f.body, files_source.clone().unwrap_or(Source::Fetched)))
                        }
                    },
                }
            }
            // A read as of an instant the store holds no version for: the mesh's answer for it, its receipt checked and
            // held (the store takes versions only later than its latest, so an older one is not stored, R1).
            if let Some(at) = requested.as_deref() {
                if s.store.version_asof(&id, at).map_err(|e| Error::Store(e.to_string()))?.is_none() {
                    if let Err(why) = s.may_fetch(&host) {
                        return Ok(Reply::unavailable(why));
                    }
                    let mut reference = target.pinned_reference();
                    if files_source.is_some() {
                        reference.fn_hash = Some(target.cell.fn_hash.clone());
                    }
                    let f = match s.fetch_cell(&host, &reference) {
                        Ok(f) => f,
                        Err(e) => {
                            return Ok(match network_failure(&e) {
                                Some(why) => Reply::unavailable(why),
                                None => crate::files_read::error_reply(&e),
                            })
                        }
                    };
                    if let Some(r) = f.answer.receipt.as_ref() {
                        let (imported, _) = fetch::with_ctx(|| s.import_receipt(r, false, None));
                        if let Err(e) = imported {
                            return Ok(match network_failure(&e) {
                                Some(why) => Reply::unavailable(why),
                                None => crate::files_read::error_reply(&e),
                            });
                        }
                    }
                    return Ok(Reply::new(f.status, f.body, files_source.clone().unwrap_or(Source::Fetched)));
                }
            }
            // A cell held in the home is the home's answer, even of a files host (its documents are kept there too).
            let source = match &files_source {
                Some(s) if fetched.get() => s.clone(),
                Some(_) => Source::Local,
                None if fetched.get() => Source::Fetched,
                None => Source::Local,
            };
            return Ok(self.mesh_reply(mesh.cell(&rest, None), source));
        }
        // A computed cell of a host of plain files: the host's own computed receipt when the folder holds one (route 2,
        // part (a); it carries the lineage, and is the host's answer, checked against its key document). A cell the
        // folder holds no version of is evaluated here, as a foreign computed cell is.
        if foreign && !stored && files_source.is_some() {
            // The host's receipt of it held in the home answers with no request, as a held stored cell does (`refresh`
            // or a cold read renews it).
            if target.asof().is_none() {
                if let Some(files) = &files {
                    if let Some(body) = s.held_computed(files, target.cell_id(), &target.cell.fn_hash) {
                        return Ok(Reply::new(200, body, files_source.clone().unwrap_or(Source::Fetched)));
                    }
                }
            }
            if let Err(why) = s.may_fetch(&host) {
                return Ok(Reply::unavailable(why));
            }
            if let Ok(f) = s.fetch_cell(&host, &target.pinned_reference()) {
                if let Some(r) = f.answer.receipt.as_ref() {
                    if r.cell().fn_hash == target.cell.fn_hash {
                        let (imported, _) = fetch::with_ctx(|| s.import_receipt(r, false, None));
                        if imported.is_ok() {
                            // The lineage comes with it, so the receipt verifies offline.
                            if let Ok(Some(files)) = s.files_host(&host) {
                                if let Err(f) = s.files_import_lineage(&files, r) {
                                    return Ok(crate::files_read::files_reply(f.code, f.detail));
                                }
                            }
                            if target.asof().is_none() {
                                if let Ok(hash) = s.store.put_receipt(&datumesh_http::publish::receipt_json(r)) {
                                    s.keep_computed(&host, target.cell_id(), target.rest(), &hash);
                                }
                            }
                            return Ok(Reply::new(f.status, f.body, files_source.clone().unwrap_or(Source::Fetched)));
                        }
                    }
                }
            }
        }
        self.evaluate_here(&mesh, &target, &rest, fetched)
    }

    /// Evaluates the cell `target` (rest `rest`) here, or answers the local stored cell: the evaluation and the keeping of
    /// what it computes that every read of a computed name goes through, whether `get` asks or `datumesh run` does.
    pub(crate) fn evaluate_here(
        &self,
        mesh: &Mesh,
        target: &datumesh_http::call::Target,
        rest: &str,
        fetched: &Cell<bool>,
    ) -> Result<Reply, Error> {
        let s = &self.shared;
        // Evaluated here (or a local stored cell): foreign inputs fetched, inputs gated, and the slices a
        // read needs fetched first and kept when the evaluation answers (item 12).
        let (answered, kept) = datumesh_engine::kept_at_limit(|| {
            crate::fetch::with_eval_at(target.asof().map(str::to_string), || s.evaluating(|| mesh.cell(rest, None)))
        });
        let (reply, ctx) = match answered {
            Ok(answered) => answered,
            Err(stop) => return Ok(stop.into_reply()),
        };
        for c in &ctx.added {
            mesh.stored_version_added(c);
        }
        self.own_writes_told(mesh, &ctx.added);
        if let Some(why) = ctx.unlicensed {
            let mut r = Reply::new(403, datumesh_http::envelope::unlicensed(), Source::Local);
            r.detail = Some(why);
            return Ok(r);
        }
        // L4 (NotAccepted): the engine refuses a computation whose restricted input licences are not all
        // accepted (engine 0.6.1, EngineError::NotAccepted). The mesh answers that as E_EVAL_UNAVAILABLE and
        // keeps no detail, so the refusal is recognised here: the same `unlicensed` answer the gate gives.
        // A read the mesh refused for its rate limit is never an absent cell: the evaluation that read it fails with
        // `E_RATE_LIMITED`, whatever the engine made of the missing input (datumesh-local 0.5.7).
        if let Some(why) = ctx.rate_limited.clone() {
            return Ok(Reply::refused_read(why));
        }
        let engine_refusal = json::parse(&reply.body)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(|e| e == "E_EVAL_UNAVAILABLE"))
            .unwrap_or(false);
        if engine_refusal && !ctx.restricted.is_empty() {
            let accepted = s.acceptance.engine_set()?;
            let mut missing: Vec<&String> = ctx.restricted.iter().filter(|l| !accepted.contains(*l)).collect();
            missing.sort();
            if !missing.is_empty() {
                let why = format!(
                    "licence inheritance (SPEC 8.5) refuses {}: not accepted: {}; {}",
                    cell_uri(&target.cell),
                    missing.iter().map(|l| l.as_str()).collect::<Vec<_>>().join(", "),
                    missing.iter().map(|l| accept_hint(l.as_str())).collect::<Vec<_>>().join("; ")
                );
                let mut r = Reply::new(403, datumesh_http::envelope::unlicensed(), Source::Local);
                r.detail = Some(why);
                return Ok(r);
            }
        }
        if let Some(why) = ctx.refused {
            // A local name (a formula here) reading a declared restricted computation: no
            // declaration of its own, so it is refused here, not forwarded (CONTRACT-1.8b L3).
            if is_unrooted(host_of(&target.cell.ns)) {
                let mut r = Reply::new(403, datumesh_http::envelope::unlicensed(), Source::Local);
                r.detail = Some(why);
                return Ok(r);
            }
            return self.forward(target, why);
        }
        if let Some(why) = ctx.unavailable {
            return Ok(Reply::unavailable(why));
        }
        if let (Some(e), Some(o)) = (ctx.remote, reply.outcome()) {
            if o == "error" {
                return Ok(crate::files_read::error_reply(&e));
            }
        }
        let source = if fetched.get() || !ctx.added.is_empty() { Source::Fetched } else { Source::Local };
        let mut reply = self.mesh_reply(reply, source);
        if let Some(r) = reply.receipt() {
            if r.signer_host() == s.config.host && !r.inputs().is_empty() {
                s.index.answered(r.hash(), &r.cell().id(), &s.now())?;
            }
        }
        // A Python function (stage P1): the fault's or the failure's detail. (Every other row of the table the evaluation
        // computed was answered and stored by the same engine request: `datumesh_engine::also_computed`, 0.7.1.)
        let over = |fuel| match target.asof() {
            Some(_) => fetch::past_over_the_limit(fuel),
            None => fetch::over_the_limit(fuel, kept),
        };
        if let Some(d) = ctx.limit.filter(|_| engine_refusal).map(over).or(ctx.py_detail) {
            reply.detail = Some(d);
        }
        Ok(reply)
    }

    /// Forwards a request the gate refused to the configured mesh; its answer is kept.
    fn forward(&self, target: &datumesh_http::call::Target, why: String) -> Result<Reply, Error> {
        let s = &self.shared;
        let Some(mesh) = s.config.forward_mesh.clone() else {
            let mut r = Reply::new(403, datumesh_http::envelope::unlicensed(), Source::Local);
            r.detail = Some(format!("{why}; no forward mesh is configured"));
            return Ok(r);
        };
        if let Err(w) = s.may_fetch(&mesh) {
            return Ok(Reply::unavailable(w));
        }
        // The publisher's key document (its declarations) brought up to date, as for a
        // prefetch: what the forwarded answer is checked and kept against.
        if let Err(e) = s.ensure_publisher(host_of(&target.cell.ns)) {
            if let Some(w) = network_failure(&e) {
                return Ok(Reply::unavailable(w));
            }
        }
        let mut req = Request::new(target.cell_id(), target.asof()).map_err(|e| Error::Request(format!("{e:?}")))?;
        if let Some(p) = &target.pin {
            req = req.with_pin(p).map_err(|e| Error::Request(format!("{e:?}")))?;
        }
        let f = match s.follow_job(&mesh, || {
            fetch::patient_read(&mesh, || {
                let f = s.client.cell(&mesh, target.rest(), &req)?;
                Ok(if f.status == 429 {
                    fetch::Attempt::Limited(f.answer.retry_after_seconds)
                } else {
                    fetch::Attempt::Answered(f)
                })
            })
        }) {
            Ok(f) => f,
            Err(e) => {
                return Ok(match network_failure(&e) {
                    Some(w) => Reply::unavailable(w),
                    None => crate::files_read::error_reply(&e),
                })
            }
        };
        if f.status == 200 {
            s.index.put_forwarded(
                &Forwarded {
                    rest: target.rest().to_string(),
                    mesh: mesh.clone(),
                    status: f.status,
                    body: f.body.clone(),
                    cell_id: target.cell_id().to_string(),
                },
                &s.now(),
            )?;
            // Kept in the store too (verified again there), for export and verification.
            if let Some(r) = f.answer.receipt.as_ref() {
                let _ = s.import_receipt(r, false, None);
            }
        }
        let mut reply = Reply::new(f.status, f.body, Source::Forwarded { mesh });
        reply.detail = Some(why);
        Ok(reply)
    }

    /// Defines a formula function `name` (a full or short name) with `source` and
    /// `signature` (a JSON signature with `order`), bound from now. Its callees are as bound
    /// now (foreign ones fetched when not held). A function under a rooted namespace whose
    /// inputs name an unrooted one is refused ([`Error::UnrootedInput`]).
    pub fn define_formula(&self, name: &str, source: &str, signature: &Value) -> Result<Defined, Error> {
        self.define_formula_at(name, source, signature, None, None)
    }

    /// [`Resolver::define_formula`] with `tests` (CONTRACT-build2-part3 E6): a JSON array of tests of
    /// the function, each `{call, expect, asof?, inputs?}` (`call` names the function; `expect` is a
    /// plain literal typed by its return type, or `{"fault": code}`). Checked before anything is
    /// bound: a refused test refuses the definition, and nothing is defined. The tests are kept with
    /// the function's hash (E5); they are not run here.
    pub fn define_formula_with_tests(
        &self,
        name: &str,
        source: &str,
        signature: &Value,
        tests: &Value,
    ) -> Result<Defined, Error> {
        self.define_formula_at(name, source, signature, None, Some(tests))
    }

    /// [`Resolver::define_formula`], bound from `start` (a publish line's `bound`) rather than now,
    /// with the tests given, if any.
    fn define_formula_at(
        &self,
        name: &str,
        source: &str,
        signature: &Value,
        start: Option<&str>,
        tests: Option<&Value>,
    ) -> Result<Defined, Error> {
        let s = &self.shared;
        let aliases = self.aliases_at(None);
        let name = aliases.expand(name.strip_prefix('@').unwrap_or(name));
        // A prefix alias in the source (`@ecb/fx_rate`) is expanded first: the hash is that of the full name. A
        // function of this machine is written `local/f(`, `@local/f(` or `local.invalid/f(`, as in calc (item 24).
        let (source, expanded) = aliases.expand_source_noting(&crate::calc::expand_local(source));
        let now = s.now();
        let start = start.unwrap_or(&now).to_string();
        let callees = Callees::new(s);
        let bare = aliases.bare();
        let define = || datumesh_formula::definition::define_function(&name, &source, signature, &bare, &callees, &now);
        let defined = match define() {
            Err(datumesh_formula::DefineError::Formula(e)) if e.code == datumesh_formula::Code::Unbounded => {
                let read = datumesh_formula::read_names(&source).unwrap_or_default();
                let names = read.iter().filter_map(|n| match n.strip_prefix('@') {
                    Some(a) => bare.get(a).map(String::as_str),
                    None => Some(n.as_str()),
                });
                if callees.hold_lists(names)? {
                    define()
                } else {
                    Err(e.into())
                }
            }
            other => other,
        };
        let def = match defined {
            Ok(d) => d,
            Err(e) => {
                // A callee under an unrooted host that is neither this machine's nor trusted here.
                if let Some(input) = callees.untrusted.take() {
                    return Err(Error::UntrustedInput { function: name, input });
                }
                let text = crate::calc::local_hint(&e.to_string());
                // An alias written with a `/` that went through a prefix entry to a name nothing binds
                // is an alias that resolves to nothing: `E_FORMULA_ALIAS`, naming both (15.7).
                if text.contains("E_FORMULA_UNRESOLVED") {
                    if let Some(why) = crate::alias::unresolved_alias(&text, &expanded) {
                        return Err(Error::Define(format!("E_FORMULA_ALIAS: {why}")));
                    }
                }
                return Err(Error::Define(text));
            }
        };
        check_rooting(&name, &def.descriptor)?;
        let kept = match tests {
            Some(t) => Some(self.normalize_tests(&name, &def.descriptor, t)?),
            None => None,
        };
        let defined = self.bind(&name, &def.bytes, &def.fn_hash, &start)?;
        if let Some(list) = kept {
            let bytes: Vec<Vec<u8>> = list.iter().map(|t| t.to_jcs()).collect();
            self.shared.index.put_tests(&defined.fn_hash, &bytes, &now)?;
        }
        Ok(defined)
    }

    /// Defines a stored function `name` with `signature`, bound from now.
    pub fn define_stored(&self, name: &str, signature: &Value) -> Result<Defined, Error> {
        let name = self.aliases_at(None).expand(name.strip_prefix('@').unwrap_or(name));
        let d = FunctionDescriptor::from_value(&fetch::stored_descriptor(signature))
            .map_err(|e| Error::Define(e.to_string()))?;
        let now = self.shared.now();
        self.bind(&name, &d.canonical(), &d.hash(), &now)
    }

    /// Defines a Python function `name`: the descriptor `{code: {body: <source>, lang: python, sandbox_checksum: <the one
    /// sandbox this build knows>}, inputs, signature}`, bound from now. Every input must be a bound function. The
    /// component is not needed to define.
    #[cfg(feature = "python")]
    pub(crate) fn define_python(
        &self,
        name: &str,
        source: &str,
        signature: &Value,
        inputs: &[String],
    ) -> Result<Defined, Error> {
        let aliases = self.aliases_at(None);
        let mut full: Vec<String> = Vec::new();
        for i in inputs {
            let n = aliases.expand(i.strip_prefix('@').unwrap_or(i));
            if self.shared.store.resolve_name(&n, END).map_err(|e| Error::Store(e.to_string()))?.is_none() {
                return Err(Error::Define(format!(
                    "--input {i}: {n} is not a bound function; define or import it first"
                )));
            }
            full.push(n);
        }
        full.sort();
        full.dedup();
        let descriptor = Value::Object(vec![
            (
                "code".into(),
                Value::Object(vec![
                    ("body".into(), Value::String(source.to_string())),
                    ("lang".into(), Value::String("python".into())),
                    (crate::python::SANDBOX_CHECKSUM_MEMBER.into(), Value::String(crate::python::sandbox_ref())),
                ]),
            ),
            ("inputs".into(), Value::Array(full.into_iter().map(Value::String).collect())),
            ("signature".into(), signature.clone()),
        ]);
        self.define(name, &descriptor.to_jcs())
    }

    /// `datumesh run <name>`: runs a Python function's job on purpose. The job is evaluated through `get`, the code path a
    /// reading takes, so the rows stored are the ones a `get` stores: a row of the table already stored is asked for (it is
    /// answered from the store when the table is current, and the table is evaluated again when an input has changed);
    /// without a stored row a cell the table cannot hold is asked for, which evaluates the body and stores every row.
    #[cfg(feature = "python")]
    pub(crate) fn run_python(&self, name: &str) -> Result<RunAnswer, Error> {
        let full = self.expand_name(name);
        let store = &self.shared.store;
        let not_python = || RunAnswer::NotPython(format!("run: {name} is not a Python function"));
        let Some(fn_hash) = store.resolve_name(&full, END).map_err(|e| Error::Store(e.to_string()))? else {
            return Ok(not_python());
        };
        let Some(d) = store.descriptor(&fn_hash).and_then(|b| FunctionDescriptor::from_json(&b).ok()) else {
            return Ok(not_python());
        };
        let Some((ns, fn_name)) = full.rsplit_once('/') else { return Ok(not_python()) };
        if d.lang != "python" {
            return Ok(not_python());
        }
        let names: Vec<String> = d.order.clone().unwrap_or_else(|| d.signature.args.keys().cloned().collect());
        let open = Value::Object(vec![
            ("args".into(), Value::Object(names.iter().map(|n| (n.clone(), Value::String("*".into()))).collect())),
            ("fn".into(), Value::String(fn_name.to_string())),
            ("fn_hash".into(), Value::String(fn_hash.clone())),
            ("ns".into(), Value::String(ns.to_string())),
        ]);
        let slice = datumesh_core::Slice::from_value(&open).map_err(|e| Error::Request(format!("slice: {e}")))?;
        let held = |me: &Resolver| -> Result<Vec<datumesh_core::Cell>, Error> {
            me.shared.store.computed_cells(&slice, END, 1_000_000).map_err(|e| Error::Store(e.to_string()))
        };
        // The cell the evaluation is asked through: a row the table holds (its recorded reads decide whether the table is
        // current, as for any get), else, with no row held, one of the types' own: the evaluation computes and keeps the
        // whole table whichever cell it is asked through, and the answer for this cell is not used.
        let args = match held(self)?.into_iter().next() {
            Some(c) => c.args,
            None => {
                let mut a = datumesh_core::Args::new();
                for (k, decl) in &d.signature.args {
                    let text = match decl.ty {
                        Type::String => "",
                        Type::Boolean => "false",
                        Type::Date => "1000-01-01",
                        Type::Instant => "1000-01-01T00:00:00.000000Z",
                        Type::Year => "1000",
                        Type::Month => "1000-01",
                        _ => "0",
                    };
                    let v = Scalar::from_lexical(decl.ty, text)
                        .map_err(|e| Error::Request(format!("run: no cell to ask for of {name}: {k}: {e}")))?;
                    a.insert(k.clone(), Arg::Value(v));
                }
                a
            }
        };
        let call = call_form_of(ns, fn_name, &args, None, None);
        let mesh = self.mesh();
        let target = mesh.resolve(&call, false).map_err(|e| Error::Request(format!("run: {name}: {e:?}")))?;
        let _ = crate::python::take_report();
        let began = std::time::Instant::now();
        let reply = self.evaluate_here(&mesh, &target, &call, &Cell::new(false))?;
        let secs = began.elapsed().as_secs_f64();
        let report = crate::python::take_report();
        let asof = |me: &Resolver| -> String {
            held(me)
                .ok()
                .and_then(|cells| cells.first().map(|c| c.id()))
                .and_then(|id| me.shared.store.computed_asof(&id, END).ok().flatten())
                .map(|v| v.asof)
                .unwrap_or_else(|| me.clock_now())
        };
        let kept = " (no rows written; the fault is kept until an input changes)";
        Ok(match report {
            Some(r) => match r.result {
                crate::python::RunResult::Table(rows) => {
                    RunAnswer::Written { rows, secs, fuel: r.fuel, asof: asof(self) }
                }
                crate::python::RunResult::Fault(code, detail) => RunAnswer::Failed(format!("{code}: {detail}{kept}")),
                crate::python::RunResult::Failure(text) => RunAnswer::Failed(text),
            },
            None if reply.outcome().as_deref() == Some("ok") => {
                RunAnswer::Current { rows: held(self)?.len(), asof: asof(self) }
            }
            None => match reply.detail.clone() {
                // A fault kept from an earlier run: answered again without evaluating.
                Some(d) if d.starts_with("E_PY_") => RunAnswer::Failed(format!("{d}{kept}")),
                Some(d) => RunAnswer::Failed(d),
                None => RunAnswer::Failed(String::from_utf8_lossy(&reply.body).into_owned()),
            },
        })
    }

    /// Defines a function from a descriptor (JSON) as `name`, bound from now: the rooting
    /// rule checked on its `inputs`.
    pub fn define(&self, name: &str, descriptor: &[u8]) -> Result<Defined, Error> {
        let name = self.aliases_at(None).expand(name.strip_prefix('@').unwrap_or(name));
        let d = FunctionDescriptor::from_json(descriptor).map_err(|e| Error::Define(e.to_string()))?;
        check_rooting(&name, &d)?;
        let now = self.shared.now();
        self.bind(&name, &d.canonical(), &d.hash(), &now)
    }

    pub(crate) fn bind(&self, name: &str, bytes: &[u8], fn_hash: &str, now: &str) -> Result<Defined, Error> {
        let defined = self.bind_new(name, bytes, fn_hash, now)?;
        if defined.bound {
            self.clear_caught_up(&self.mesh_now());
        }
        Ok(defined)
    }

    /// [`Resolver::bind`] for a name made from its own body (a calculation's): what is in memory stays, since nothing
    /// before the binding can have read the name, and no cell changes.
    pub(crate) fn bind_new(&self, name: &str, bytes: &[u8], fn_hash: &str, now: &str) -> Result<Defined, Error> {
        let s = &self.shared;
        if !datumesh_formula::names::is_function_name(name) {
            // A segment that is not a canonical name (an uppercase letter in a DNS segment, a DNS
            // name as the last segment, spec-0.6.1 2.3) is E_CANON_NAME.
            return Err(Error::Define(match datumesh_core::lexical::check_function_name(name, "$") {
                Err(e) if e.code() == ErrorCode::CanonName => {
                    let local = if name.contains('/') {
                        String::new()
                    } else {
                        format!("; a function of this machine is written local/{name}")
                    };
                    format!("E_CANON_NAME: {name} is not a full function name{local}")
                }
                _ => format!("{name} is not a full function name"),
            }));
        }
        let h = s.store.put_descriptor(bytes).map_err(|e| Error::Store(e.to_string()))?;
        debug_assert_eq!(h, fn_hash);
        let bound = match s.store.resolve_binding(name, END).map_err(|e| Error::Store(e.to_string()))? {
            Some(b) if b.fn_hash == h => false,
            _ => {
                s.store.bind_name(name, &h, now).map_err(|e| Error::Store(e.to_string()))?;
                true
            }
        };
        s.index.hold_name(name, host_of(name), now)?;
        Ok(Defined { name: name.to_string(), fn_hash: h, bound, warnings: Vec::new() })
    }

    /// Publishes local functions and stored cells (`define` plus `put_version`), under
    /// `local/` only: a JSON lines file in the format of `datumesh-mesh publish-stored`
    /// (function, formula and cell lines; names may be short). Cells are signed with this
    /// machine's key.
    pub fn publish(&self, path: &Path) -> Result<datumesh_http::publish::Published, Error> {
        self.publish_cells(path).map(|p| p.counts)
    }

    /// As [`Resolver::publish`], and each cell line published with its call form, URI and
    /// receipt hash, in file order ([`PublishedCells`]).
    pub fn publish_cells(&self, path: &Path) -> Result<PublishedCells, Error> {
        let s = &self.shared;
        let host = s.config.host.clone();
        let text = std::fs::read_to_string(path).map_err(|e| Error::Request(format!("{}: {e}", path.display())))?;
        let aliases = self.aliases_at(None);
        let mut kept = String::new();
        let mut formulas = Vec::new();
        let mut names = Vec::new();
        let mut cells = Vec::new();
        let mut unread = datumesh_http::publish::UnreadMembers::default();
        // No line defines anything: what is in memory survives, each version being told.
        let mut cells_only = true;
        let now = s.now();
        for (i, line) in text.lines().enumerate() {
            // A line that is not kept leaves an empty one, so that the publish library counts the lines as the file does.
            if line.trim().is_empty() {
                kept.push('\n');
                continue;
            }
            let v = json::parse(line.as_bytes()).map_err(|e| Error::Request(format!("line {}: {e}", i + 1)))?;
            let Value::Object(mut m) = v else {
                return Err(Error::Request(format!("line {}: not an object", i + 1)));
            };
            // A line is a function or a formula, not both: with a formula it is a formula line.
            if m.iter().any(|(k, _)| k == "formula") {
                m.retain(|(k, _)| k != "function");
            }
            // What is not read is taken out here, and told once for the whole file: the publish library sees no formula line.
            let mut v = Value::Object(m);
            unread
                .take(&mut v, || format!("line {}", i + 1))
                .map_err(|e| Error::Request(format!("line {}: {e}", i + 1)))?;
            let Value::Object(mut m) = v else { continue };
            let mut formula = None;
            for (k, x) in m.iter_mut() {
                cells_only &= !matches!(k.as_str(), "function" | "formula" | "class");
                let full = match (k.as_str(), &*x) {
                    ("function" | "formula" | "class", Value::String(n)) => Some(aliases.expand(n)),
                    _ => None,
                };
                if let Some(full) = full {
                    if host_of(&full) != host {
                        return Err(Error::Request(format!("line {}: {full}: publish is under local/ only", i + 1)));
                    }
                    if k == "formula" {
                        formula = Some(full.clone());
                    } else if k == "function" {
                        names.push(full.clone());
                    }
                    *x = Value::String(full);
                }
                if k == "cell" {
                    if let Value::Object(cm) = x {
                        for (ck, cx) in cm.iter_mut() {
                            if ck == "fn" {
                                let full = aliases.expand(cx.as_str().unwrap_or(""));
                                if host_of(&full) != host {
                                    return Err(Error::Request(format!(
                                        "line {}: {full}: publish is under local/ only",
                                        i + 1
                                    )));
                                }
                                *cx = Value::String(full);
                            }
                        }
                    }
                }
            }
            let v = Value::Object(m);
            // L5: a cell this machine would sign under a restricted licence is not published, one's own private row excepted.
            if let Some(l) = v.get("licence").and_then(Value::as_str) {
                if !crate::acceptance::may_record(l) {
                    return Err(crate::acceptance::not_publishable(l));
                }
            }
            if let Some(name) = formula {
                // Rule A (CONTRACT-1.8b H1, L): a start left out is now, and an earlier one is refused
                // before anything is written.
                let start = v.get("bound").and_then(Value::as_str).map_or_else(|| now.clone(), str::to_string);
                if start < now {
                    return Err(Error::StartBeforeNow { name, start, now: now.clone() });
                }
                formulas.push((name, v, start));
                kept.push('\n');
                continue;
            }
            if v.get("cell").is_some() {
                cells.push(v.clone());
            }
            kept.push_str(&String::from_utf8_lossy(&v.to_jcs()));
            kept.push('\n');
        }
        // Blob files are relative to the published file: the kept lines are written beside it (copy
        // nothing, point there), directly, since a rename from the data directory fails when the two
        // are on different file systems (EXDEV).
        let tmp = if path.parent().is_some_and(|p| p != s.config.data_dir) {
            path.with_file_name(format!(".datumesh-publish-{}.jsonl", std::process::id()))
        } else {
            s.config.data_dir.join(format!("publish-{}.jsonl", std::process::id()))
        };
        std::fs::write(&tmp, kept).map_err(|e| Error::Request(e.to_string()))?;
        let out = publish_local(s, &tmp);
        let _ = std::fs::remove_file(&tmp);
        let mut published = out?;
        published.warnings.splice(0..0, unread.warnings());
        for n in &names {
            s.index.hold_name(n, &host, &s.now())?;
        }
        // Formulas after the stored functions they may read.
        for (name, v, start) in &formulas {
            let src = v.get("source").and_then(Value::as_str).unwrap_or("");
            let sig = v.get("signature").cloned().unwrap_or(Value::Null);
            if self.define_formula_at(name, src, &sig, Some(start), None)?.bound {
                published.functions += 1;
            }
        }
        // Not caught up here: the versions just written are this process's own, told below.
        let mesh = self.mesh_now();
        let mut published_cells = Vec::new();
        let mut told: Vec<String> = Vec::new();
        // The index rows of the cells (`hold_cell`) go in one transaction per `INDEX_GROUP` cells, and the lookups
        // the publish already answers are made once: the name's binding at the cell's tx (as the last cell's), and
        // whether the name is bound at all (once a name).
        let mut held_group: Vec<crate::index::HeldCell> = Vec::with_capacity(INDEX_GROUP.min(cells.len()));
        let mut bound_names: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        let mut last_binding: Option<(String, String, Option<String>)> = None;
        for c in cells {
            let Some(name) = c.get("cell").and_then(|x| x.get("fn")).and_then(Value::as_str) else { continue };
            // A line without a tx was recorded at the clock of the publish: its version is the cell's latest.
            let tx = c.get("tx").and_then(Value::as_str).unwrap_or(END);
            let fn_hash = match &last_binding {
                Some((n, t, h)) if n == name && t == tx => h.clone(),
                _ => {
                    let h = self.shared.store.resolve_name(name, tx).ok().flatten();
                    last_binding = Some((name.to_string(), tx.to_string(), h.clone()));
                    h
                }
            };
            let Some(fn_hash) = fn_hash else { continue };
            let Some((ns, fn_name)) = name.rsplit_once('/') else { continue };
            let cell =
                datumesh_core::Cell { ns: ns.to_string(), fn_name: fn_name.to_string(), fn_hash, args: args_of(&c) };
            let id = cell.id();
            if let Some(version) = self.shared.store.version_asof(&id, tx).ok().flatten() {
                published_cells.push(PublishedCell {
                    call: call_form(&cell),
                    uri: cell_uri(&cell),
                    receipt_hash: version.receipt_hash,
                });
            }
            let bound = *bound_names
                .entry(name.to_string())
                .or_insert_with(|| self.shared.store.resolve_name(name, END).ok().flatten().is_some());
            if bound {
                held_group.push(crate::index::HeldCell {
                    cell_id: id.clone(),
                    host: host.clone(),
                    rest: fetch::cell_rest(&cell),
                    slice: None,
                });
                if held_group.len() >= INDEX_GROUP {
                    s.index.hold_cells(&held_group, &s.now())?;
                    held_group.clear();
                }
            }
            mesh.stored_version_added(&id);
            if cells_only && told.len() < TOLD_AT_MOST {
                told.push(id);
            }
        }
        if !held_group.is_empty() {
            s.index.hold_cells(&held_group, &s.now())?;
        }
        if cells_only && told.len() < TOLD_AT_MOST {
            self.own_writes_told(&mesh, &told);
        } else {
            self.clear_caught_up(&mesh);
        }
        Ok(PublishedCells { counts: published, cells: published_cells })
    }

    /// The latest version of a cell line's cell, as its receipt's value and asof (the table import's unchanged check,
    /// CONTRACT-table-import.md T3). None when the cell has no version or the name is unbound.
    pub(crate) fn latest_version_of(&self, line: &Value) -> Option<(String, String)> {
        let name = line.get("cell")?.get("fn")?.as_str()?;
        let fn_hash = self.shared.store.resolve_name(name, END).ok().flatten()?;
        let (ns, fn_name) = name.rsplit_once('/')?;
        let cell =
            datumesh_core::Cell { ns: ns.to_string(), fn_name: fn_name.to_string(), fn_hash, args: args_of(line) };
        let version = self.shared.store.version_asof(&cell.id(), END).ok().flatten()?;
        let bytes = self.shared.store.receipt(&version.receipt_hash)?;
        let receipt = json::parse(&bytes).ok()?;
        let value = crate::files::receipt_value(&receipt)?;
        let asof = receipt.get("asof")?.as_str()?.to_string();
        Some((value, asof))
    }

    /// The signature of the function a name is bound to now (its descriptor's `signature`), None when unbound
    /// (CONTRACT-table-import.md T9.8: a name bound to another signature is refused, never rebound).
    pub(crate) fn bound_signature(&self, name: &str) -> Option<Value> {
        let fn_hash = self.shared.store.resolve_name(name, END).ok().flatten()?;
        let descriptor = self.shared.store.descriptor(&fn_hash)?;
        json::parse(&descriptor).ok()?.get("signature").cloned()
    }

    /// The lineage of a cell as nested envelopes (`/explain`, depth-bounded), from the store.
    pub fn explain(&self, request: &str, depth: Option<usize>) -> Result<Reply, Error> {
        let aliases = self.aliases_at(request_asof(request).as_deref());
        let rest = match self.parse_request(&aliases.expand_prefix(request), &aliases) {
            Parse::Answered(reply) => return Ok(reply),
            Parse::Refused(why) => return Err(Error::Request(why)),
            Parse::Call { rest, .. } => rest,
            Parse::Malformed | Parse::Plain => {
                let text = aliases.expand_request(request);
                text.strip_prefix("cell://").unwrap_or(&text).to_string()
            }
        };
        let mut path = format!("/explain/{}", crate::serve::encode_path(&rest));
        if let Some(d) = depth {
            path.push(if rest.contains('?') { '&' } else { '?' });
            path.push_str(&format!("depth={d}"));
        }
        let (status, body) = crate::serve::oneshot(&self.mesh(), &path)?;
        let mut reply = Reply::new(status, body, Source::Local);
        self.label_of(&mut reply);
        Ok(reply)
    }

    /// Names held here whose name contains `query` (case-insensitive), as [`Resolver::find_in`]
    /// gives them.
    pub fn find(&self, query: &str, remote: bool) -> Result<Vec<Found>, Error> {
        Ok(self.find_in(query, remote)?.results)
    }

    /// Finds `query`: the names held here whose name contains it (case-insensitive); then, when
    /// none are held or `remote` is true, the find endpoint of each configured mesh (`find_meshes`,
    /// and the forward mesh with `remote`), one request each. An answer is kept 24 hours in the
    /// index; a mesh that is not allowed, is offline or fails is listed in `searched` and asks
    /// nothing more (CONTRACT-1.7a L2).
    pub fn find_in(&self, query: &str, remote: bool) -> Result<FindAnswer, Error> {
        let s = &self.shared;
        let q = query.to_lowercase();
        let mut results = Vec::new();
        for (name, _) in s.index.names()? {
            if name.to_lowercase().contains(&q) {
                if let Some(b) = s.store.resolve_binding(&name, END).map_err(|e| Error::Store(e.to_string()))? {
                    // A catalogued calculation (`calc`) shows its formula; any other, its descriptor's.
                    let description = match s.index.catalogue(&name)? {
                        Some((_, formula)) => formula,
                        None => self.description_of(&b.fn_hash)?,
                    };
                    results.push(Found {
                        publisher: host_of(&name).to_string(),
                        name,
                        fn_hash: b.fn_hash,
                        held: true,
                        listed: false,
                        mesh: None,
                        kind: "function".into(),
                        description,
                        args: Vec::new(),
                        methods: Vec::new(),
                        source: None,
                    });
                } else if let Some(c) =
                    s.store.resolve_class_binding(&name, END).map_err(|e| Error::Store(e.to_string()))?
                {
                    let description = self.description_of(&c.class_hash)?;
                    results.push(Found {
                        publisher: host_of(&name).to_string(),
                        name,
                        fn_hash: c.class_hash,
                        held: true,
                        listed: false,
                        mesh: None,
                        kind: "class".into(),
                        description,
                        args: Vec::new(),
                        methods: Vec::new(),
                        source: None,
                    });
                }
            }
        }
        let mut searched = vec![Searched { place: "local".into(), status: None, retry: None }];
        if results.is_empty() || remote {
            let mut meshes = s.config.find_meshes.clone();
            if let Some(f) = s.config.forward_mesh.as_ref().filter(|_| remote) {
                if !meshes.contains(f) {
                    meshes.push(f.clone());
                }
            }
            for mesh in &meshes {
                let (place, status, retry, found) = self.ask_find(mesh, query, &q)?;
                searched.push(Searched { place, status: Some(status), retry });
                for f in found {
                    if !results.iter().any(|r: &Found| r.name == f.name) {
                        results.push(f);
                    }
                }
            }
        }
        Ok(FindAnswer { results, searched })
    }

    /// The description the stored descriptor (a function's or a class's) gives, or empty.
    fn description_of(&self, hash: &str) -> Result<String, Error> {
        let s = &self.shared;
        let bytes = match s.store.descriptor(hash) {
            Some(b) => Some(b.into_owned()),
            None => s.store.class(hash).map_err(|e| Error::Store(e.to_string()))?,
        };
        Ok(bytes
            .and_then(|b| json::parse(&b).ok())
            .and_then(|v| v.get("description").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_default())
    }

    /// Asks `mesh`'s find endpoint for `query` (`key`: the lowercased query, the cache's key):
    /// the place searched, its status, and the names it gave.
    fn ask_find(
        &self,
        mesh: &str,
        query: &str,
        key: &str,
    ) -> Result<(String, String, Option<bool>, Vec<Found>), Error> {
        let s = &self.shared;
        let fallback = format!("https://{mesh}/find");
        if !s.client.allowed(mesh) {
            return Ok((fallback, "not allowed".into(), Some(false), Vec::new()));
        }
        if s.offline.load(Ordering::Acquire) {
            return Ok((fallback, "offline".into(), Some(false), Vec::new()));
        }
        let now = s.now();
        if let Some(hit) = s.index.find_cached(mesh, key)? {
            if within_a_day(&hit.at, &now) {
                if let Ok(found) = parse_find(&hit.body, &s.config.peers) {
                    return Ok((hit.url, "cached".into(), None, found));
                }
            }
        }
        let doc = match s.client.resolve(mesh) {
            Ok(doc) => doc,
            Err(e) => {
                let status = rejection_detail(&e);
                let retry = transport_retry(&status);
                return Ok((fallback, status, Some(retry), Vec::new()));
            }
        };
        let place = doc.url("find", &[]).unwrap_or_else(|| fallback.clone()).to_string();
        let url = format!("{place}?q={}", datumesh_http::client::pct(query));
        let body = match s.client.get(&url, 16 << 20) {
            Err(e) => {
                // The transport's text, without the URL (a query's words are not a failure's).
                let status = format!("E_INPUT_UNAVAILABLE: {url}: {e}");
                let retry = transport_retry(&e);
                return Ok((place, status, Some(retry), Vec::new()));
            }
            Ok((200, body)) => body,
            Ok((status, _)) => {
                let text = format!("E_INPUT_UNAVAILABLE: {url}: status {status}");
                return Ok((place, text, Some(transport_retry(&format!("status {status}"))), Vec::new()));
            }
        };
        match parse_find(&body, &s.config.peers) {
            Ok(found) => {
                s.index.put_find(mesh, key, &place, &body, &now)?;
                Ok((place, "ok".into(), None, found))
            }
            Err(why) => Ok((place, format!("E_INPUT_UNAVAILABLE: {url}: {why}"), Some(false), Vec::new())),
        }
    }

    /// Verifies a receipt (SPEC 10.1) with this machine's keys: the store's key documents
    /// (this machine's own for `local.invalid`), at level `recomputed` with the engine as the
    /// resolver. The result as JSON (`ok`, `level`, `code`, `hash`, ...).
    pub fn verify(&self, receipt: &[u8]) -> Value {
        // A withdrawal has no value to recompute (SPEC 10.1): its level is `signed`.
        // L3 (datumesh-local 0.5.1): a stored or relayed receipt (no inputs) is checked by its signature
        // only, which is `signed`; the value is recomputed (step 7) only for a computed one.
        let parsed = json::parse(receipt).ok();
        let withdrawal = parsed.as_ref().is_some_and(|v| v.get("withdrawn").is_some());
        let no_inputs =
            parsed.as_ref().and_then(|v| v.get("inputs")).is_none_or(|i| matches!(i, Value::Array(a) if a.is_empty()));
        // 0.7.1 item 8: a computed receipt of a Python function this build cannot run (no `python` feature) cannot be
        // recomputed (step 7 parses its descriptor): it is checked by its signature, at `signed`, and never said to be
        // recomputed.
        let unrunnable = parsed
            .as_ref()
            .and_then(|v| v.get("cell")?.get("fn_hash")?.as_str().map(str::to_string))
            .and_then(|h| self.shared.store.descriptor(&h))
            .is_some_and(|d| crate::files_read::unparsed_python_hash(&d).is_some());
        let v = self.mesh().verify(receipt, withdrawal || no_inputs || unrunnable, None);
        json::parse(&v.body).unwrap_or(Value::Null)
    }

    /// The receipts kept aside at import: signed by another machine's local key that is not
    /// trusted here.
    pub fn quarantined(&self) -> Result<Vec<Quarantined>, Error> {
        Ok(self
            .shared
            .index
            .quarantined()?
            .into_iter()
            .map(|(hash, key_id, bytes)| Quarantined { hash, key_id, label: crate::UNVERIFIABLE_LABEL.into(), bytes })
            .collect())
    }

    /// Prefetches `target`: a slice (a call or URI with `*` for open arguments) of a foreign
    /// stored function, its pages (each member's receipt checked and imported), descriptors
    /// and keys; or a function name (its binding, descriptor and key document); or one cell.
    /// `page` is the page size asked for (the mesh's default when `None`); `blobs` fetches
    /// the content of blob values too (one request each).
    pub fn prefetch(&self, target: &str, page: Option<usize>, blobs: bool) -> Result<Prefetched, Error> {
        let s = &self.shared;
        let asof = request_asof(target);
        let text = self.aliases_at(asof.as_deref()).expand_request(target);
        self.check_bare_class(request_head(target), request_head(&text), asof.as_deref())?;
        let rest = text.strip_prefix("cell://").unwrap_or(&text).to_string();
        let name = name_of(&rest).to_string();
        let host = host_of(&name).to_string();
        let mut out = Prefetched { target: rest.clone(), ..Default::default() };
        if is_unrooted(&host) {
            return Err(Error::Request(format!("{name} is local: nothing to prefetch")));
        }
        if let Err(why) = s.may_fetch(&host) {
            return Err(match s.listed_elsewhere(&name) {
                Some(listed) => Error::ListedElsewhere { mesh: listed.mesh, name: name.clone(), detail: listed.detail },
                None => Error::ForeignUnavailable(why),
            });
        }
        if s.import_name(&name).map_err(|e| client_error(&e))? {
            out.names = 1;
        } else {
            return Err(Error::Client { code: "E_NAME_UNBOUND".into(), detail: name });
        }
        if rest == name {
            return Ok(out);
        }
        if !rest.contains('*') {
            let r = self.get(&rest)?;
            out.members = usize::from(r.receipt().is_some());
            return Ok(out);
        }
        let mesh = self.mesh();
        let t = mesh.resolve(&rest, true).map_err(|e| Error::Request(format!("{rest}: {e:?}")))?;
        let slice_rest = t.rest().to_string();
        self.pull_slice(&host, &slice_rest, &t, page, blobs, &mut out)?;
        s.index.hold_slice(&slice_rest, &host, out.members, &s.now())?;
        out.target = slice_rest;
        Ok(out)
    }

    fn pull_slice(
        &self,
        host: &str,
        slice_rest: &str,
        t: &datumesh_http::call::Target,
        page: Option<usize>,
        blobs: bool,
        out: &mut Prefetched,
    ) -> Result<(), Error> {
        let s = &self.shared;
        let mesh = self.mesh();
        let open: Vec<String> =
            t.reference.args.iter().filter(|(_, a)| matches!(a, Arg::Slice)).map(|(k, _)| k.clone()).collect();
        // A host of plain files has no mesh document and no `slice` endpoint: its members file is read, as `get` does.
        if let Some(files) = s.files_host(host).map_err(|f| client_error(&crate::files_read::client_err(f)))? {
            return self.pull_files_slice(host, slice_rest, t, &files, blobs, out);
        }
        let doc = s.patient(host, || s.client.resolve(host)).map_err(|e| client_error(&e))?;
        let first = doc.url("slice", &[("cell", slice_rest)]).ok_or_else(|| Error::Client {
            code: "E_MESH_DOC".into(),
            detail: format!("{host} has no slice endpoint"),
        })?;
        let mut url = match page {
            Some(n) => format!("{first}{}limit={n}", if first.contains('?') { '&' } else { '?' }),
            None => first,
        };
        let mut after: Option<BTreeMap<String, Scalar>> = None;
        let mut seen = 0usize;
        loop {
            let f = fetch::patient_read(host, || {
                let f = s.client.slice_page(host, slice_rest, Some(&url), after.clone())?;
                Ok(if f.status == 429 {
                    fetch::Attempt::Limited(f.answer.retry_after_seconds)
                } else {
                    fetch::Attempt::Answered(f)
                })
            });
            let f = f.map_err(|e| match network_failure(&e) {
                Some(w) => Error::ForeignUnavailable(w),
                None => client_error(&e),
            })?;
            out.pages += 1;
            let body = json::parse(&f.body).unwrap_or(Value::Null);
            let Some(p) = f.answer.page.as_ref() else {
                // The code and the detail as the body has them: E_FORMULA_UNBOUNDED (5.6) is a formula's, not core's.
                let said = |k: &str| body.get(k).and_then(Value::as_str);
                let why = said("detail").unwrap_or(f.answer.outcome.as_str());
                return Err(Error::Client {
                    code: said("error").unwrap_or("E_INPUT_UNAVAILABLE").to_string(),
                    detail: format!("{slice_rest}: {why}"),
                });
            };
            // What a computed method's page left out (5.6), added up over the pages.
            let left = body.get("left_out").and_then(|o| o.get("count")).and_then(Value::as_number_text);
            out.omitted += left.and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
            let mut told = Vec::new();
            // A computed method's member is a receipt held, not a version of a stored cell.
            let stored = t.bound.descriptor.lang == "stored";
            let (r, _) = fetch::with_ctx(|| -> Result<(), ClientError> {
                for m in &p.members {
                    let Some(r) = m.receipt.as_ref() else { continue };
                    seen += 1;
                    if s.import_receipt(r, stored, Some(slice_rest))? {
                        out.versions += 1;
                        mesh.stored_version_added(&r.cell().id());
                        told.push(r.cell().id());
                    }
                    if blobs && s.import_blob(host, r)? {
                        out.blobs += 1;
                    }
                }
                Ok(())
            });
            self.own_writes_told(&mesh, &told);
            r.map_err(|e| client_error(&e))?;
            match (&p.next, p.members.last().and_then(|m| m.receipt.as_ref())) {
                (Some(next), Some(last)) => {
                    let key: BTreeMap<String, Scalar> = open
                        .iter()
                        .filter_map(|k| match last.cell().args.get(k) {
                            Some(Arg::Value(v)) => Some((k.clone(), v.clone())),
                            _ => None,
                        })
                        .collect();
                    after = Some(key);
                    url = next.clone();
                }
                // A page with no member and a `next` (5.6): the list goes on, after the same member.
                (Some(next), None) if *next != url => url = next.clone(),
                (Some(_), None) => {
                    return Err(Error::Client {
                        code: "E_ENVELOPE".into(),
                        detail: format!("{slice_rest}: a page with no member names itself as the next"),
                    })
                }
                (None, _) => break,
            }
        }
        out.members = seen;
        Ok(())
    }

    /// A slice of a files host: its members file is read for the members that take the pattern, then each one's
    /// versions and receipts are fetched (checked against the host's keys) and held.
    fn pull_files_slice(
        &self,
        host: &str,
        slice_rest: &str,
        t: &datumesh_http::call::Target,
        files: &crate::files_read::FilesHost,
        blobs: bool,
        out: &mut Prefetched,
    ) -> Result<(), Error> {
        let s = &self.shared;
        let mesh = self.mesh();
        let name = format!("{}/{}", t.reference.ns, t.reference.fn_name);
        let fn_hash = s
            .store
            .resolve_binding(&name, "9999-12-31T23:59:59.999999Z")
            .map_err(|e| Error::Request(format!("{name}: {e}")))?
            .map(|b| b.fn_hash)
            .ok_or_else(|| Error::Client { code: "E_NAME_UNBOUND".into(), detail: name.clone() })?;
        let pattern: datumesh_engine::SlicePattern = t
            .reference
            .args
            .iter()
            .map(|(k, a)| {
                (
                    k.clone(),
                    if let Arg::Value(v) = a {
                        datumesh_engine::Pattern::Value(v.clone())
                    } else {
                        datumesh_engine::Pattern::Open
                    },
                )
            })
            .collect();
        let keep = crate::fetch::slice_keep(&name, &fn_hash, &pattern);
        let receipts =
            s.files_members_where(files, &name, &keep).map_err(|f| client_error(&crate::files_read::client_err(f)))?;
        out.pages += 1;
        let mut cells: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut told = Vec::new();
        let (r, _) = fetch::with_ctx(|| -> Result<(), ClientError> {
            for r in &receipts {
                cells.insert(r.cell().id());
                if s.import_receipt(r, true, Some(slice_rest))? {
                    out.versions += 1;
                    mesh.stored_version_added(&r.cell().id());
                    told.push(r.cell().id());
                }
                if blobs && s.import_blob(host, r)? {
                    out.blobs += 1;
                }
            }
            Ok(())
        });
        self.own_writes_told(&mesh, &told);
        r.map_err(|e| client_error(&e))?;
        out.members = cells.len();
        Ok(())
    }

    /// Re-pulls the latest versions of what is held: names' bindings, prefetched slices
    /// (their pages again), single cells (through `/versions` where the host lists it, else
    /// their envelope now), and forwarded answers; then reloads the alias map.
    pub fn refresh(&self) -> Result<Refreshed, Error> {
        let s = &self.shared;
        let mut out = Refreshed::default();
        if self.offline() {
            return Err(Error::ForeignUnavailable("offline: the resolver is offline".into()));
        }
        let mesh = self.mesh();
        // The discovery documents of a files host are fetched at once, and its names' bindings read again.
        let mut hosts: Vec<String> = s.index.names()?.into_iter().map(|(_, h)| h).collect();
        hosts.extend(s.index.cells()?.into_iter().map(|c| c.host));
        hosts.sort();
        hosts.dedup();
        for host in hosts.iter().filter(|h| !is_unrooted(h) && s.may_fetch(h).is_ok()) {
            let _ = s.files_host_fetched_now(host);
        }
        s.refreshed.lock().unwrap_or_else(|p| p.into_inner()).clear();
        s.bindings_read.lock().unwrap_or_else(|p| p.into_inner()).clear();
        s.classes.clear();
        for (name, host) in s.index.names()? {
            if is_unrooted(&host) || s.may_fetch(&host).is_err() {
                continue;
            }
            out.names += 1;
            if let Err(e) = s.import_name(&name) {
                out.failed.push((name, rejection_detail(&e)));
            }
        }
        let slices = s.index.slices()?;
        for (rest, host) in &slices {
            let t = match mesh.resolve(rest, true) {
                Ok(t) => t,
                Err(e) => {
                    out.failed.push((rest.clone(), format!("{e:?}")));
                    continue;
                }
            };
            let mut p = Prefetched::default();
            match self.pull_slice(host, rest, &t, None, false, &mut p) {
                Ok(()) => {
                    out.slices += 1;
                    out.versions += p.versions;
                    s.index.hold_slice(rest, host, p.members, &s.now())?;
                }
                Err(e) => out.failed.push((rest.clone(), e.to_string())),
            }
        }
        for c in s.index.cells()? {
            if c.slice.is_some() || is_unrooted(&c.host) || s.may_fetch(&c.host).is_err() {
                continue;
            }
            out.cells += 1;
            match self.refresh_cell(&c) {
                Ok(n) => out.versions += n,
                Err(e) => out.failed.push((c.rest.clone(), e.to_string())),
            }
        }
        // Computed outputs held from files hosts: read again.
        for (host, rest) in s.held_computed_calls() {
            if is_unrooted(&host) || s.may_fetch(&host).is_err() {
                continue;
            }
            let Ok(t) = mesh.resolve(&rest, false) else { continue };
            s.drop_computed(&host, t.cell_id());
            match self.answer(&rest, &Cell::new(false), Ask::plain(0)) {
                Ok(r) if r.status == 200 => {}
                Ok(r) => out.failed.push((rest.clone(), String::from_utf8_lossy(&r.body).into_owned())),
                Err(e) => out.failed.push((rest.clone(), e.to_string())),
            }
        }
        for f in s.index.all_forwarded()? {
            let Ok(t) = mesh.resolve(&f.rest, false) else { continue };
            let why = "refreshed".to_string();
            match self.forward(&t, why) {
                Ok(r) if r.status == 200 => out.forwarded += 1,
                Ok(r) => out.failed.push((f.rest.clone(), String::from_utf8_lossy(&r.body).into_owned())),
                Err(e) => out.failed.push((f.rest.clone(), e.to_string())),
            }
        }
        self.clear_caught_up(&mesh);
        self.reload_aliases()?;
        Ok(out)
    }

    fn refresh_cell(&self, c: &crate::index::HeldCell) -> Result<usize, Error> {
        let s = &self.shared;
        // Its writes are this process's own: told below, and `refresh` clears caught up at its end.
        let mesh = self.mesh_now();
        // A host of plain files has no mesh document: its cell is read through its files, as `get` reads it.
        let files = s.files_host(&c.host).map_err(|f| client_error(&crate::files_read::client_err(f)))?;
        let doc = match files {
            Some(_) => None,
            None => Some(s.patient(&c.host, || s.client.resolve(&c.host)).map_err(|e| client_error(&e))?),
        };
        let local = s.store.latest(&c.cell_id).map_err(|e| Error::Store(e.to_string()))?;
        let mut added = 0;
        if doc.as_ref().is_some_and(|d| d.url("versions", &[("cell", &c.rest)]).is_some()) {
            let mut page = s.patient(&c.host, || s.client.versions(&c.host, &c.rest)).map_err(|e| client_error(&e))?;
            loop {
                for v in &page.versions {
                    if local.as_ref().is_some_and(|l| l.tx.as_str() >= v.tx.as_str()) {
                        continue;
                    }
                    let bytes =
                        s.patient(&c.host, || s.client.receipt(&c.host, &v.receipt)).map_err(|e| client_error(&e))?;
                    let r = Receipt::from_json(&bytes)
                        .map_err(|e| Error::Client { code: e.code().as_str().into(), detail: e.to_string() })?;
                    if s.import_receipt(&r, true, c.slice.as_deref()).map_err(|e| client_error(&e))? {
                        added += 1;
                    }
                }
                match page.next.clone() {
                    Some(n) => page = s.patient(&c.host, || s.client.versions_at(&n)).map_err(|e| client_error(&e))?,
                    None => break,
                }
            }
        } else {
            let t = mesh.resolve(&c.rest, false).map_err(|e| Error::Request(format!("{}: {e:?}", c.rest)))?;
            let mut reference = t.pinned_reference();
            reference.asof = None;
            let f = s.fetch_cell(&c.host, &reference).map_err(|e| client_error(&e))?;
            if let Some(r) = f.answer.receipt.as_ref() {
                if s.import_receipt(r, true, c.slice.as_deref()).map_err(|e| client_error(&e))? {
                    added += 1;
                }
            }
        }
        if added > 0 {
            mesh.stored_version_added(&c.cell_id);
            self.own_writes_told(&mesh, std::slice::from_ref(&c.cell_id));
        }
        Ok(added)
    }
}

/// This machine's key document in the store: the current key, the retired keys (each with its
/// `valid_to`), and the store's earlier ones (a reinstall's: their receipts verify). Trusted
/// machines' keys are not in it (CONTRACT-1.8b L4).
/// The answer of a find endpoint (datumesh-http's `GET /find`, CONTRACT-1.7a H3) as names: a
/// class with its methods, a function or a method. An entry that names nothing is skipped.
fn parse_find(body: &[u8], peers: &BTreeMap<String, String>) -> Result<Vec<Found>, String> {
    let v = json::parse(body).map_err(|e| e.to_string())?;
    let Some(Value::Array(rs)) = v.get("results") else {
        return Err("no results".into());
    };
    Ok(rs.iter().filter_map(|r| found_of(r, peers)).collect())
}

/// The refusal of a call whose function name is not a canonical name (spec-0.6.1, 2.3: a segment
/// after the host that is neither a name nor a DNS name, an uppercase letter, a DNS name as the last
/// segment): `E_CANON_NAME`, its detail. `None` for any other malformed text.
/// Whether `text` is a slice's page request: a slice (`*` in its arguments) with a `page=` in the query after its
/// call's closing parenthesis (see `calc::split_page`).
pub(crate) fn is_slice_page(text: &str) -> bool {
    let Some(from) = text.rfind(')') else { return false };
    let Some(q) = text[from..].find('?') else { return false };
    text[..from].contains('*') && text[from + q + 1..].split('&').any(|p| p.starts_with("page="))
}

fn canon_refusal(text: &str) -> Option<String> {
    let rest = text.strip_prefix("cell://").unwrap_or(text);
    let name = name_of(rest);
    // Only a plain name: a label (`class[label].method`) or other call syntax is not judged here.
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'/'));
    if !plain || !name.contains('/') || datumesh_formula::names::is_function_name(name) {
        return None;
    }
    datumesh_core::lexical::check_function_name(name, "$")
        .err()
        .filter(|e| e.code() == ErrorCode::CanonName)
        .map(|e| e.to_string())
}

/// The error of a listed name's refusal answer (see [`Reply::listed`]): its mesh and name, and its detail.
pub(crate) fn listed_error(reply: &Reply) -> Error {
    let v = json::parse(&reply.body).unwrap_or(Value::Null);
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Error::ListedElsewhere { mesh: text("mesh"), name: text("name"), detail: reply.detail.clone().unwrap_or_default() }
}

fn found_of(r: &Value, peers: &BTreeMap<String, String>) -> Option<Found> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let name = text(r, "name");
    if name.is_empty() {
        return None;
    }
    // A listed result (spec-0.7.1 S3) names its mesh, which must be the name's host's origin (or the peer map's for it):
    // any other `mesh` is not named, and the result is not presented as listed.
    let mesh = r.get("mesh").and_then(Value::as_str).filter(|m| fetch::names_host(m, host_of(&name), peers));
    let listed = mesh.is_some() && r.get("listed") == Some(&Value::Bool(true));
    let mesh = mesh.map(str::to_string);
    let description = text(r, "description");
    let kind = match text(r, "kind").as_str() {
        "class" | "method" => text(r, "kind"),
        _ => "function".to_string(),
    };
    let publisher = match r.get("publisher").and_then(Value::as_str) {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => host_of(&name).to_string(),
    };
    let source = r.get("source").and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string);
    let mut found = Found {
        publisher: publisher.clone(),
        source,
        listed,
        mesh,
        name: name.clone(),
        fn_hash: text(r, "fn_hash"),
        held: false,
        kind: kind.clone(),
        description,
        args: signature_args(r.get("descriptor").unwrap_or(&Value::Null)),
        methods: Vec::new(),
    };
    if kind == "class" {
        found.fn_hash = text(r, "class_hash");
        if let Some(Value::Object(ms)) = r.get("methods") {
            found.methods = ms
                .iter()
                .map(|(m, info)| Found {
                    publisher: publisher.clone(),
                    source: None,
                    listed: false,
                    mesh: None,
                    name: format!("{name}/{m}"),
                    fn_hash: text(info, "fn_hash"),
                    held: false,
                    kind: "method".into(),
                    description: text(info, "description"),
                    args: arg_list(info.get("args"), info.get("order")),
                    methods: Vec::new(),
                })
                .collect();
        }
    }
    Some(found)
}

/// The arguments of a function descriptor's signature, (name, type), in its order.
pub(crate) fn signature_args(descriptor: &Value) -> Vec<(String, String)> {
    let sig = descriptor.get("signature").unwrap_or(descriptor);
    arg_list(sig.get("args"), sig.get("order"))
}

/// The arguments of an argument object, (name, type), in `order` (else the object's order).
fn arg_list(args: Option<&Value>, order: Option<&Value>) -> Vec<(String, String)> {
    let Some(Value::Object(m)) = args else {
        return Vec::new();
    };
    let names: Vec<String> = match order {
        Some(Value::Array(o)) => o.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => m.iter().map(|(k, _)| k.clone()).collect(),
    };
    names
        .into_iter()
        .map(|k| {
            let ty = m
                .iter()
                .find(|(n, _)| *n == k)
                .and_then(|(_, a)| a.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("value")
                .to_string();
            (k, ty)
        })
        .collect()
}

/// Whether `now` is less than a day after `at` (both `YYYY-MM-DDTHH:MM:SS...Z`): false when
/// either does not parse, or `now` is before `at`.
fn within_a_day(at: &str, now: &str) -> bool {
    matches!((epoch_secs(at), epoch_secs(now)), (Some(a), Some(n)) if (0..86_400).contains(&(n - a)))
}

/// The whole seconds since the epoch of an instant's date and time (its fraction ignored).
pub(crate) fn epoch_secs(ts: &str) -> Option<i64> {
    let b = ts.get(..19)?;
    let n = |r: std::ops::Range<usize>| b.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se)
}

fn publish_key_document(s: &Shared) -> Result<(), Error> {
    let host = s.config.host.as_str();
    let mut entries = vec![s.key().entry()];
    entries.extend(retired_entries(&s.config.config_dir)?);
    let stored = s.store.namespace(host).map_err(|e| Error::Store(e.to_string()))?;
    if let Some(n) = &stored {
        entries.extend(key_entries(&n.keydoc));
    }
    let doc = local_key_document(host, &entries)?;
    if stored.map(|n| n.keydoc) != Some(doc.clone()) {
        s.store.put_namespace(host, &doc, &s.now()).map_err(|e| Error::Store(e.to_string()))?;
    }
    Ok(())
}

/// The envelope's `detail` of a failure (`<kind>: <why>`): a host not allowed is `offline`
/// (the resolver is configured not to use the network for it).
fn kind_of(detail: &str) -> datumesh_core::ForeignDetail {
    let k = detail.split(':').next().unwrap_or("").trim();
    match k {
        "not allowed" => datumesh_core::ForeignDetail::Offline,
        k => datumesh_core::ForeignDetail::from_name(k).unwrap_or(datumesh_core::ForeignDetail::Network),
    }
}

pub(crate) fn client_error(e: &ClientError) -> Error {
    match network_failure(e) {
        Some(w) => Error::ForeignUnavailable(w),
        None => Error::Client { code: fetch::code_name(e).to_string(), detail: e.detail.clone() },
    }
}

fn args_of(line: &Value) -> datumesh_core::Args {
    let mut args = datumesh_core::Args::new();
    if let Some(m) = line.get("cell").and_then(|c| c.get("args")).and_then(Value::as_object) {
        for (k, a) in m {
            if let Ok(s) = Scalar::from_json(&a.to_jcs()) {
                args.insert(k.clone(), Arg::Value(s));
            }
        }
    }
    args
}

fn s_host(r: &Resolver) -> &str {
    r.shared.config.host.as_str()
}

/// The most cells a publish accounts for one by one; past it the memory is cleared instead.
const TOLD_AT_MOST: usize = 10_000;
/// Index rows written in one transaction (see `Resolver::publish_cells`).
const INDEX_GROUP: usize = 1_000;

/// Publishes the lines of `path` under `local/` as this machine (its clock, rule A; the
/// library's errors: a start earlier than now is [`Error::StartBeforeNow`]).
pub(crate) fn publish_local(s: &Shared, path: &Path) -> Result<datumesh_http::publish::Published, Error> {
    let opts = datumesh_http::publish::PublishOptions { clock: s.clock.clone(), backfill: None };
    let key = s.key();
    let host = s.config.host.as_str();
    datumesh_http::publish::publish_stored_with(&*s.store, key.signing_key(), host, &[host.to_string()], path, &opts)
        .map_err(|e| match e.kind {
            datumesh_http::publish::PublishErrorKind::StartBeforeNow { name, start, now } => {
                Error::StartBeforeNow { name, start, now }
            }
            _ => Error::Request(e.to_string()),
        })
}

/// The call form of a cell: `<ns>/<fn>(k: v, ...)`, every argument labelled, the parts sorted as
/// strings; strings and blobs in double quotes (a `"` written `""`), other literals in their
/// lexical form, an open argument as `*`.
pub(crate) fn call_form(cell: &datumesh_core::Cell) -> String {
    call_form_of(&cell.ns, &cell.fn_name, &cell.args, None, None)
}

/// The canonical call of a cell (16.7) as [`call_form`] prints it, with the pin (`name@<hash>(...)`
/// as the request wrote it) and `?asof=<instant>` when the request had an asof.
pub(crate) fn call_form_of(
    ns: &str,
    fn_name: &str,
    args: &datumesh_core::Args,
    pin: Option<&str>,
    asof: Option<&str>,
) -> String {
    let mut parts: Vec<String> = args
        .iter()
        .map(|(k, a)| {
            let lit = match a {
                datumesh_core::Arg::Value(v @ (Scalar::String(_) | Scalar::Blob(_))) => {
                    format!("\"{}\"", v.lexical().replace('"', "\"\""))
                }
                datumesh_core::Arg::Value(v) => v.lexical().to_string(),
                datumesh_core::Arg::Slice => "*".to_string(),
            };
            format!("{k}: {lit}")
        })
        .collect();
    parts.sort();
    let pin = pin.map(|h| format!("@{h}")).unwrap_or_default();
    let asof = asof.map(|a| format!("?asof={a}")).unwrap_or_default();
    format!("{ns}/{fn_name}{pin}({}){asof}", parts.join(", "))
}

/// The URI of a cell (`cell://<ns>/<fn>?k=v&...`, no asof): core's `format_uri`.
pub(crate) fn cell_uri(cell: &datumesh_core::Cell) -> String {
    datumesh_core::format_uri(&datumesh_core::CellRef {
        ns: cell.ns.clone(),
        fn_name: cell.fn_name.clone(),
        args: cell.args.clone(),
        asof: None,
    })
}

/// The pin of a request: `name@<hash>(...)` or `fn_hash=` in a URI.
fn pin_of(rest: &str) -> Option<String> {
    let path = rest.split('(').next().unwrap_or(rest);
    if let Some((_, h)) = path.split_once('@') {
        return Some(h.trim().to_string());
    }
    let q = rest.split_once('?')?.1;
    q.split('&').find_map(|p| p.strip_prefix("fn_hash=")).map(str::to_string)
}

/// SPEC 2.5: a function under a rooted namespace may not read one under an unrooted one.
fn check_rooting(name: &str, d: &FunctionDescriptor) -> Result<(), Error> {
    if is_unrooted(host_of(name)) {
        return Ok(());
    }
    match d.inputs.iter().find(|i| is_unrooted(host_of(i))) {
        Some(i) => Err(Error::UnrootedInput { function: name.to_string(), input: i.clone() }),
        None => Ok(()),
    }
}

/// Callees for a definition: the store's bindings, a foreign name fetched when not held.
pub(crate) struct Callees<'a> {
    pub(crate) shared: &'a Shared,
    /// The first callee under an unrooted host that is neither this machine's nor trusted here.
    pub(crate) untrusted: RefCell<Option<String>>,
}

impl<'a> Callees<'a> {
    pub(crate) fn new(shared: &'a Shared) -> Callees<'a> {
        Callees { shared, untrusted: RefCell::new(None) }
    }

    /// Holds the classes of other hosts whose computed methods are among `names` (the names a body reads, held already), for
    /// a read over a class's objects that found no list (15.13, 16.1): a method read by its plain name does not bring its
    /// class. Whether one was held that was not; asked only then, since it costs a request to the host.
    pub(crate) fn hold_lists<'n>(&self, names: impl Iterator<Item = &'n str>) -> Result<bool, Error> {
        let s = self.shared;
        fn store(e: impl std::fmt::Display) -> Error {
            Error::Store(e.to_string())
        }
        let mut held = false;
        for name in names {
            let host = host_of(name);
            let Some((class, _)) = name.rsplit_once('/') else { continue };
            if is_unrooted(host)
                || !datumesh_formula::names::is_function_name(class)
                || s.store.resolve_class_binding(class, END).map_err(store)?.is_some()
                || s.may_fetch(host).is_err()
            {
                continue;
            }
            let computed = match s.store.resolve_binding(name, END).map_err(store)? {
                Some(b) => s.store.descriptor(&b.fn_hash).is_some_and(|d| {
                    json::parse(&d).is_ok_and(|v| {
                        v.get("code").and_then(|c| c.get("lang")).and_then(Value::as_str).is_some_and(|l| l != "stored")
                    })
                }),
                None => false,
            };
            // A host of plain files holds no classes (9.10).
            if computed && !matches!(s.files_host(host), Ok(Some(_))) {
                held |= s.hold_class(host, class).map_err(|e| client_error(&e))?.is_some();
            }
        }
        Ok(held)
    }
}

impl datumesh_formula::definition::Callees for Callees<'_> {
    fn class_descriptor(&self, class_hash: &str) -> Result<Option<datumesh_core::ClassDescriptor>, String> {
        match self.shared.store.class(class_hash).map_err(|e| e.to_string())? {
            Some(b) => datumesh_core::ClassDescriptor::from_json(&b).map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    /// A class bound here (16.3): a body that calls a method on an object of the class loads it. The binding as of
    /// `at`, with the flattened descriptor the store holds.
    fn bound_class(&self, name: &str, at: &str) -> Result<Option<datumesh_formula::definition::ClassCallee>, String> {
        let store = &self.shared.store;
        let Some(b) = store.resolve_class_binding(name, at).map_err(|e| e.to_string())? else { return Ok(None) };
        let bytes = store
            .class(&b.class_hash)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("class {} is bound but not stored", b.class_hash))?;
        let descriptor = datumesh_core::ClassDescriptor::from_json(&bytes).map_err(|e| e.to_string())?;
        Ok(Some(datumesh_formula::definition::ClassCallee { class_hash: b.class_hash, start: b.tx, descriptor }))
    }

    /// The name a class hash is bound to (a parent's name, for `super` and an inherited method's definer, K5).
    fn class_name(&self, class_hash: &str) -> Result<Option<String>, String> {
        let names = self.shared.store.class_names_bound_to(class_hash, END).map_err(|e| e.to_string())?;
        Ok(names.into_iter().next())
    }

    fn function_descriptor(&self, fn_hash: &str) -> Result<Option<Value>, String> {
        match self.shared.store.descriptor(fn_hash) {
            Some(b) => json::parse(&b).map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    fn callee(&self, name: &str, at: &str) -> Result<Option<datumesh_formula::definition::Callee>, String> {
        let s = self.shared;
        let host = host_of(name);
        // SPEC 2.5 and CONTRACT-1.8b L4: an unrooted host's names are read only when it is this
        // machine's or trusted here and not revoked.
        if is_unrooted(host)
            && host != s.config.host
            && !trust::trusted_live(&s.config.config_dir, host).map_err(|e| e.to_string())?
        {
            *self.untrusted.borrow_mut() = Some(name.to_string());
            return Err(format!("{name}: an unrooted host that is neither this machine's nor trusted here"));
        }
        if !is_unrooted(host) && s.store.resolve_binding(name, END).map_err(|e| e.to_string())?.is_none() {
            s.may_fetch(host)?;
            s.import_name(name).map_err(|e| e.to_string())?;
        } else if !is_unrooted(host) && s.may_fetch(host).is_ok() {
            // A name held from a host of plain files is looked at again: its bindings file is read in full, so a rebind
            // since is found with no refresh (a held binding that the host still holds is left as it is).
            if let Ok(Some(_)) = s.files_host(host) {
                let _ = s.import_name(name);
            }
        }
        let Some(b) = s.store.resolve_binding(name, at).map_err(|e| e.to_string())? else { return Ok(None) };
        let bytes = s.store.descriptor(&b.fn_hash).ok_or_else(|| format!("descriptor {} is not stored", b.fn_hash))?;
        let descriptor = json::parse(&bytes).map_err(|e| e.to_string())?;
        Ok(Some(datumesh_formula::definition::Callee { fn_hash: b.fn_hash, start: b.tx, descriptor }))
    }
}

/// The mesh over the local store: `local.invalid`, no cross-mesh resolution (fetches are the
/// resolver's), no rate limits, the formula runtime behind the gate.
pub(crate) fn build_mesh(shared: &Arc<Shared>, aliases: &AliasMap, base_url: Option<String>) -> Result<Mesh, Error> {
    let mut c = MeshConfig::new(&shared.config.host);
    c.cross_mesh = false;
    c.rate.enabled = false;
    c.pool_size = 8;
    c.aliases = aliases.bare();
    c.base_url = base_url;
    c.checks_max = crate::checks::MAX_CELLS;
    let formula: Arc<dyn datumesh_engine::Runtime> =
        Arc::new(datumesh_formula::runtime::FormulaRuntime::new(shared.store.clone()));
    let rt = Arc::new(Gated::new(formula, shared.clone()));
    let builder = Mesh::builder(c, shared.store.clone())
        .without_formula()
        .cache_megabytes(shared.config.cache_mb)
        .keep_at_limit(true)
        .clock(shared.clock.clone())
        .other_meshes(Arc::new(crate::checks::There(shared.clone())))
        .runtime(rt);
    // A test switch (cargo feature `test-switches`, no release has it): the steps one question may take.
    #[cfg(feature = "test-switches")]
    let builder = builder.fuel(shared.config.fuel);
    // Python functions (stage P1): behind the cargo feature, with the same reads in front of them.
    #[cfg(feature = "python")]
    let builder = {
        let python: Arc<dyn datumesh_engine::Runtime> =
            Arc::new(crate::python::runtime::PythonRuntime::new(&shared.config));
        builder.runtime(Arc::new(Gated::new(python, shared.clone())))
    };
    builder
        .signing_key(shared.key().signing_key().clone())
        .licence(shared.config.licence.clone())
        .build()
        .map_err(|e| Error::Config(format!("mesh: {e:?}")))
}

/// The day number (days from 1970-01-01) of a `YYYY-MM-DD` date, when the text is one with a real day.
pub(crate) fn day_number(date: &str) -> Option<i64> {
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit());
    let b = date.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !digits(&date[0..4])
        || !digits(&date[5..7])
        || !digits(&date[8..10])
    {
        return None;
    }
    let y: i64 = date[0..4].parse().ok()?;
    let m: i64 = date[5..7].parse().ok()?;
    let d: i64 = date[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// The `YYYY-MM-DD` date of a day number (see [`day_number`]).
pub(crate) fn date_of_day(z: i64) -> String {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// The request with a quoted canonical date (`"2026-10-30"`) and `date(y, m, d)` written as the date they name
/// (`2026-10-30`), where a call takes a date. Anything else is left as it is.
pub(crate) fn canonical_dates(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(r) = rest.strip_prefix('"') {
            if r.len() >= 11 && r.is_char_boundary(10) && r.as_bytes()[10] == b'"' && day_number(&r[..10]).is_some() {
                out.push_str(&r[..10]);
                rest = &r[11..];
                continue;
            }
        } else if let Some(r) = rest.strip_prefix("date(") {
            let call_position = !out.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '/'));
            if let (true, Some((date, used))) = (call_position, date_call(r)) {
                out.push_str(&date);
                rest = &r[used..];
                continue;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// `y, m, d)` (the rest of a `date(` call): its canonical date and the bytes it takes, when it is a date.
fn date_call(r: &str) -> Option<(String, usize)> {
    let close = r.find(')')?;
    let parts: Vec<&str> = r[..close].split(',').map(str::trim).collect();
    let [y, m, d] = parts.as_slice() else { return None };
    if y.len() != 4
        || !y.bytes().all(|c| c.is_ascii_digit())
        || m.is_empty()
        || m.len() > 2
        || d.is_empty()
        || d.len() > 2
    {
        return None;
    }
    if !m.bytes().chain(d.bytes()).all(|c| c.is_ascii_digit()) {
        return None;
    }
    let date = format!("{y}-{:02}-{:02}", m.parse::<u32>().ok()?, d.parse::<u32>().ok()?);
    day_number(&date)?;
    Some((date, close + 1))
}
