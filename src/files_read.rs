//! The reader of a host of plain files (SPEC.md 9.10, D129 to D131; CONTRACT-files-publishing F3 and F4).
//!
//! A name under a host with no mesh document and a files document is read through the files: the binding of the name,
//! its descriptor, the receipt of the version as of the instant (the `ok` rule of 5.5, D131), and the members of a slice
//! with each member's versions. Every receipt is verified by section 10 with the host's key document alone and checked
//! to be the entry's, before it is used. What is read is imported into the store exactly as a mesh's answer is, so the
//! answers (and their receipts) are the mesh's own.
//!
//! The mesh document is asked first; only its 404 turns to the files document (9.10 "Which document"). A mesh document
//! that fails otherwise is `E_MESH_DOC`, and the files document is not asked for.

use std::collections::BTreeMap;
use std::sync::Arc;

use datumesh_core::json::{self, Value};
use datumesh_core::{check_answer, Cell, ErrorCode, Keys, Receipt, Reference, Request};
use datumesh_http::client::{ClientError, Fetched};

use crate::fetch::{store_err, Shared, END};
use crate::files::{binding_at, parse_bindings, parse_members, parse_versions, Binding, PROTO};
use crate::gate::is_unrooted;

/// The key document's path (9.2) and the files document's (9.10).
const KEY_DOC: &str = "/.well-known/datumesh.json";
const MESH_DOC: &str = "/.well-known/datumesh-mesh.json";
const FILES_DOC: &str = "/.well-known/datumesh-files.json";
/// The largest file read.
const MAX: u64 = 16 << 20;
/// How long the discovery documents of a files host are kept in the home before they are fetched again: one hour. A
/// constant, not a setting.
const DISCOVERY_KEPT_SECONDS: i64 = 3600;

/// The discovery documents of a files host as the home keeps them.
struct KeptDiscovery {
    fetched: Option<String>,
    keydoc: Vec<u8>,
    filesdoc: Vec<u8>,
}

/// A name safe as one path segment.
fn safe_segment(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}

/// The seconds since 1970-01-01 of an instant `YYYY-MM-DDThh:mm:ss[.ffffff]Z`.
fn instant_seconds(at: &str) -> Option<i64> {
    let days = crate::resolver::day_number(at.get(..10)?)?;
    let t = at.get(11..19)?;
    let b = t.as_bytes();
    if b[2] != b':' || b[5] != b':' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    Some(days * 86_400 + n(0..2)? * 3600 + n(3..5)? * 60 + n(6..8)?)
}

/// The most connections the reader opens to one host at a time when it fetches a slice's versions and receipts (the
/// report's "say 8"). One place for the number: the same client reads public hosts, so a public host is never asked
/// for more than this many requests together, whatever the slice's size. The fetches run on that many threads of the
/// blocking client; there is no async runtime.
pub(crate) const MAX_CONNECTIONS_A_HOST: usize = 8;

/// A failure of a files host: the code the reader reports, and why.
#[derive(Debug, Clone)]
pub(crate) struct FilesErr {
    pub(crate) code: &'static str,
    pub(crate) detail: String,
}

fn files_err<T>(code: &'static str, detail: impl Into<String>) -> Result<T, FilesErr> {
    Err(FilesErr { code, detail: detail.into() })
}

/// A files host as the reader holds it: its key document (and keys) and the templates of its files document.
pub(crate) struct FilesHost {
    pub(crate) host: String,
    /// The key document, as fetched.
    pub(crate) keydoc: Vec<u8>,
    pub(crate) keys: Keys,
    /// The members of the files document that the reader uses, with their templates.
    templates: BTreeMap<String, String>,
}

impl FilesHost {
    /// The URL of a member with its placeholders filled.
    fn url(&self, member: &str, fill: &[(&str, &str)]) -> Result<String, FilesErr> {
        let fallback = format!("{}/{}", self.origin(), crate::files::MANIFEST_PATH);
        let t = match self.templates.get(member) {
            Some(t) => t,
            // A manifest is at `manifest/<slice id>/<members hash>` on a host whose files document does not list it.
            None if member == "manifest" => &fallback,
            None => return files_err("E_FILES_DOC", format!("the files document has no {member}")),
        };
        let mut u = t.clone();
        for (k, v) in fill {
            u = u.replace(&format!("{{{k}}}"), v);
        }
        Ok(u)
    }

    /// The origin of the host's files: `https://<host>`.
    pub(crate) fn origin(&self) -> String {
        format!("https://{}", self.host)
    }
}

/// The files document's members the reader uses, checked as 9.10 step 6 says: the required members are present, and each
/// used member is a URL on the host with exactly its placeholders, each once, and no other braces.
fn files_document(host: &str, files: &[u8]) -> Result<BTreeMap<String, String>, FilesErr> {
    const MEMBERS: &[(&str, &[&str])] = &[
        ("bindings", &["name"]),
        ("blob", &["sha256"]),
        ("catalog", &[]),
        ("descriptor", &["hash"]),
        ("manifest", &["slice_id", "members_hash"]),
        ("members", &["name"]),
        ("receipt", &["hash"]),
        ("versions", &["cell_id"]),
    ];
    let doc = match json::parse(files) {
        Ok(v) if v.as_object().is_some() => v,
        Ok(_) => return files_err("E_FILES_DOC", "the files document is an object"),
        Err(e) => return files_err("E_FILES_DOC", format!("the files document is not strict JSON: {e}")),
    };
    if doc.get("host").and_then(Value::as_str) != Some(host) {
        return files_err("E_FILES_DOC", "the files document names another host");
    }
    if doc.get("proto").and_then(Value::as_str) != Some(PROTO) {
        return files_err("E_FILES_DOC", "the files document's proto is not datumesh/1");
    }
    let Some(members) = doc.get("files").and_then(Value::as_object) else {
        return files_err("E_FILES_DOC", "files is an object");
    };
    for required in ["bindings", "descriptor", "receipt", "versions"] {
        if !members.iter().any(|(k, _)| k == required) {
            return files_err("E_FILES_DOC", format!("the member {required} is required"));
        }
    }
    let origin = format!("https://{host}/");
    let mut out = BTreeMap::new();
    for (name, value) in members {
        let Some((_, placeholders)) = MEMBERS.iter().find(|(m, _)| m == name) else { continue };
        let Some(t) = value.as_str() else { return files_err("E_FILES_DOC", format!("{name}: a URL")) };
        if !t.starts_with(&origin) || t.len() > 512 || !t.bytes().all(|c| (0x21..=0x7e).contains(&c)) {
            return files_err("E_FILES_DOC", format!("{name}: an https URL on this host"));
        }
        let mut rest = t.to_string();
        for p in placeholders.iter() {
            let ph = format!("{{{p}}}");
            if rest.matches(&ph).count() != 1 {
                return files_err("E_FILES_DOC", format!("{name}: {ph} exactly once"));
            }
            rest = rest.replace(&ph, "");
        }
        if rest.contains('{') || rest.contains('}') {
            return files_err("E_FILES_DOC", format!("{name}: no braces but its placeholders"));
        }
        out.insert(name.clone(), t.to_string());
    }
    Ok(out)
}

/// The error a reader's fetch reports to the rest of the resolver: a mesh-document code as such, a files code in the
/// detail (see [`files_code`]).
/// What a failed transfer says: the client's own words, as the connection's closing is put in the reader's.
fn transport_words(m: &str, url: &str) -> String {
    let m = m.strip_prefix(url).and_then(|r| r.strip_prefix(": ")).unwrap_or(m);
    let low = m.to_ascii_lowercase();
    let closed = ["disconnect", "closed", "reset", "eof", "broken pipe", "incomplete"].iter().any(|w| low.contains(w));
    if closed {
        format!("the connection was closed before a full response [{m}]")
    } else {
        m.to_string()
    }
}

pub(crate) fn client_err(f: FilesErr) -> ClientError {
    if f.code == "E_MESH_DOC" {
        return ClientError { code: ErrorCode::MeshDoc, detail: f.detail };
    }
    ClientError { code: ErrorCode::InputUnavailable, detail: format!("{}: {}", f.code, f.detail) }
}

/// The files code (`E_FILES_DOC`, `E_KEY_UNAVAILABLE`, ...) a [`client_err`] carries, if it carries one.
pub(crate) fn files_code(e: &ClientError) -> Option<String> {
    let head = e.detail.split(':').next()?;
    (head.starts_with("E_FILES_DOC") || head.starts_with("E_KEY_UNAVAILABLE") || head.starts_with("E_KEY_DOC"))
        .then(|| head.to_string())
}

/// The trust label of a receipt read from the files (5.5 step 6): `primary` or `relayed` for the publisher's own stored
/// receipt (no inputs; `relayed` when it has a `source`), `computed` for a receipt the files host itself computed
/// (route 2), `unverified` for another signer's.
fn trust_of(bytes: &[u8], files: &FilesHost) -> &'static str {
    let Ok(r) = Receipt::from_json(bytes) else { return "unverified" };
    let own = r.signer_host() == crate::fetch::host_of(&r.cell().ns) && r.inputs().is_empty();
    if own {
        if json::parse(bytes).ok().is_some_and(|v| v.get("source").is_some()) {
            "relayed"
        } else {
            "primary"
        }
    } else if r.signer_host() == files.host {
        "computed"
    } else {
        "unverified"
    }
}

/// A fetched answer for a file-read: its status, its envelope and the answer checked against the request.
fn answered(status: u16, body: Vec<u8>, keys: &Keys, req: &Request) -> Result<Fetched, ClientError> {
    let answer = check_answer(status, &body, keys, req)
        .map_err(|e| ClientError { code: e.code(), detail: format!("the files host's answer: {e}") })?;
    Ok(Fetched { status, body, answer })
}

impl Shared {
    /// The files host of `host`, when the host has no mesh document (its key document and mesh document 404) and a
    /// files document: `None` for a mesh host, and for a mesh document that fails otherwise (the mesh path reports it).
    pub(crate) fn files_host(&self, host: &str) -> Result<Option<Arc<FilesHost>>, FilesErr> {
        if is_unrooted(host) {
            return Ok(None);
        }
        if let Some(f) = self.files.read().unwrap_or_else(|p| p.into_inner()).get(host) {
            return Ok(Some(f.clone()));
        }
        // The discovery documents kept in the home: used while they are younger than an hour (or with no limit when
        // offline), and verified again as a fetched pair is. One that no longer verifies is dropped and fetched anew.
        if let Some(kept) = self.kept_discovery(host) {
            let usable = self.offline.load(std::sync::atomic::Ordering::Acquire)
                || kept.fetched.as_deref().is_some_and(|at| self.discovery_fresh(at));
            if usable {
                match self.build_files(host, kept.keydoc, &kept.filesdoc) {
                    Ok(f) => {
                        let f = Arc::new(f);
                        self.files.write().unwrap_or_else(|p| p.into_inner()).insert(host.to_string(), f.clone());
                        return Ok(Some(f));
                    }
                    Err(_) => self.drop_discovery(host),
                }
            }
        }
        match self.patient(host, || self.client.resolve(host)) {
            Ok(_) => return Ok(None),
            Err(e) if e.code == ErrorCode::MeshDoc => {
                // Its status tells a missing mesh document (404, the files may be there) from a failing one (the mesh
                // path reports it, and the files document is not asked for).
                let (status, _) = self
                    .client
                    .get(&format!("https://{host}{MESH_DOC}"), MAX)
                    .map_err(|m| FilesErr { code: "E_MESH_DOC", detail: m })
                    .unwrap_or((0, Vec::new()));
                match status {
                    404 => {}
                    // A mesh document that answers and fails (not 404): E_MESH_DOC, and no files document asked for.
                    0 => return Ok(None),
                    _ => return files_err("E_MESH_DOC", format!("{host}: the mesh document answers status {status}")),
                }
            }
            Err(_) => return Ok(None),
        }
        let (f, filesdoc) = self.load_files(host)?;
        self.keep_discovery(host, &f.keydoc, &filesdoc);
        let f = Arc::new(f);
        self.files.write().unwrap_or_else(|p| p.into_inner()).insert(host.to_string(), f.clone());
        Ok(Some(f))
    }

    /// The files host of `host` with its discovery documents fetched now (`refresh`): what this process and the home
    /// kept of them is dropped first.
    pub(crate) fn files_host_fetched_now(&self, host: &str) -> Result<Option<Arc<FilesHost>>, FilesErr> {
        self.files.write().unwrap_or_else(|p| p.into_inner()).remove(host);
        self.drop_discovery(host);
        self.files_host(host)
    }

    /// Whether discovery documents fetched at `at` are still within [`DISCOVERY_KEPT_SECONDS`] of now.
    fn discovery_fresh(&self, at: &str) -> bool {
        match (instant_seconds(at), instant_seconds(&self.now())) {
            (Some(then), Some(now)) => now >= then && now - then < DISCOVERY_KEPT_SECONDS,
            _ => false,
        }
    }

    /// Where the discovery documents of `host` are kept in the home: `files-discovery/<host>.json`.
    fn discovery_path(&self, host: &str) -> std::path::PathBuf {
        self.config.data_dir.join("files-discovery").join(format!("{}.json", safe_segment(host)))
    }

    /// The kept discovery documents of `host`, when the file is there and well formed.
    fn kept_discovery(&self, host: &str) -> Option<KeptDiscovery> {
        let bytes = std::fs::read(self.discovery_path(host)).ok()?;
        let v = json::parse(&bytes).ok()?;
        if v.get("host").and_then(Value::as_str) != Some(host)
            || v.get("mesh_status").and_then(Value::as_str) != Some("404")
        {
            return None;
        }
        Some(KeptDiscovery {
            fetched: v.get("fetched").and_then(Value::as_str).map(str::to_string),
            keydoc: v.get("key_document").and_then(Value::as_str)?.as_bytes().to_vec(),
            filesdoc: v.get("files_document").and_then(Value::as_str)?.as_bytes().to_vec(),
        })
    }

    /// Keeps the discovery documents of `host` (best effort: a failure to write only costs a fetch next time). They
    /// are text (JSON), kept as strings of one object with the instant they were fetched at and the mesh document's
    /// verdict (404). Written whole, then renamed.
    fn keep_discovery(&self, host: &str, keydoc: &[u8], filesdoc: &[u8]) {
        let (Ok(key), Ok(files)) = (std::str::from_utf8(keydoc), std::str::from_utf8(filesdoc)) else { return };
        let doc = Value::Object(vec![
            ("fetched".into(), Value::String(self.now())),
            ("files_document".into(), Value::String(files.to_string())),
            ("host".into(), Value::String(host.to_string())),
            ("key_document".into(), Value::String(key.to_string())),
            ("mesh_status".into(), Value::String("404".into())),
        ]);
        let path = self.discovery_path(host);
        let Some(dir) = path.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, doc.to_jcs()).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    fn drop_discovery(&self, host: &str) {
        let _ = std::fs::remove_file(self.discovery_path(host));
    }

    /// The key document and the files document of `host`, checked (9.10 steps 1 to 6). A files document that is not
    /// served is `E_MESH_DOC` (neither document); one served and failing its checks is `E_FILES_DOC`.
    fn load_files(&self, host: &str) -> Result<(FilesHost, Vec<u8>), FilesErr> {
        let origin = format!("https://{host}");
        let (status, keydoc) = self
            .client
            .get(&format!("{origin}{KEY_DOC}"), MAX)
            .map_err(|m| FilesErr { code: "E_KEY_UNAVAILABLE", detail: m })?;
        if status != 200 {
            return files_err("E_KEY_UNAVAILABLE", format!("{origin}{KEY_DOC}: status {status}"));
        }
        let (fstatus, fbody) = self
            .client
            .get(&format!("{origin}{FILES_DOC}"), MAX)
            .map_err(|m| FilesErr { code: "E_MESH_DOC", detail: m })?;
        if fstatus != 200 {
            // The key document is checked first, as it always was.
            datumesh_core::key_document_from_response(host, 200, Some(&keydoc))
                .map_err(|e| FilesErr { code: "E_KEY_DOC", detail: e.to_string() })?;
            return files_err("E_MESH_DOC", format!("{host} has neither a mesh document nor a files document"));
        }
        let f = self.build_files(host, keydoc, &fbody)?;
        Ok((f, fbody))
    }

    /// A files host from its key document and its files document, both checked (9.10 steps 1 to 6).
    fn build_files(&self, host: &str, keydoc: Vec<u8>, files: &[u8]) -> Result<FilesHost, FilesErr> {
        datumesh_core::key_document_from_response(host, 200, Some(&keydoc))
            .map_err(|e| FilesErr { code: "E_KEY_DOC", detail: e.to_string() })?;
        let mut keys = Keys::new();
        keys.insert_response(host, 200, Some(&keydoc));
        let templates = files_document(host, files)?;
        Ok(FilesHost { host: host.to_string(), keydoc, keys, templates })
    }

    /// The bytes of a file of the host at `url`: `None` when it is not served (404).
    fn file_at(&self, url: &str) -> Result<Option<Vec<u8>>, FilesErr> {
        match self.client.get(url, MAX) {
            Err(m) => files_err("E_FILES_DOC", format!("{url}: {}", transport_words(&m, url))),
            Ok((200, body)) => Ok(Some(body)),
            Ok((404, _)) => Ok(None),
            Ok((status, _)) => files_err("E_FILES_DOC", format!("{url}: status {status}")),
        }
    }

    /// The bytes of a file the files document lists: a 404 is a failure of the host's files (`E_FILES_DOC`, naming the
    /// URL and the status) here, where `file_at` says `None` for a name or a cell the host does not have.
    fn listed_file(&self, url: &str) -> Result<Vec<u8>, FilesErr> {
        match self.file_at(url)? {
            Some(bytes) => Ok(bytes),
            None => files_err("E_FILES_DOC", format!("{url}: status 404")),
        }
    }

    /// What an unbound name's answer says when the host's bindings file is not there: its URL and `status 404` (9.10).
    pub(crate) fn files_unbound_detail(&self, files: &FilesHost, name: &str) -> Option<String> {
        let url = files.url("bindings", &[("name", name)]).ok()?;
        match self.files_bindings(files, name) {
            Ok(None) => {
                Some(format!("E_NAME_UNBOUND: {name} is not bound: the bindings file {url} answers status 404"))
            }
            _ => None,
        }
    }

    /// The bindings of `name` on the files host, `None` when the name has no bindings file.
    fn files_bindings(&self, files: &FilesHost, name: &str) -> Result<Option<Vec<Binding>>, FilesErr> {
        if let Some(read) = self.bindings_read.lock().unwrap_or_else(|p| p.into_inner()).get(name) {
            return Ok(read.clone());
        }
        let url = files.url("bindings", &[("name", name)])?;
        let list = match self.file_at(&url)? {
            None => None,
            Some(bytes) => Some(
                parse_bindings(&bytes, name)
                    .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("{url}: {e}") })?,
            ),
        };
        self.bindings_read.lock().unwrap_or_else(|p| p.into_inner()).insert(name.to_string(), list.clone());
        Ok(list)
    }

    /// The versions of a cell on the files host, every page: `(tx, asof, receipt hash)` in the file's order.
    fn files_versions(&self, files: &FilesHost, cell_id: &str) -> Result<Vec<(String, String, String)>, FilesErr> {
        let mut out = Vec::new();
        let mut url = files.url("versions", &[("cell_id", cell_id)])?;
        while let Some(bytes) = self.file_at(&url)? {
            let (entries, next) = parse_versions(&bytes, cell_id, &files.host)
                .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("{url}: {e}") })?;
            out.extend(entries);
            match next {
                None => break,
                Some(n) => {
                    if !n.starts_with(&files.origin()) {
                        return files_err("E_FILES_DOC", format!("{url}: next is not on the host"));
                    }
                    url = n;
                }
            }
        }
        Ok(out)
    }

    /// A receipt of the files host by its hash, verified by section 10 with the host's keys alone.
    fn files_receipt(&self, files: &FilesHost, hash: &str) -> Result<(Vec<u8>, crate::files::Version), FilesErr> {
        let url = files.url("receipt", &[("hash", hash)])?;
        let bytes = self.listed_file(&url)?;
        let v = crate::files::verify_receipt(&bytes, &files.keys)
            .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("{url}: {e}") })?;
        if v.hash != hash {
            return files_err("E_FILES_DOC", format!("{url}: the receipt is {}, not this one", v.hash));
        }
        Ok((bytes, v))
    }

    /// Imports the function `name` from the files host: its binding (open now) with its descriptor, held as a foreign
    /// name is. `Ok(false)` when the host binds nothing to it.
    pub(crate) fn files_import_name(&self, files: &FilesHost, name: &str) -> Result<bool, ClientError> {
        let list = self.files_bindings(files, name).map_err(client_err)?.unwrap_or_default();
        let Some(b) = binding_at(&list, END).cloned() else { return Ok(false) };
        self.files_put_namespace(files)?;
        self.files_import_descriptor(files, &b.fn_hash)?;
        // A name the store holds no binding of takes the folder's whole history, oldest first, so a read as of before a
        // rebind finds the function that was bound then. An earlier binding whose descriptor cannot be had is left out.
        if self.store.resolve_binding(name, END).map_err(store_err)?.is_none() {
            for earlier in list.iter().filter(|e| e.since < b.since) {
                if self.files_import_descriptor(files, &earlier.fn_hash).is_ok() {
                    let _ = self.store.bind_name(name, &earlier.fn_hash, &earlier.since);
                }
            }
        }
        match self.store.resolve_binding(name, END).map_err(store_err)? {
            Some(l) if l.fn_hash == b.fn_hash => {}
            Some(l) if l.tx.as_str() >= b.since.as_str() => {
                return Err(ClientError {
                    code: ErrorCode::InputUnavailable,
                    detail: format!("{name}: the host's binding (since {}) does not extend the one held", b.since),
                });
            }
            _ => self.store.bind_name(name, &b.fn_hash, &b.since).map_err(store_err)?,
        }
        self.index.hold_name(name, &files.host, &self.now()).map_err(store_err)?;
        Ok(true)
    }

    /// The files host's key document, into the store when the store's differs.
    pub(crate) fn files_put_namespace(&self, files: &FilesHost) -> Result<(), ClientError> {
        let stored = self.store.namespace(&files.host).map_err(store_err)?;
        if stored.as_ref().map(|n| n.keydoc.as_slice()) != Some(files.keydoc.as_slice()) {
            self.store.put_namespace(&files.host, &files.keydoc, &self.now()).map_err(store_err)?;
        }
        Ok(())
    }

    /// A descriptor of the files host by its hash, into the store (its hash checked).
    pub(crate) fn files_import_descriptor(&self, files: &FilesHost, fn_hash: &str) -> Result<(), ClientError> {
        if self.store.descriptor(fn_hash).is_some() {
            return Ok(());
        }
        let url = files.url("descriptor", &[("hash", fn_hash)]).map_err(client_err)?;
        let bytes = self.listed_file(&url).map_err(client_err)?;
        let got = datumesh_core::function_hash(&bytes).map_err(|e| ClientError {
            code: ErrorCode::InputUnavailable,
            detail: format!("E_FILES_DOC: {url}: {e}"),
        })?;
        if got != fn_hash {
            return Err(client_err(FilesErr { code: "E_FILES_DOC", detail: format!("{url}: a descriptor of {got}") }));
        }
        self.store.put_descriptor(&bytes).map_err(store_err)?;
        Ok(())
    }

    /// A cell read from the files, as a mesh's `/cell` answers it: the version as of the reference's instant (D131), with
    /// its receipt, or `not_covered` (no version as of then, a withdrawal, an unbound name).
    pub(crate) fn files_cell(&self, files: &FilesHost, reference: &Reference) -> Result<Fetched, ClientError> {
        let at = reference.asof.clone().unwrap_or_else(|| END.to_string());
        let name = format!("{}/{}", reference.ns, reference.fn_name);
        let list = self.files_bindings(files, &name).map_err(client_err)?.unwrap_or_default();
        let req_asof = reference.asof.as_deref();
        // A reference pinned to a function hash reads the cell of that function, whichever binding it was; else the binding
        // open as of the instant (9.10).
        let bound = match &reference.fn_hash {
            Some(h) => list.iter().rfind(|b| b.fn_hash == *h),
            None => binding_at(&list, &at),
        };
        let Some(b) = bound else {
            return self.not_covered(files, req_asof, None, "E_NAME_UNBOUND");
        };
        let cell = Cell {
            ns: reference.ns.clone(),
            fn_name: reference.fn_name.clone(),
            fn_hash: b.fn_hash.clone(),
            args: reference.args.clone(),
        };
        let id = cell.id();
        let entries = self.files_versions(files, &id).map_err(client_err)?;
        let Some((tx, asof, hash)) = entries.iter().rfind(|(tx, asof, _)| *tx <= at && *asof <= at).cloned() else {
            return self.not_covered(files, req_asof, Some(&b.fn_hash), "");
        };
        // Every version of the cell the host serves is kept, as the store needs them to answer any instant (a read as of
        // an earlier instant, or a formula's input as of one, is then the mesh's).
        for (vtx, _vasof, vhash) in &entries {
            let (vbytes, vv) = self.files_receipt(files, vhash).map_err(client_err)?;
            if vv.cell.id() != id || vv.tx != *vtx {
                return Err(client_err(FilesErr {
                    code: "E_FILES_DOC",
                    detail: format!("receipt {vhash}: its cell or tx is not the entry's"),
                }));
            }
            // The store takes a version only later than the latest it holds (NotLater); an older one is answered from
            // the receipt as fetched, and is not stored.
            // A read as of an instant stores the versions up to it only (the store's latest must not be a later one).
            let within = reference.asof.is_none() || vtx.as_str() <= at.as_str();
            let newer = within
                && match self.store.latest(&id).map_err(store_err)? {
                    Some(l) => l.tx.as_str() < vtx.as_str(),
                    None => true,
                };
            if newer {
                self.store_version(&id, vtx, &vbytes)?;
            }
        }
        let (bytes, v) = self.files_receipt(files, &hash).map_err(client_err)?;
        // The cell is held (the index, as import_receipt holds it), without the namespace step of import_receipt.
        self.index
            .hold_cell(
                &crate::index::HeldCell {
                    cell_id: id.clone(),
                    host: files.host.clone(),
                    rest: crate::fetch::cell_rest(&cell),
                    slice: None,
                },
                &self.now(),
            )
            .map_err(store_err)?;
        if v.cell.id() != id || v.tx != tx || v.asof != asof {
            return Err(client_err(FilesErr {
                code: "E_FILES_DOC",
                detail: format!("receipt {hash}: its cell, tx and asof are not the entry's"),
            }));
        }
        let r = json::parse(&bytes).map_err(|e| client_err(FilesErr { code: "E_FILES_DOC", detail: e.to_string() }))?;
        let (status, outcome) = if r.get("withdrawn").is_some() { (404, "not_covered") } else { (200, "ok") };
        let mut m = vec![
            ("fn_hash".to_string(), Value::String(b.fn_hash.clone())),
            ("outcome".to_string(), Value::String(outcome.into())),
            ("receipt".to_string(), r.clone()),
            ("trust".to_string(), Value::String(trust_of(&bytes, files).into())),
        ];
        if let Some(w) = r.get("withdrawn") {
            m.push(("reason".into(), w.clone()));
        }
        let body = Value::Object(m).to_jcs();
        let req = Request::new(&id, req_asof)
            .map_err(|e| ClientError { code: ErrorCode::InputUnavailable, detail: format!("the request: {e:?}") })?;
        answered(status, body, &files.keys, &req)
    }

    /// Where the computed output `cell_id` of a files host is held: `files-computed/<host>/<cell id>.json`, a pointer
    /// to the host's receipt of it (kept in the store) with the call it answers.
    fn computed_path(&self, host: &str, cell_id: &str) -> std::path::PathBuf {
        self.config
            .data_dir
            .join("files-computed")
            .join(safe_segment(host))
            .join(format!("{}.json", safe_segment(cell_id)))
    }

    /// Holds the host's receipt `receipt_hash` of the computed output `cell_id` (the answer to `rest`), so a later read
    /// is answered from the home. Best effort, written whole and renamed.
    pub(crate) fn keep_computed(&self, host: &str, cell_id: &str, rest: &str, receipt_hash: &str) {
        let doc = Value::Object(vec![
            ("host".into(), Value::String(host.to_string())),
            ("receipt".into(), Value::String(receipt_hash.to_string())),
            ("rest".into(), Value::String(rest.to_string())),
        ]);
        let path = self.computed_path(host, cell_id);
        let Some(dir) = path.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, doc.to_jcs()).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// The held answer (the envelope) for the computed output `cell_id` of `fn_hash`, when the home holds the host's
    /// receipt of it: no request is made.
    pub(crate) fn held_computed(&self, files: &FilesHost, cell_id: &str, fn_hash: &str) -> Option<Vec<u8>> {
        let doc = json::parse(&std::fs::read(self.computed_path(&files.host, cell_id)).ok()?).ok()?;
        let hash = doc.get("receipt").and_then(Value::as_str)?;
        let bytes = self.store.receipt(hash)?;
        let r = Receipt::from_json(&bytes).ok()?;
        if r.cell().id() != cell_id || r.cell().fn_hash != fn_hash || r.signer_host() != files.host {
            return None;
        }
        let receipt = json::parse(&bytes).ok()?;
        let body = Value::Object(vec![
            ("fn_hash".to_string(), Value::String(fn_hash.to_string())),
            ("outcome".to_string(), Value::String("ok".into())),
            ("receipt".to_string(), receipt),
            ("trust".to_string(), Value::String(trust_of(&bytes, files).into())),
        ]);
        Some(body.to_jcs())
    }

    /// The calls of the computed outputs held from files hosts (`refresh` reads them again): the host and the call.
    pub(crate) fn held_computed_calls(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Ok(hosts) = std::fs::read_dir(self.config.data_dir.join("files-computed")) else { return out };
        for h in hosts.flatten() {
            let Ok(files) = std::fs::read_dir(h.path()) else { continue };
            for f in files.flatten() {
                let Ok(bytes) = std::fs::read(f.path()) else { continue };
                let Ok(doc) = json::parse(&bytes) else { continue };
                if let (Some(host), Some(rest)) =
                    (doc.get("host").and_then(Value::as_str), doc.get("rest").and_then(Value::as_str))
                {
                    out.push((host.to_string(), rest.to_string()));
                }
            }
        }
        out
    }

    /// Lets go of the held computed output `cell_id`.
    pub(crate) fn drop_computed(&self, host: &str, cell_id: &str) {
        let _ = std::fs::remove_file(self.computed_path(host, cell_id));
    }

    /// [`files_slice_as_of_refusal`](Self::files_slice_as_of_refusal) for `name` when its host is a files host that may be asked.
    pub(crate) fn files_rebound_refusal(&self, name: &str, at: &str) -> Option<String> {
        let host = crate::fetch::host_of(name);
        if is_unrooted(host) || self.may_fetch(host).is_err() {
            return None;
        }
        let files = self.files_host(host).ok().flatten()?;
        self.files_slice_as_of_refusal(&files, name, at)
    }

    /// The refusal of a slice read as of `at` of a function the folder has rebound since (9.10): its member pages are
    /// the current function's, and the old function's are no longer linked. `None` when the function bound at `at` is
    /// the one now bound (or there is no `at`), so the members file is its own.
    pub(crate) fn files_slice_as_of_refusal(&self, files: &FilesHost, name: &str, at: &str) -> Option<String> {
        let list = self.files_bindings(files, name).ok().flatten()?;
        let then = binding_at(&list, at)?;
        let now = binding_at(&list, END)?;
        if then.fn_hash == now.fn_hash {
            return None;
        }
        let since =
            list.iter().find(|b| b.since.as_str() > at).map(|b| b.since.clone()).unwrap_or_else(|| now.since.clone());
        Some(format!(
            "{name} was rebound at {since}; a slice of it as of {at} cannot be read from this folder (its members before the rebind are not kept). Single cells can be read."
        ))
    }

    /// A `not_covered` answer of the files host (no receipt), as the mesh gives it, checked against the request.
    fn not_covered(
        &self,
        files: &FilesHost,
        asof: Option<&str>,
        fn_hash: Option<&str>,
        error: &str,
    ) -> Result<Fetched, ClientError> {
        let mut m = vec![("outcome".to_string(), Value::String("not_covered".into()))];
        if let Some(h) = fn_hash {
            m.push(("fn_hash".into(), Value::String(h.into())));
        }
        if !error.is_empty() {
            m.push(("error".into(), Value::String(error.into())));
        }
        let body = Value::Object(m).to_jcs();
        let req = Request::new(&"0".repeat(64), asof)
            .map_err(|e| ClientError { code: ErrorCode::InputUnavailable, detail: format!("the request: {e:?}") })?;
        let _ = files;
        answered(404, body, &files.keys, &req)
    }

    /// The cell ids and arguments of the members of `name` that `keep` takes, in the order of the members file.
    ///
    /// Member pages are append-only (9.10): a page that has a `next` holds 1,000 members and never changes. Such a
    /// page is kept in the home once read, and a later cold read follows the chain, indexed in the home by function, `fn_hash` and first argument, without a request or a read of the kept file; it fetches
    /// the function's last page again (the one with no `next`, which grows) and a full page only when it is not yet
    /// kept. The page count is the chain's: page 1 is `members/<name>.json`, and each page's `next` names the following
    /// one. Kept pages are dropped when the binding's `fn_hash` is not the one they name (a rebind).
    fn files_member_ids(
        &self,
        files: &FilesHost,
        name: &str,
        keep: &dyn Fn(&Value) -> bool,
        pattern: Option<&datumesh_engine::SlicePattern>,
    ) -> Result<Vec<String>, FilesErr> {
        let current =
            self.files_bindings(files, name)?.and_then(|list| binding_at(&list, END).map(|b| b.fn_hash.clone()));
        // The kept files are written by a second thread, while this one goes on with the next page.
        let (tx, rx) = std::sync::mpsc::channel::<(usize, String, Vec<u8>)>();
        std::thread::scope(|sc| {
            sc.spawn(move || {
                for (page, h, bytes) in rx {
                    self.keep_page(files, name, page, &h, &bytes);
                }
            });
            let read = || -> Result<Vec<String>, FilesErr> {
                let mut ids = Vec::new();
                let mut url = files.url("members", &[("name", name)])?;
                let mut page = 1usize;
                // When the pattern fixes the first argument, the first-argument values it takes (found once, by the index).
                let mut firsts: Option<Option<Vec<String>>> = None;
                loop {
                    // A full page indexed in the home is read from the index: its kept file is not read, nor fetched again.
                    let indexed = match &current {
                        Some(h) => self.index.files_page_next(&files.host, name, h, page).ok().flatten(),
                        None => None,
                    };
                    if let (Some(h), Some(next)) = (&current, indexed) {
                        let narrowed = match (pattern, &mut firsts) {
                            (Some(p), f) => f
                                .get_or_insert_with(|| self.first_arg_values(&files.host, name, h, p))
                                .as_ref()
                                .map(|v| self.index.files_page_members_first(&files.host, name, h, page, v)),
                            _ => None,
                        };
                        let rows =
                            narrowed.unwrap_or_else(|| self.index.files_page_members(&files.host, name, h, page));
                        if let Ok(rows) = rows {
                            for (id, args) in rows {
                                if json::parse(args.as_bytes()).map(|a| keep(&a)).unwrap_or(false) {
                                    ids.push(id);
                                }
                            }
                            if !next.starts_with(&files.origin()) {
                                return files_err("E_FILES_DOC", format!("{url}: next is not on the host"));
                            }
                            url = next;
                            page += 1;
                            continue;
                        }
                    }
                    let Some(bytes) = self.file_at(&url)? else { break };
                    let (members, next) = parse_members(&bytes, name, &files.host)
                        .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("{url}: {e}") })?;
                    if let (Some(h), Some(n)) = (&current, &next) {
                        let _ = tx.send((page, h.clone(), bytes));
                        let rows: Vec<(String, String, String)> = members
                            .iter()
                            .map(|(id, args)| {
                                let first = match args {
                                    Value::Object(m) => m.first().map(|(_, v)| jcs_text(v)).unwrap_or_default(),
                                    _ => String::new(),
                                };
                                (id.clone(), first, jcs_text(args))
                            })
                            .collect();
                        let _ = self.index.put_files_page(&files.host, name, h, page, n, &rows);
                    }
                    for (id, args) in members {
                        if keep(&args) {
                            ids.push(id);
                        }
                    }
                    match next {
                        None => break,
                        Some(n) => {
                            if !n.starts_with(&files.origin()) {
                                return files_err("E_FILES_DOC", format!("{url}: next is not on the host"));
                            }
                            url = n;
                            page += 1;
                        }
                    }
                }
                Ok(ids)
            };
            let r = read();
            drop(tx);
            r
        })
    }

    /// The first-argument values (as indexed) the pattern takes, when it fixes the function's first argument (a value, not
    /// open or a range); `None` otherwise. The first argument is the first of a member's arguments in the members file.
    fn first_arg_values(
        &self,
        host: &str,
        name: &str,
        fn_hash: &str,
        pattern: &datumesh_engine::SlicePattern,
    ) -> Option<Vec<String>> {
        let (sample, firsts) = self.index.files_first_args(host, name, fn_hash).ok()?;
        let Value::Object(m) = json::parse(sample?.as_bytes()).ok()? else { return None };
        let key = m.first()?.0.clone();
        let one = pattern.iter().find(|(k, _)| **k == key).map(|(_, p)| p)?;
        if !matches!(one, datumesh_engine::Pattern::Value(_)) {
            return None;
        }
        let sub: datumesh_engine::SlicePattern = std::iter::once((key.clone(), one.clone())).collect();
        let mut out = Vec::new();
        for f in firsts {
            let v = json::parse(f.as_bytes()).ok()?;
            let cell = Value::Object(vec![
                ("args".into(), Value::Object(vec![(key.clone(), v)])),
                ("fn".into(), Value::String("x".into())),
                ("fn_hash".into(), Value::String(fn_hash.to_string())),
                ("ns".into(), Value::String("x".into())),
            ]);
            let c = datumesh_core::Cell::from_value(&cell).ok()?;
            if crate::fetch::matches_pattern(&sub, &c.args) {
                out.push(f);
            }
        }
        Some(out)
    }

    /// Where page `page` of `name`'s members of `files` is kept in the home.
    fn kept_path(&self, files: &FilesHost, name: &str, page: usize) -> std::path::PathBuf {
        let safe = |s: &str| -> String {
            s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
        };
        let mut dir = self.config.data_dir.join("files-members").join(safe(&files.host));
        dir.push(format!("{}@{page}.json", safe(&name.replace('/', "~"))));
        dir
    }

    /// Keeps a full page (best effort: a failure to write only costs a fetch next time). Written whole, then renamed.
    fn keep_page(&self, files: &FilesHost, name: &str, page: usize, fn_hash: &str, bytes: &[u8]) {
        let named = json::parse(bytes).ok().and_then(|d| d.get("fn_hash").and_then(Value::as_str).map(str::to_string));
        if named.as_deref() != Some(fn_hash) {
            return;
        }
        let path = self.kept_path(files, name, page);
        let Some(dir) = path.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Every version of each cell of `ids`, with its receipt, in the order of `ids` and of each cell's versions. The
    /// cells are fetched [`MAX_CONNECTIONS_A_HOST`] at a time (see [`in_parallel`]).
    fn files_cells_receipts(&self, files: &FilesHost, ids: &[String]) -> Result<Vec<Receipt>, FilesErr> {
        let one = |id: &String| -> Result<Vec<Receipt>, FilesErr> {
            let mut out = Vec::new();
            for (_tx, _asof, hash) in self.files_versions(files, id)? {
                let (bytes, v) = self.files_receipt(files, &hash)?;
                if v.cell.id() != *id {
                    return files_err("E_FILES_DOC", format!("the member {id}: a receipt of another cell"));
                }
                let r = Receipt::from_json(&bytes)
                    .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("{hash}: {e}") })?;
                out.push(r);
            }
            Ok(out)
        };
        Ok(in_parallel(ids, one)?.into_iter().flatten().collect())
    }

    /// The lineage of a receipt read from the files, into the store: every input receipt (verified by section 10 with
    /// the host's keys, recursively) and the manifest of every slice entry (its members hash checked against the entry,
    /// its members' receipts kept), so the receipt verifies offline. The files document's `manifest` member says where
    /// a manifest is.
    pub(crate) fn files_import_lineage(&self, files: &FilesHost, receipt: &Receipt) -> Result<(), FilesErr> {
        let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut level: Vec<String> = receipt.inputs().to_vec();
        while !level.is_empty() {
            let mut hashes: Vec<String> = Vec::new();
            for entry in level.drain(..) {
                if !seen.insert(entry.clone()) {
                    continue;
                }
                match entry.strip_prefix("slice:").and_then(|r| r.split_once(':')) {
                    Some((slice_id, members_hash)) => {
                        let url = files.url("manifest", &[("slice_id", slice_id), ("members_hash", members_hash)])?;
                        let bytes = self.listed_file(&url)?;
                        let m = datumesh_core::Manifest::from_json(&bytes)
                            .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("{url}: {e}") })?;
                        if m.entry() != entry {
                            return files_err(
                                "E_FILES_DOC",
                                format!("{url}: a manifest of {}, not of {entry}", m.entry()),
                            );
                        }
                        self.store
                            .put_manifest(&bytes)
                            .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("{url}: store: {e}") })?;
                        hashes.extend(m.members().iter().cloned());
                    }
                    None => hashes.push(entry),
                }
            }
            hashes.retain(|h| seen.insert(format!("receipt:{h}")));
            let fetched = in_parallel(&hashes, |h: &String| self.files_receipt(files, h))?;
            for ((bytes, _), _h) in fetched.iter().zip(&hashes) {
                self.store
                    .put_receipt(bytes)
                    .map_err(|e| FilesErr { code: "E_FILES_DOC", detail: format!("store: {e}") })?;
                let r =
                    Receipt::from_json(bytes).map_err(|e| FilesErr { code: "E_FILES_DOC", detail: e.to_string() })?;
                level.extend(r.inputs().iter().cloned());
            }
        }
        Ok(())
    }

    /// The members of a function on the files host that `keep` takes (by the arguments the members file gives), each
    /// with every version of its cell: the receipts a slice read keeps, in the order of the members file and of each
    /// cell's versions. Only a slice's members are fetched, so the receipts of the others are not.
    pub(crate) fn files_members_where(
        &self,
        files: &FilesHost,
        name: &str,
        keep: &dyn Fn(&Value) -> bool,
        pattern: Option<&datumesh_engine::SlicePattern>,
    ) -> Result<Vec<Receipt>, FilesErr> {
        let ids = self.files_member_ids(files, name, keep, pattern)?;
        self.files_cells_receipts(files, &ids)
    }
}

/// The canonical JSON of `v`, as text.
fn jcs_text(v: &Value) -> String {
    String::from_utf8_lossy(&v.to_jcs()).into_owned()
}

/// Maps `f` over `items` on up to [`MAX_CONNECTIONS_A_HOST`] threads (the blocking client, no async runtime), the results
/// in the order of `items`; the first failure in that order is the one reported, and the items after a failure are not
/// started.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    f: impl Fn(&T) -> Result<R, FilesErr> + Sync,
) -> Result<Vec<R>, FilesErr> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;
    let workers = MAX_CONNECTIONS_A_HOST.min(items.len());
    if workers <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let results: Vec<Mutex<Option<Result<R, FilesErr>>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= items.len() || failed.load(Ordering::SeqCst) {
                    break;
                }
                let r = f(&items[i]);
                if r.is_err() {
                    failed.store(true, Ordering::SeqCst);
                }
                *results[i].lock().unwrap_or_else(|p| p.into_inner()) = Some(r);
            });
        }
    });
    let mut out = Vec::with_capacity(items.len());
    for slot in results {
        match slot.into_inner().unwrap_or_else(|p| p.into_inner()) {
            Some(Ok(r)) => out.push(r),
            Some(Err(e)) => return Err(e),
            None => break,
        }
    }
    Ok(out)
}

/// The reply of a reader failure: the files code and its detail (E_FILES_DOC, E_KEY_UNAVAILABLE, E_KEY_DOC) or the
/// client's code as the resolver always gave it.
pub(crate) fn error_reply(e: &ClientError) -> crate::resolver::Reply {
    match files_code(e) {
        Some(code) => files_reply(&code, e.detail.split_once(": ").map(|(_, d)| d).unwrap_or("").to_string()),
        None => crate::resolver::Reply::client_failure(e),
    }
}

/// A failure of a files host, as the reply of a read: an `error` envelope with its code.
pub(crate) fn files_reply(code: &str, detail: String) -> crate::resolver::Reply {
    let body = Value::Object(vec![
        ("error".into(), Value::String(code.into())),
        ("outcome".into(), Value::String("error".into())),
    ])
    .to_jcs();
    let mut r = crate::resolver::Reply::new(502, body, crate::resolver::Source::Fetched);
    r.detail = Some(detail);
    r
}
