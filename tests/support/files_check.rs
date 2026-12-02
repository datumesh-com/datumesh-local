//! The checks of a host of plain files (SPEC.md 9.10, spec-0.7.1; CONTRACT-files-publishing F2), reimplemented from the
//! spec's reference checker `tools/files.py` so that the tests do not read the spec repository. `files_check_vectors.rs`
//! runs them over the spec's vectors (copied to `tests/data/spec-0.7.1/`, see its `SOURCE.txt`), so what these checks
//! accept and refuse is what the spec's checker does.
//!
//! - [`resolve_files`]: the files document with the key document (9.10 steps 1-6);
//! - [`check_bindings`], [`check_versions_page`], [`check_members_page`], [`check_catalog`]: the index files and the
//!   catalogue;
//! - [`pick`]: the version a reader takes from a versions file for an `asof` (the 5.5 `ok` rule, D131), verified by
//!   section 10 with the key document alone.
//!
//! Every failure of the files document, an index file or the catalogue is `E_FILES_DOC`; a receipt that fails section 10
//! is reported with that section's code.

#![allow(dead_code)]

use datumesh_core::json::{self, Value};
use datumesh_core::lexical;
use datumesh_core::{Cell, Keys};

/// The protocol of the key document and the files document.
pub const PROTO: &str = "datumesh/1";
/// Entries a page of a versions or members file holds at most (9.10, D130).
pub const PAGE: usize = 1000;
/// The members of `files` and their placeholders, each exactly once (9.10).
pub const FILES_MEMBERS: &[(&str, &[&str])] = &[
    ("bindings", &["name"]),
    ("blob", &["sha256"]),
    ("catalog", &[]),
    ("descriptor", &["hash"]),
    ("manifest", &["slice_id", "members_hash"]),
    ("members", &["name"]),
    ("receipt", &["hash"]),
    ("versions", &["cell_id"]),
];
pub const FILES_REQUIRED: &[&str] = &["bindings", "descriptor", "receipt", "versions"];
/// The five facet keys (16.8).
const FACETS: &[&str] = &["domain", "frequency", "measure", "region", "thing"];

/// A failure: its code (`E_FILES_DOC`, `E_KEY_DOC`, `E_KEY_UNAVAILABLE`, or a section 10 code) and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub code: String,
    pub detail: String,
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

pub type Checked<T> = Result<T, Fail>;

fn fail<T>(code: &str, detail: impl Into<String>) -> Checked<T> {
    Err(Fail { code: code.into(), detail: detail.into() })
}

fn files_doc<T>(detail: impl Into<String>) -> Checked<T> {
    fail("E_FILES_DOC", detail)
}

/// A retrieval as in 9.3: the status (only the integer 200 is a document) and the body, when there is one.
#[derive(Debug, Clone)]
pub struct Retrieved {
    pub status: Option<u16>,
    pub body: Option<Vec<u8>>,
}

impl Retrieved {
    pub fn ok(body: impl Into<Vec<u8>>) -> Retrieved {
        Retrieved { status: Some(200), body: Some(body.into()) }
    }
    pub fn status(status: u16) -> Retrieved {
        Retrieved { status: Some(status), body: None }
    }
    /// The `https` member of a vector's environment: `{"status": <integer or other>, "body"?: <text>}`.
    pub fn from_env(env: Option<&Value>) -> Retrieved {
        let https = env.and_then(|e| e.get("https"));
        let status = https
            .and_then(|h| h.get("status"))
            .and_then(Value::as_number_text)
            .and_then(|t| t.parse::<u16>().ok().filter(|_| !t.contains('.')));
        let body = https.and_then(|h| h.get("body")).and_then(Value::as_str).map(|b| b.as_bytes().to_vec());
        Retrieved { status, body }
    }
    fn document(&self, code: &str, no_body: &str) -> Checked<&[u8]> {
        if self.status != Some(200) {
            return fail(code, format!("https document: {:?}", self.status));
        }
        match &self.body {
            Some(b) => Ok(b),
            None => fail(no_body, "a 200 response without a document"),
        }
    }
}

fn parse(bytes: &[u8], what: &str) -> Checked<Value> {
    json::parse(bytes).or_else(|e| files_doc(format!("the {what} is not strict JSON: {e}")))
}

fn instant(v: Option<&Value>, path: &str) -> Checked<String> {
    match v.and_then(Value::as_str) {
        Some(s) if lexical::check_instant(s, path).is_ok() => Ok(s.to_string()),
        _ => files_doc(format!("{path}: an instant (3.3)")),
    }
}

fn hex64(v: Option<&Value>, path: &str) -> Checked<String> {
    match v.and_then(Value::as_str) {
        Some(s) if s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) => {
            Ok(s.to_string())
        }
        _ => files_doc(format!("{path}: 64 lowercase hex digits")),
    }
}

/// Whether a host (or a namespace) is unrooted (2.5): its last label is `invalid`.
pub fn is_unrooted(host: &str) -> bool {
    datumesh_core::is_unrooted(host)
}

/// The origin of a loopback URL (9.6 since spec-0.5.0): `http://` 127.0.0.1, [::1] or localhost, an optional port of 1
/// to 65535 without leading zeros, then `/`; printable ASCII, at most 512 characters.
pub fn loopback_origin(u: &str) -> Option<&str> {
    if u.len() > 512 || !u.bytes().all(|c| (0x21..=0x7e).contains(&c)) {
        return None;
    }
    let rest = u.strip_prefix("http://")?;
    let (authority, _) = rest.split_once('/')?;
    let (host, after) = match authority.strip_prefix("[::1]") {
        Some(after) => ("[::1]", after),
        None => {
            let i = authority.find(':').unwrap_or(authority.len());
            (&authority[..i], &authority[i..])
        }
    };
    if !matches!(host, "127.0.0.1" | "[::1]" | "localhost") {
        return None;
    }
    if !after.is_empty() {
        let port = after.strip_prefix(':')?;
        if port.is_empty() || !port.bytes().all(|c| c.is_ascii_digit()) || (port.len() > 1 && port.starts_with('0')) {
            return None;
        }
        if !matches!(port.parse::<u32>(), Ok(1..=65535)) {
            return None;
        }
    }
    Some(&u[..7 + authority.len()])
}

/// A URL of a files host (9.10, by 9.6's rule for an endpoint): `https://<host>/...` (printable ASCII, at most 512
/// characters), or for an unrooted host a loopback URL. Returns its origin.
pub fn files_url(value: &Value, host: &str, path: &str) -> Checked<String> {
    let Some(u) = value.as_str() else { return files_doc(format!("{path}: a URL")) };
    if is_unrooted(host) {
        if let Some(o) = loopback_origin(u) {
            return Ok(o.to_string());
        }
    }
    let printable = u.len() > "https://".len() && u.bytes().all(|c| (0x21..=0x7e).contains(&c));
    if !u.starts_with("https://") || !printable || u.len() > 512 {
        return files_doc(format!("{path}: an https URL of at most 512 characters (or a loopback one, unrooted)"));
    }
    if !u.starts_with(&format!("https://{host}/")) {
        return files_doc(format!("{path}: a URL on this host: it begins https://{host}/"));
    }
    Ok(format!("https://{host}"))
}

/// The files document's known members (ascending by name), as the procedure returns them.
pub type FilesDoc = Vec<(String, String)>;

/// A files host (9.10 steps 1-6): its key document and its files document. Returns the known members of `files`.
pub fn resolve_files(host: &str, keys: &Retrieved, files: &Retrieved) -> Checked<FilesDoc> {
    let key_text = keys.document("E_KEY_UNAVAILABLE", "E_KEY_DOC")?; // 1. the key document (9.3)
    let files_text = files.document("E_FILES_DOC", "E_FILES_DOC")?; // 2. the files document
    let keydoc = match json::parse(key_text) {
        // 3. both strict JSON
        Ok(v) => v,
        Err(_) => return fail("E_KEY_DOC", "the key document is not strict JSON"),
    };
    let doc = parse(files_text, "files document")?;
    if doc.as_object().is_none() {
        return files_doc("the files document is an object");
    }
    // 4. the two documents describe the same host (as 9.6 step 4)
    if let Some(h) = keydoc.as_object().and_then(|_| keydoc.get("host")).and_then(Value::as_str) {
        if h != host {
            return files_doc("the key document names another host");
        }
    }
    if doc.get("host").and_then(Value::as_str) != Some(host) {
        return files_doc("the files document names another host");
    }
    if doc.get("proto").and_then(Value::as_str) != Some(PROTO) {
        return files_doc("the files document's proto is not datumesh/1");
    }
    if let Some(p) = keydoc.as_object().and_then(|_| keydoc.get("proto")).and_then(Value::as_str) {
        if p != PROTO {
            return files_doc("the key document and the files document disagree on proto");
        }
    }
    // 5. the key document's own rules (9.2)
    if let Err(e) = datumesh_core::key_document_from_response(host, 200, Some(key_text)) {
        return fail("E_KEY_DOC", e.to_string());
    }
    // 6. the members of files; unknown members are ignored
    let Some(members) = doc.get("files").and_then(Value::as_object) else {
        return files_doc("files is an object");
    };
    for r in FILES_REQUIRED {
        if !members.iter().any(|(k, _)| k == r) {
            return files_doc(format!("the member {r} is required"));
        }
    }
    let mut sorted: Vec<&(String, Value)> = members.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut origin: Option<String> = None;
    let mut known = Vec::new();
    for (name, value) in sorted {
        let Some((_, placeholders)) = FILES_MEMBERS.iter().find(|(m, _)| m == name) else { continue };
        let path = format!("$.files.{name}");
        let o = files_url(value, host, &path)?;
        match &origin {
            Some(first) if *first != o => return files_doc(format!("{path}: every URL has one origin, {first}")),
            None => origin = Some(o),
            _ => {}
        }
        let mut rest = value.as_str().unwrap_or_default().to_string();
        for p in placeholders.iter() {
            let ph = format!("{{{p}}}");
            if rest.matches(&ph).count() != 1 {
                return files_doc(format!("{path}: {ph} exactly once"));
            }
            rest = rest.replace(&ph, "");
        }
        if rest.contains('{') || rest.contains('}') {
            return files_doc(format!("{path}: no braces but its placeholders"));
        }
        known.push((name.clone(), value.as_str().unwrap_or_default().to_string()));
    }
    Ok(known)
}

/// One binding of a bindings file: `fn_hash` or `class_hash`, `since`, and `until` when it was closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// `fn_hash` or `class_hash`.
    pub kind: String,
    pub hash: String,
    pub since: String,
    pub until: Option<String>,
}

/// A bindings file of `name` (9.10): its bindings, checked.
pub fn bindings_of(text: &[u8], name: &str) -> Checked<Vec<Binding>> {
    let doc = parse(text, "bindings file")?;
    if doc.as_object().is_none() || doc.get("name").and_then(Value::as_str) != Some(name) {
        return files_doc("a bindings file is an object naming its name");
    }
    if lexical::check_function_name(name, "$.name").is_err() {
        return files_doc("$.name: a full function name");
    }
    let Some(Value::Array(entries)) = doc.get("bindings") else { return files_doc("bindings is an array") };
    let mut known: Vec<Binding> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let p = format!("$.bindings[{i}]");
        if e.as_object().is_none() || e.get("fn_hash").is_some() == e.get("class_hash").is_some() {
            return files_doc(format!("{p}: exactly one of fn_hash and class_hash"));
        }
        let kind = if e.get("fn_hash").is_some() { "fn_hash" } else { "class_hash" };
        let hash = hex64(e.get(kind), &format!("{p}.{kind}"))?;
        let since = instant(e.get("since"), &format!("{p}.since"))?;
        let until = match e.get("until") {
            None => None,
            Some(u) => {
                let u = instant(Some(u), &format!("{p}.until"))?;
                if u <= since {
                    return files_doc(format!("{p}.until: later than since"));
                }
                Some(u)
            }
        };
        if let Some(before) = known.last() {
            if since <= before.since {
                return files_doc(format!("{p}.since: bindings are strictly ascending by since"));
            }
            if before.until.as_ref().is_some_and(|u| since < *u) {
                return files_doc(format!("{p}.since: a binding starts at or after the close of the one before"));
            }
        }
        known.push(Binding { kind: kind.into(), hash, since, until });
    }
    Ok(known)
}

/// A bindings file of `name`; the binding open at `asof` (9.10: the last whose `since` is at or before it, unless its
/// `until` is at or before it), `None` when the name is unbound then.
pub fn check_bindings(text: &[u8], name: &str, asof: &str) -> Checked<Option<Binding>> {
    let known = bindings_of(text, name)?;
    let open: Vec<&Binding> = known.iter().filter(|b| b.since.as_str() <= asof).collect();
    match open.last() {
        Some(b) if b.until.as_ref().is_none_or(|u| u.as_str() > asof) => Ok(Some((*b).clone())),
        _ => Ok(None),
    }
}

fn check_next(doc: &Value, host: &str, count: usize) -> Checked<()> {
    if let Some(n) = doc.get("next") {
        files_url(n, host, "$.next")?;
        if count != PAGE {
            return files_doc(format!("a page with next holds exactly {PAGE} entries"));
        }
    }
    Ok(())
}

/// One entry of a versions file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub tx: String,
    pub asof: String,
    pub receipt: String,
}

/// One page of a versions file of the cell `cell_id` on `host` (9.10): its entries, and its `next` when it has one.
pub fn check_versions_page(text: &[u8], cell_id: &str, host: &str) -> Checked<(Vec<Version>, Option<String>)> {
    let doc = parse(text, "versions file")?;
    let Some(cell) = doc.as_object().and_then(|_| doc.get("cell")) else {
        return files_doc("a versions file is an object with a cell");
    };
    let parsed = Cell::from_value(cell).or_else(|e| files_doc(format!("$.cell: {e}")))?;
    if cell.get("fn_hash").is_none() || parsed.is_slice() || parsed.id() != cell_id {
        return files_doc("the file's cell is not the cell requested");
    }
    let versions = match doc.get("versions") {
        Some(Value::Array(v)) if v.len() <= PAGE => v,
        _ => return files_doc(format!("versions is an array of at most {PAGE} entries")),
    };
    let mut out: Vec<Version> = Vec::new();
    for (i, v) in versions.iter().enumerate() {
        let p = format!("$.versions[{i}]");
        if v.as_object().is_none() {
            return files_doc(format!("{p}: an object"));
        }
        let tx = instant(v.get("tx"), &format!("{p}.tx"))?;
        let asof = instant(v.get("asof"), &format!("{p}.asof"))?;
        let receipt = hex64(v.get("receipt"), &format!("{p}.receipt"))?;
        if asof < tx {
            return files_doc(format!("{p}: tx <= asof (8.2)"));
        }
        if let Some(prev) = out.last() {
            if (tx.as_str(), receipt.as_str()) <= (prev.tx.as_str(), prev.receipt.as_str()) {
                return files_doc(format!("{p}: strictly ascending by tx, then receipt hash"));
            }
        }
        out.push(Version { tx, asof, receipt });
    }
    check_next(&doc, host, out.len())?;
    Ok((out, doc.get("next").and_then(Value::as_str).map(str::to_string)))
}

/// One member of a members file.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub cell_id: String,
    /// The JSON of its arguments, as written.
    pub args: Value,
}

/// One page of a members file of the function `name` on `host` (9.10): its `fn_hash`, its members, and its `next`.
pub fn check_members_page(text: &[u8], name: &str, host: &str) -> Checked<(String, Vec<Member>, Option<String>)> {
    let doc = parse(text, "members file")?;
    if doc.as_object().is_none() || doc.get("name").and_then(Value::as_str) != Some(name) {
        return files_doc("a members file is an object naming its function");
    }
    if lexical::check_function_name(name, "$.name").is_err() {
        return files_doc("$.name: a full function name");
    }
    let fn_hash = hex64(doc.get("fn_hash"), "$.fn_hash")?;
    let (ns, f) = name.rsplit_once('/').unwrap();
    let members = match doc.get("members") {
        Some(Value::Array(m)) if m.len() <= PAGE => m,
        _ => return files_doc(format!("members is an array of at most {PAGE} entries")),
    };
    let mut out: Vec<Member> = Vec::new();
    for (i, m) in members.iter().enumerate() {
        let p = format!("$.members[{i}]");
        if m.as_object().is_none() {
            return files_doc(format!("{p}: an object"));
        }
        let cell_id = hex64(m.get("cell_id"), &format!("{p}.cell_id"))?;
        let Some(args) = m.get("args") else { return files_doc(format!("{p}.args: required")) };
        let cell = Value::Object(vec![
            ("args".into(), args.clone()),
            ("fn".into(), Value::String(f.into())),
            ("fn_hash".into(), Value::String(fn_hash.clone())),
            ("ns".into(), Value::String(ns.into())),
        ]);
        let parsed = Cell::from_value(&cell).or_else(|e| files_doc(format!("{p}.args: {e}")))?;
        if parsed.is_slice() {
            return files_doc(format!("{p}.args: bound (no slice marker)"));
        }
        if parsed.id() != cell_id {
            return files_doc(format!("{p}.cell_id: the id of the member's cell (4.4)"));
        }
        // Publication order, never reordered (9.10, D130 as amended 2 Dec): a cell appears once; no sort is assumed.
        if out.iter().any(|prev: &Member| prev.cell_id == cell_id) {
            return files_doc(format!("{p}: a cell appears once among the members"));
        }
        out.push(Member { cell_id, args: args.clone() });
    }
    check_next(&doc, host, out.len())?;
    Ok((fn_hash, out, doc.get("next").and_then(Value::as_str).map(str::to_string)))
}

/// An entry of the publisher's catalogue.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub name: String,
    pub kind: String,
    pub publisher: String,
    pub cells: u64,
    pub label: Option<String>,
    pub description: Option<String>,
    pub facets: Option<Value>,
}

fn check_facets(f: &Value, p: &str) -> Checked<()> {
    let Some(obj) = f.as_object().filter(|o| !o.is_empty()) else {
        return files_doc(format!("{p}: a non-empty object"));
    };
    for (k, values) in obj {
        if !FACETS.contains(&k.as_str()) {
            return files_doc(format!("{p}.{k}: not one of the five facet keys"));
        }
        let Value::Array(vs) = values else { return files_doc(format!("{p}.{k}: a list")) };
        if vs.is_empty() || vs.len() > 8 {
            return files_doc(format!("{p}.{k}: 1 to 8 names"));
        }
        let mut names: Vec<&str> = Vec::new();
        for v in vs {
            let Some(s) = v.as_str() else { return files_doc(format!("{p}.{k}: a string")) };
            if lexical::check_name(s, p).is_err() || s.len() > 32 {
                return files_doc(format!("{p}.{k}: a name of at most 32 bytes"));
            }
            names.push(s);
        }
        if names.windows(2).any(|w| w[0] >= w[1]) {
            return files_doc(format!("{p}.{k}: ascending and unique"));
        }
    }
    Ok(())
}

/// The publisher's catalogue of `host` (9.10): `{host, proto, generated, entries}`; returns `generated` and the entries.
pub fn check_catalog(text: &[u8], host: &str) -> Checked<(String, Vec<CatalogEntry>)> {
    let doc = parse(text, "catalogue")?;
    if doc.as_object().is_none() || doc.get("host").and_then(Value::as_str) != Some(host) {
        return files_doc("a catalogue is an object naming the host it was fetched from");
    }
    if doc.get("proto").and_then(Value::as_str) != Some(PROTO) {
        return files_doc("proto is datumesh/1");
    }
    let generated = instant(doc.get("generated"), "$.generated")?;
    let Some(Value::Array(entries)) = doc.get("entries") else { return files_doc("entries is an array") };
    let mut out: Vec<CatalogEntry> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let p = format!("$.entries[{i}]");
        if e.as_object().is_none() {
            return files_doc(format!("{p}: an object"));
        }
        for k in ["name", "kind", "publisher", "cells"] {
            if e.get(k).is_none() {
                return files_doc(format!("{p}: an entry has {k}"));
            }
        }
        let name = match e.get("name").and_then(Value::as_str) {
            Some(n) if lexical::check_function_name(n, &p).is_ok() => n.to_string(),
            _ => return files_doc(format!("{p}.name: a full function name")),
        };
        let publisher = e.get("publisher").and_then(Value::as_str).unwrap_or_default().to_string();
        if name.split('/').next() != Some(host) || publisher != host {
            return files_doc(format!("{p}: a name under the catalogue's host, which is its publisher"));
        }
        let kind = e.get("kind").and_then(Value::as_str).unwrap_or_default().to_string();
        if kind != "function" && kind != "class" {
            return files_doc(format!("{p}.kind: function or class"));
        }
        let cells = match e.get("cells").and_then(Value::as_number_text) {
            Some(t)
                if (t == "0" || (!t.starts_with('0') && t.bytes().all(|c| c.is_ascii_digit())))
                    && t.parse::<u64>().is_ok_and(|n| n <= 9_007_199_254_740_991) =>
            {
                t.parse::<u64>().unwrap()
            }
            _ => return files_doc(format!("{p}.cells: a non-negative integer (5.5)")),
        };
        let text = |k: &str| -> Checked<Option<String>> {
            match e.get(k) {
                None => Ok(None),
                Some(v) => match v.as_str() {
                    Some(s) if !s.is_empty() && s.len() <= 1024 && lexical::check_string(s, &p).is_ok() => {
                        Ok(Some(s.to_string()))
                    }
                    _ => files_doc(format!("{p}.{k}: a string of 1 to 1024 bytes")),
                },
            }
        };
        let label = text("label")?;
        let description = text("description")?;
        let facets = e.get("facets").cloned();
        if let Some(f) = &facets {
            check_facets(f, &format!("{p}.facets"))?;
        }
        if out.last().is_some_and(|prev| name <= prev.name) {
            return files_doc(format!("{p}.name: strictly ascending by name"));
        }
        out.push(CatalogEntry { name, kind, publisher, cells, label, description, facets });
    }
    Ok((generated, out))
}

/// What a reader takes from a versions file for an `asof` (D131).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked {
    /// `ok`, or `not_covered` (no version as of then, or a withdrawal).
    pub outcome: String,
    /// The receipt hash taken, when one is.
    pub picked: Option<String>,
}

/// The keys of a key document, as a verifier holds them.
pub fn keys_of(host: &str, keydoc: &[u8]) -> Keys {
    let mut keys = Keys::new();
    keys.insert_response(host, 200, Some(keydoc));
    keys
}

/// The version of the cell `cell_id` a reader takes from the pages of its versions file, in order, for `asof` (`None`:
/// the latest in the files): of the entries whose `tx` and `asof` are both at or before it, the last in the file's
/// order. The receipt is taken from `receipt_of` (hash to JSON text) and verified by section 10 with `keys` alone; its
/// hash, cell, `tx` and `asof` must be the entry's.
pub fn pick(
    pages: &[Vec<u8>],
    cell_id: &str,
    host: &str,
    asof: Option<&str>,
    receipt_of: &dyn Fn(&str) -> Option<Vec<u8>>,
    keys: &Keys,
) -> Checked<Picked> {
    let mut entries: Vec<Version> = Vec::new();
    for (i, text) in pages.iter().enumerate() {
        let (versions, next) = check_versions_page(text, cell_id, host)?;
        if next.is_some() == (i == pages.len() - 1) {
            return files_doc("every page but the last has next, and the last has none");
        }
        if let (Some(last), Some(first)) = (entries.last(), versions.first()) {
            if (first.tx.as_str(), first.receipt.as_str()) <= (last.tx.as_str(), last.receipt.as_str()) {
                return files_doc("versions are strictly ascending across pages");
            }
        }
        entries.extend(versions);
    }
    let seen: Vec<&Version> =
        entries.iter().filter(|e| asof.is_none_or(|t| e.tx.as_str() <= t && e.asof.as_str() <= t)).collect();
    let Some(entry) = seen.last() else { return Ok(Picked { outcome: "not_covered".into(), picked: None }) };
    let Some(text) = receipt_of(&entry.receipt) else {
        return files_doc("the versions file names a receipt the host does not serve");
    };
    let hash = verify_signed(&text, keys)?;
    if hash != entry.receipt {
        return files_doc("the receipt served has another hash than the entry's");
    }
    let r = json::parse(&text).or_else(|e| files_doc(e.to_string()))?;
    let cell = r.get("cell").and_then(|c| Cell::from_value(c).ok()).map(|c| c.id());
    let field = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_string);
    if cell.as_deref() != Some(cell_id)
        || field("tx").as_ref() != Some(&entry.tx)
        || field("asof").as_ref() != Some(&entry.asof)
    {
        return files_doc("the receipt's cell, tx and asof are the entry's");
    }
    let withdrawn = r.get("withdrawn").is_some();
    Ok(Picked { outcome: if withdrawn { "not_covered" } else { "ok" }.into(), picked: Some(entry.receipt.clone()) })
}

/// Section 10 through step 6 with the key document alone (`datumesh_core::verify` with no resolver): `Ok(hash)` when
/// the signature verifies, the code otherwise. A stored cell's receipt verifies fully this way.
pub fn verify_signed(receipt: &[u8], keys: &Keys) -> Checked<String> {
    let v = datumesh_core::verify(receipt, keys, None, None);
    match (v.ok, v.hash) {
        (true, Some(h)) => Ok(h),
        _ => fail(v.code.map(|c| c.as_str()).unwrap_or("E_SIGNATURE"), v.detail),
    }
}
