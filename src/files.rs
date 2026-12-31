//! Hosts of plain files (CONTRACT-files-publishing; SPEC.md 9.10, D129 to D131): `datumesh publish --to-folder <dir>
//! --host <domain>` writes a folder that any static web server serves at the domain, and the files reader (see
//! [`read`]) reads a cell from such a host.
//!
//! The folder is the state. A run re-reads it and verifies it first (every receipt by section 10 with the folder's key
//! document, every descriptor by its hash, every index file in its layout), derives every index file from the receipts,
//! the bindings and the descriptors, and writes only what is new: content-addressed files once, index files only when
//! they grow. A run that would rewrite or remove an immutable file, or grow an index file other than at its end, is
//! refused before anything is written.
//!
//! The signing is `publish-stored`'s: the lines go through `datumesh_http::publish::publish_stored_with` into a store
//! of this run alone, seeded with the folder's descriptors, bindings and key document, so the receipts and their hashes
//! are the ones `publish` makes for the same lines, key and host.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use datumesh_core::json::{self, Value};
use datumesh_core::{lexical, Cell, Keys};
use datumesh_engine::Clock;
use datumesh_store::{SqliteStore, Store};

use crate::config::Config;
use crate::key::{key_entries, local_key_document, MachineKey};
use crate::Error;

/// The protocol of the key document and the files document.
pub(crate) const PROTO: &str = "datumesh/1";
/// Entries a page of a versions or members file holds at most (9.10, D130).
pub(crate) const PAGE: usize = 1000;
/// The keys of the files document's members, each with its placeholder (9.10).
const TEMPLATES: &[(&str, &str)] = &[
    ("bindings", "bindings/{name}.json"),
    ("catalog", "catalog.json"),
    ("descriptor", "descriptors/{hash}.json"),
    ("members", "members/{name}.json"),
    ("receipt", "receipts/{hash}.json"),
    ("versions", "versions/{cell_id}.json"),
];

const HEADERS: &str = "/receipts/*
  Cache-Control: public, max-age=31536000, immutable
/descriptors/*
  Cache-Control: public, max-age=31536000, immutable
/bindings/*
  Cache-Control: public, max-age=300
/versions/*
  Cache-Control: public, max-age=300
/members/*
  Cache-Control: public, max-age=300
/catalog.json
  Cache-Control: public, max-age=300
/.well-known/*
  Cache-Control: public, max-age=300
";

const README: &str = "This folder is a host of plain files for the Datumesh mesh protocol (SPEC.md 9.10), written by
`datumesh publish --to-folder`. Serve it as it is, at the domain named in .well-known/datumesh.json.

- .well-known/datumesh.json: the key document (the public keys that signed the receipts).
- .well-known/datumesh-files.json: where the other files are, as templates.
- receipts/<hash>.json: a signed receipt, named by its hash. Never changes: cache it for ever.
- descriptors/<fn_hash>.json: a function's descriptor, named by its hash. Never changes: cache it for ever.
- bindings/<name>.json: the bindings of a function name (which function it is bound to, and since when). Grows.
- versions/<cell_id>.json: the versions of a cell, with their receipts. Grows; a long one has pages (@2, @3, ...).
- members/<name>.json: the stored cells of a function. Grows; a long one has pages (@2, @3, ...).
- catalog.json: the functions under this host, with their cell counts. Changes when a function is added.
- .nojekyll and _headers: for GitHub Pages and Netlify (the cache rules above). Keep them.

Cache receipts/ and descriptors/ for ever; cache the index files (bindings/, versions/, members/, catalog.json) only
briefly, since new versions are added to them.
";

/// A binding of a function name (SPEC 9.10): its function hash, `since`, and `until` when it was closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) fn_hash: String,
    pub(crate) since: String,
    pub(crate) until: Option<String>,
}

/// The binding open at `at` (9.10): the last whose `since` is at or before it, unless its `until` is at or before it.
pub(crate) fn binding_at<'a>(list: &'a [Binding], at: &str) -> Option<&'a Binding> {
    let b = list.iter().rfind(|b| b.since.as_str() <= at)?;
    match &b.until {
        Some(u) if u.as_str() <= at => None,
        _ => Some(b),
    }
}

/// One receipt of a folder: its cell (as the receipt writes it, and read), its instants and its hash.
#[derive(Clone, Debug)]
pub(crate) struct Version {
    pub(crate) cell: Cell,
    pub(crate) cell_json: Value,
    pub(crate) tx: String,
    pub(crate) asof: String,
    pub(crate) hash: String,
}

impl Version {
    /// The full function name (2.3) of the cell.
    pub(crate) fn name(&self) -> String {
        format!("{}/{}", self.cell.ns, self.cell.fn_name)
    }
}

/// The publish lines' kinds this writer takes (the publish-stored format).
const LINE_KINDS: &[&str] = &["function", "formula", "catalog", "cell", "close"];

/// `datumesh publish --to-folder`: writes or grows the folder `folder` as a host of plain files of `host`. Returns the
/// report (`{added, cells, changed, folder, functions, host, key, versions}`). `inputs` are publish lines.
///
/// With `skip_unchanged` (the table import, CONTRACT-table-import.md T3), a cell line whose value the folder's latest
/// version already holds is left out, and the report counts it as `unchanged`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn publish_to_folder(
    config: &Config,
    folder: &Path,
    host: &str,
    key_arg: Option<&Path>,
    inputs: &[PathBuf],
    skip_unchanged: bool,
    own: bool,
    err: &mut dyn Write,
) -> Result<Value, Error> {
    let (mut lines, places) = read_lines(inputs, host)?;
    // A line is a function or a formula, not both: a function line that carries a formula is a formula line (route 2;
    // 0.6.1 stored it with an empty body), so its `function` key is dropped.
    for l in lines.iter_mut() {
        if let Value::Object(members) = l {
            if members.iter().any(|(k, _)| k == "formula") {
                members.retain(|(k, _)| k != "function");
            }
        }
    }
    // A member that is not read is told, once for each name; a definition's that is a slip of a known one is refused.
    let mut unread = datumesh_http::publish::UnreadMembers::default();
    for (l, at) in lines.iter_mut().zip(&places) {
        unread.take(l, || at.clone()).map_err(|e| Error::Request(format!("{at}: {e}")))?;
    }
    // A folder is for others: a private row, or a result over several restricted licences, is refused before a key is made or
    // the folder is looked at. A publisher's own rows under its own restricted terms are its own to give out.
    for (l, at) in lines.iter().zip(&places) {
        let licence = l.get("licence").and_then(Value::as_str).unwrap_or("");
        if [crate::acceptance::PRIVATE_LICENCE, crate::acceptance::LOCAL_DERIVATION_LICENCE].contains(&licence) {
            writeln!(err, "{at}: under {licence}").map_err(|e| Error::Request(e.to_string()))?;
            return Err(crate::acceptance::not_publishable(licence));
        }
    }
    // Without --own, every cell line says where its data came from (a relay's `source`); checked before a key is made.
    if !own {
        let cells: Vec<&String> =
            lines.iter().zip(&places).filter(|(l, _)| l.get("cell").is_some()).map(|(_, at)| at).collect();
        let missing: Vec<&String> = lines
            .iter()
            .zip(&places)
            .filter(|(l, _)| l.get("cell").is_some() && l.get("source").is_none())
            .map(|(_, at)| at)
            .collect();
        if let Some(first) = missing.first() {
            return Err(Error::Request(format!(
                "E_ORIGIN_UNDECLARED {} of {} cell lines carry no source (first: {first}): give --own if the data is your own, or a \"source\" {{\"name\", \"url\", \"retrieved\"}} on each line relayed from another body (import-table --relayed-from writes it)",
                missing.len(),
                cells.len()
            )));
        }
    }
    // A cell line with no tx takes the run's clock, and one with no asof takes its tx (8.2 rule 1).
    let now = datumesh_engine::SystemClock.now();
    for l in lines.iter_mut().filter(|l| l.get("cell").is_some()) {
        if let Value::Object(members) = l {
            if !members.iter().any(|(k, _)| k == "tx") {
                members.push(("tx".into(), Value::String(now.to_string())));
            }
            if !members.iter().any(|(k, _)| k == "asof") {
                let tx = members
                    .iter()
                    .find(|(k, _)| k == "tx")
                    .map(|(_, v)| v.clone())
                    .unwrap_or(Value::String(now.to_string()));
                members.push(("asof".into(), tx));
            }
        }
    }
    // The notes (units, a key made) are said once the run's refusals have been judged: a refused run says its refusal first.
    let mut notes: Vec<String> = crate::units::publish_notes(&lines);
    notes.extend(unread.warnings().iter().map(|w| format!("warning: {w}")));

    // The key: the one given, or this host's key in the configuration (made when absent, and said so on stderr).
    let key_path = match key_arg {
        Some(p) => {
            if !p.is_file() {
                return Err(Error::Key(format!("{}: no such key file", p.display())));
            }
            p.to_path_buf()
        }
        None => config.config_dir.join("keys").join(format!("{host}.key")),
    };
    // A key inside the folder would be published with it: refused before anything is written or made.
    if resolved(&key_path).starts_with(resolved(folder)) {
        return Err(Error::Request(format!(
            "E_KEY_IN_FOLDER {} is inside {}: it would be published; keep the key outside the folder",
            key_path.display(),
            folder.display()
        )));
    }
    let fresh = key_arg.is_none() && !key_path.exists();
    // A new key begins at this run's clock: what the run signs carries it, and is not of before its key.
    let key = MachineKey::load_or_create_at(&key_path, &FixedClock(now.clone()))?;
    if fresh {
        notes.push(format!("made a key for {host}: {}; keep it secret, it is never printed", key_path.display()));
    }

    // The folder as it is, verified first.
    let state = FolderState::read(folder, host, &key)?;
    check_callees(&lines, &places, &state)?;
    check_rebinds(&lines, &places, &state)?;
    for note in &notes {
        writeln!(err, "{note}").map_err(|e| Error::Request(e.to_string()))?;
    }
    let mut unchanged = 0usize;
    if skip_unchanged {
        let keep: Vec<bool> = lines.iter().map(|l| !is_unchanged(&state, host, l)).collect();
        unchanged = keep.iter().filter(|k| !**k).count();
        lines = lines.into_iter().zip(keep).filter(|(_, k)| *k).map(|(l, _)| l).collect();
    }
    let functions = lines.iter().filter(|l| l.get("function").is_some() || l.get("formula").is_some()).count();
    let cells: Vec<&Value> = lines.iter().filter(|l| l.get("cell").is_some()).collect();
    // A binding that starts later than now is written (9.7), and the name is unbound until then: said on stderr.
    let now_text = now.to_string();
    for l in &lines {
        let (Some(name), Some(bound)) =
            (l.get("function").and_then(Value::as_str), l.get("bound").and_then(Value::as_str))
        else {
            continue;
        };
        if bound > now_text.as_str() {
            writeln!(
                err,
                "warning: {name} is bound from {bound}, later than now ({now_text}): it is unbound until then, and reads before it are not covered (E_NAME_UNBOUND)"
            )
            .map_err(|e| Error::Request(e.to_string()))?;
        }
    }

    // A store of this run, seeded with the folder's descriptors, bindings and key document.
    let tmp = config.data_dir.join(format!("files-publish-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| Error::Request(format!("{}: {e}", tmp.display())))?;
    let result = publish_in(&tmp, config, folder, host, &key, &state, &lines, &cells, functions, &now, err);
    let _ = std::fs::remove_dir_all(&tmp);
    let (writes, mut report) = result?;
    let mut added = Vec::new();
    let mut changed = Vec::new();
    for (rel, bytes, existed) in writes {
        let path = folder.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::Request(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(&path, &bytes).map_err(|e| Error::Request(format!("{}: {e}", path.display())))?;
        if existed {
            changed.push(rel);
        } else {
            added.push(rel);
        }
    }
    added.sort();
    changed.sort();
    let strs = |v: Vec<String>| Value::Array(v.into_iter().map(Value::String).collect());
    report.push(("added".into(), strs(added)));
    report.push(("changed".into(), strs(changed)));
    report.push(("folder".into(), Value::String(folder.to_string_lossy().into_owned())));
    report.push(("host".into(), Value::String(host.into())));
    report.push(("key".into(), Value::String(key_path.to_string_lossy().into_owned())));
    if skip_unchanged {
        report.push(("unchanged".into(), Value::String(unchanged.to_string())));
    }
    report.sort_by(|a, b| a.0.cmp(&b.0));
    // The folder as written, checked whole (every receipt, not only this run's).
    let check = check_folder(folder, host)?;
    writeln!(err, "{}", check.line(&folder.to_string_lossy())).map_err(|e| Error::Request(e.to_string()))?;
    if !check.ok() {
        for f in &check.failures {
            writeln!(err, "{f}").map_err(|e| Error::Request(e.to_string()))?;
        }
        return Err(Error::Request(format!(
            "E_FOLDER_CHECK {} of {} receipts verify after writing {}: a bug, not a mistake of yours; the files stay as written",
            check.verified,
            check.receipts,
            folder.display()
        )));
    }
    Ok(Value::Object(report))
}

/// Records the names a formula reads, and finds none.
struct Recorder(std::sync::Mutex<Vec<String>>);

impl datumesh_formula::definition::Callees for Recorder {
    fn callee(&self, name: &str, _at: &str) -> Result<Option<datumesh_formula::definition::Callee>, String> {
        if let Ok(mut v) = self.0.lock() {
            v.push(name.to_string());
        }
        Ok(None)
    }
}

/// The folder's functions as the callees of a define: each name's latest binding.
struct FolderCallees<'a>(&'a FolderState);

impl datumesh_formula::definition::Callees for FolderCallees<'_> {
    fn callee(&self, name: &str, _at: &str) -> Result<Option<datumesh_formula::definition::Callee>, String> {
        let Some(b) = self.0.bindings.get(name).and_then(|list| list.last()) else { return Ok(None) };
        let Some(bytes) = self.0.descriptors.get(&b.fn_hash) else { return Ok(None) };
        let descriptor = json::parse(bytes).map_err(|e| e.to_string())?;
        Ok(Some(datumesh_formula::definition::Callee {
            fn_hash: b.fn_hash.clone(),
            start: b.since.clone(),
            descriptor,
        }))
    }
}

/// Whether the function or formula line `l` describes the function whose descriptor hash is `fn_hash`: the hash the
/// publish makes of it (a stored function's descriptor from its signature, a formula defined against the folder's
/// functions). A line that cannot be built here is not taken for the same.
fn describes(state: &FolderState, fn_hash: &str, l: &Value) -> bool {
    let Some(signature) = l.get("signature") else { return false };
    let built = match l.get("formula").and_then(Value::as_str) {
        Some(name) => {
            let Some(source) = l.get("source").and_then(Value::as_str) else { return false };
            let bound = l.get("bound").and_then(Value::as_str).unwrap_or_default();
            datumesh_formula::definition::define_function(
                name,
                source,
                signature,
                &Default::default(),
                &FolderCallees(state),
                bound,
            )
            .map(|d| d.fn_hash)
            .ok()
        }
        None => datumesh_core::FunctionDescriptor::from_value(&crate::fetch::stored_descriptor(signature))
            .map(|d| d.hash())
            .ok(),
    };
    built.as_deref() == Some(fn_hash)
}

/// Every formula line reads only functions that this file or the folder has: checked before anything is written.
/// A rebind carries a `bound` later than the folder's last binding of the name; one that is not is refused before
/// anything is written.
fn check_rebinds(lines: &[Value], places: &[String], state: &FolderState) -> Result<(), Error> {
    for (l, at) in lines.iter().zip(places) {
        let (Some(name), Some(bound)) =
            (l.get("function").or(l.get("formula")).and_then(Value::as_str), l.get("bound").and_then(Value::as_str))
        else {
            continue;
        };
        if let Some(last) = state.bindings.get(name).and_then(|list| list.last()) {
            // The same function again (its descriptor is the last binding's) at that binding's start is no rebind.
            if bound == last.since.as_str() && describes(state, &last.fn_hash, l) {
                continue;
            }
            if bound <= last.since.as_str() {
                return Err(Error::Request(format!(
                    "publish --to-folder: {at}: {name} is bound from {}; a rebind must start later (bound {bound}). Nothing was written.",
                    last.since
                )));
            }
        }
    }
    Ok(())
}

fn check_callees(lines: &[Value], places: &[String], state: &FolderState) -> Result<(), Error> {
    let known: BTreeSet<&str> = lines
        .iter()
        .filter_map(|l| l.get("function").or(l.get("formula")).and_then(Value::as_str))
        .chain(state.bindings.keys().map(String::as_str))
        .collect();
    for (l, at) in lines.iter().zip(places) {
        let (Some(name), Some(source), Some(signature)) =
            (l.get("formula").and_then(Value::as_str), l.get("source").and_then(Value::as_str), l.get("signature"))
        else {
            continue;
        };
        let rec = Recorder(Default::default());
        let _ = datumesh_formula::definition::define_function(
            name,
            source,
            signature,
            &Default::default(),
            &rec,
            "9999-12-31T23:59:59.999999Z",
        );
        let asked = rec.0.into_inner().unwrap_or_default();
        if let Some(missing) = asked.iter().find(|c| c.as_str() != name && !known.contains(c.as_str())) {
            return Err(Error::Request(format!(
                "publish --to-folder: {at}: {name} reads {missing}, which is neither in this file nor in the folder; publish {missing} first. Nothing was written."
            )));
        }
    }
    Ok(())
}

/// What checking a folder found: receipts verified of all, descriptors, and one line per failure.
pub(crate) struct FolderCheck {
    pub(crate) receipts: usize,
    pub(crate) verified: usize,
    pub(crate) descriptors: usize,
    pub(crate) failures: Vec<String>,
}

impl FolderCheck {
    pub(crate) fn ok(&self) -> bool {
        self.verified == self.receipts && self.failures.is_empty()
    }

    /// `checked <dir>: <n> of <m> receipts verify against its key document`.
    pub(crate) fn line(&self, dir: &str) -> String {
        format!("checked {dir}: {} of {} receipts verify against its key document", self.verified, self.receipts)
    }
}

/// The host of a folder: the first segment of the names under `bindings/` (exactly one host).
pub(crate) fn folder_host(folder: &Path) -> Result<String, Error> {
    let files = snapshot(folder)?;
    let hosts: BTreeSet<&str> = files
        .keys()
        .filter_map(|k| k.strip_prefix("bindings/"))
        .filter_map(|r| r.split('/').next())
        .map(|h| h.strip_suffix(".json").unwrap_or(h))
        .collect();
    let mut it = hosts.into_iter();
    match (it.next(), it.next()) {
        (Some(h), None) => Ok(h.to_string()),
        (None, _) => {
            Err(Error::Request(format!("{}: no bindings, so no host: give --host <domain>", folder.display())))
        }
        _ => Err(Error::Request(format!(
            "{}: more than one host under bindings/: give --host <domain>",
            folder.display()
        ))),
    }
}

/// Checks a folder on disk as `FolderState::read` does, counting instead of stopping: every receipt by section 10 with
/// the folder's key document, every descriptor by its hash, and that every receipt's descriptor is present.
pub(crate) fn check_folder(folder: &Path, host: &str) -> Result<FolderCheck, Error> {
    let files = snapshot(folder)?;
    let mut failures = Vec::new();
    let mut keys = Keys::new();
    match files.get(".well-known/datumesh.json") {
        Some(doc) => {
            if let Err(e) = datumesh_core::key_document_from_response(host, 200, Some(doc)) {
                failures.push(format!(".well-known/datumesh.json: {e}"));
            }
            keys.insert_response(host, 200, Some(doc));
        }
        None => failures.push(".well-known/datumesh.json: no key document".into()),
    }
    let mut check = FolderCheck { receipts: 0, verified: 0, descriptors: 0, failures: Vec::new() };
    let mut descriptors = BTreeSet::new();
    for (rel, bytes) in &files {
        if let Some(h) = rel.strip_prefix("descriptors/").and_then(|r| r.strip_suffix(".json")) {
            check.descriptors += 1;
            match datumesh_core::function_hash(bytes) {
                Ok(got) if got == h => {
                    descriptors.insert(h.to_string());
                }
                Ok(got) => failures.push(format!("{rel}: E_DESCRIPTOR_HASH a descriptor whose hash is {got}")),
                Err(e) => failures.push(format!("{rel}: E_DESCRIPTOR_HASH {e}")),
            }
        }
    }
    // The receipts that verify and are the ones their names say: what an `inputs` entry may name.
    let mut good: BTreeSet<String> = BTreeSet::new();
    for (rel, bytes) in &files {
        let Some(hash) = rel.strip_prefix("receipts/").and_then(|r| r.strip_suffix(".json")) else { continue };
        if verify_receipt(bytes, &keys).is_ok_and(|v| v.hash == hash) {
            good.insert(hash.to_string());
        }
    }
    for (rel, bytes) in &files {
        let Some(hash) = rel.strip_prefix("receipts/").and_then(|r| r.strip_suffix(".json")) else { continue };
        check.receipts += 1;
        match verify_receipt(bytes, &keys) {
            Err(why) => failures.push(format!("{rel}: {why}")),
            Ok(v) if v.hash != hash => {
                failures.push(format!("{rel}: E_SIGNATURE holds the receipt {}, not this name", v.hash))
            }
            Ok(v) if !descriptors.contains(&v.cell.fn_hash) => {
                failures.push(format!("{rel}: E_DESCRIPTOR_MISSING its descriptor is not in the folder"))
            }
            Ok(v) => {
                let before = failures.len();
                check_inputs(rel, bytes, &files, &good, &mut failures);
                // A value is of its function's type (8.1); a withdrawal has none.
                let d = files.get(&format!("descriptors/{}.json", v.cell.fn_hash));
                let d = d.and_then(|d| crate::fetch::parse_signature_of(d).ok());
                if let (Some(d), Ok(r)) = (d.filter(|d| d.lang == "stored"), datumesh_core::Receipt::from_json(bytes)) {
                    if let Err(e) = datumesh_core::check_return_value(&d, r.value()) {
                        failures.push(format!("{rel}: {} {}", e.code(), e.detail()));
                    }
                }
                if failures.len() == before {
                    check.verified += 1;
                }
            }
        }
    }
    check.failures = failures;
    Ok(check)
}

/// Every `inputs` entry of the receipt `rel` must resolve in the folder (`E_INPUT_UNAVAILABLE`): a receipt that
/// verifies at `receipts/<hash>.json`, or a manifest at `manifest/<slice id>/<members hash>` that is the one the entry
/// names, whose members are receipts that verify.
fn check_inputs(
    rel: &str,
    bytes: &[u8],
    files: &BTreeMap<String, Vec<u8>>,
    good: &BTreeSet<String>,
    failures: &mut Vec<String>,
) {
    let Ok(r) = json::parse(bytes) else { return };
    let Some(Value::Array(inputs)) = r.get("inputs") else { return };
    for entry in inputs.iter().filter_map(Value::as_str) {
        let Some(rest) = entry.strip_prefix("slice:") else {
            if !good.contains(entry) {
                failures.push(format!(
                    "{rel}: E_INPUT_UNAVAILABLE its input receipts/{entry}.json is not in the folder, or does not verify"
                ));
            }
            continue;
        };
        let Some((slice_id, members_hash)) = rest.split_once(':') else {
            failures.push(format!("{rel}: E_INPUT_UNAVAILABLE the input {entry} is not a slice entry"));
            continue;
        };
        let path = format!("manifest/{slice_id}/{members_hash}");
        let Some(m) = files.get(&path) else {
            failures.push(format!("{rel}: E_INPUT_UNAVAILABLE its input {entry}: {path} is not in the folder"));
            continue;
        };
        match datumesh_core::Manifest::from_json(m) {
            Ok(m) if m.entry() == entry => {
                for h in m.members().iter().filter(|h| !good.contains(*h)) {
                    failures.push(format!(
                        "{path}: E_INPUT_UNAVAILABLE its member receipts/{h}.json is not in the folder, or does not verify"
                    ));
                }
            }
            Ok(m) => failures.push(format!(
                "{path}: E_INPUT_UNAVAILABLE a manifest of {}, not of {entry} (its members hash is not the name's)",
                m.entry()
            )),
            Err(e) => failures.push(format!("{path}: E_INPUT_UNAVAILABLE not a manifest: {e}")),
        }
    }
}

/// Whether the folder's latest version of a cell line's cell already has the line's value (T3, the table import): the
/// function bound at the line's tx, the cell's id, its versions file (one page), the latest version's receipt. A cell the
/// folder does not hold, or whose versions run to another page, is changed.
fn is_unchanged(state: &FolderState, host: &str, line: &Value) -> bool {
    let read = || -> Option<bool> {
        let cell = line.get("cell")?;
        let name = cell.get("fn")?.as_str()?;
        let tx = line.get("tx")?.as_str()?;
        let (ns, f) = name.rsplit_once('/')?;
        let list = state.bindings.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let fn_hash = binding_at(list, tx)?.fn_hash.clone();
        let args = cell.get("args").cloned().unwrap_or(Value::Object(Vec::new()));
        let id = Cell::from_value(&Value::Object(vec![
            ("args".into(), args),
            ("fn".into(), Value::String(f.into())),
            ("fn_hash".into(), Value::String(fn_hash)),
            ("ns".into(), Value::String(ns.into())),
        ]))
        .ok()?
        .id();
        let versions = state.files.get(&format!("versions/{id}.json"))?;
        let (entries, next) = parse_versions(versions, &id, host).ok()?;
        if next.is_some() {
            return None;
        }
        let latest = entries.iter().max_by(|a, b| a.0.cmp(&b.0))?;
        let receipt = state.files.get(&format!("receipts/{}.json", latest.2))?;
        let held = receipt_value(&json::parse(receipt).ok()?)?;
        let value = line.get("value")?.get("value")?.as_str()?;
        Some(held == value)
    };
    read().unwrap_or(false)
}

/// The lexical value of a receipt: its `value` as text (a receipt states it as a string, the value's form as its type
/// says it), or the `value` member of a typed scalar.
pub(crate) fn receipt_value(receipt: &Value) -> Option<String> {
    match receipt.get("value")? {
        Value::String(text) => Some(text.clone()),
        typed => typed.get("value").and_then(Value::as_str).map(str::to_string),
    }
}

/// A path as the file system names it, for comparing: absolute, its existing part canonical (symbolic links and `..`
/// resolved), and the part not yet made appended as given.
fn resolved(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = abs.clone();
    loop {
        if let Ok(base) = cur.canonicalize() {
            let mut out = base;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
        let (Some(name), Some(parent)) = (cur.file_name(), cur.parent()) else { return abs };
        tail.push(name.to_os_string());
        cur = parent.to_path_buf();
    }
}

/// The writes of a run: a path, its bytes, and whether the file existed.
type Writes = Vec<(String, Vec<u8>, bool)>;
/// A versions file's entries: `(tx, asof, receipt hash)`.
type VersionEntries = Vec<(String, String, String)>;
/// A members file's entries: `(cell id, arguments)`.
type MemberEntries = Vec<(String, Value)>;

/// The lines of the inputs, each checked to be a publish line under `host`.
fn read_lines(inputs: &[PathBuf], host: &str) -> Result<(Vec<Value>, Vec<String>), Error> {
    let mut out = Vec::new();
    let mut places = Vec::new();
    for path in inputs {
        let text = std::fs::read_to_string(path).map_err(|e| Error::Request(format!("{}: {e}", path.display())))?;
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let at = format!("{}:{}", path.display(), i + 1);
            let v = json::parse(line.as_bytes()).map_err(|e| Error::Request(format!("{at}: {e}")))?;
            check_line(&v, host).map_err(|why| Error::Request(format!("{at}: {why}")))?;
            out.push(v);
            places.push(at);
        }
    }
    Ok((out, places))
}

/// A publish line: one of the kinds, and every name in it a full name under `host`.
fn check_line(v: &Value, host: &str) -> Result<(), String> {
    let Value::Object(members) = v else { return Err("not an object".into()) };
    let kinds: Vec<&str> = members.iter().map(|(k, _)| k.as_str()).filter(|k| LINE_KINDS.contains(k)).collect();
    if kinds.is_empty() {
        return Err("not a publish line (function, formula, catalog, cell or close)".into());
    }
    let under = |name: &str| -> Result<(), String> {
        if name.contains('/') && crate::fetch::host_of(name) == host {
            Ok(())
        } else {
            Err(format!("{name}: a full name under {host}"))
        }
    };
    for k in ["function", "formula", "catalog", "close"] {
        if let Some(n) = v.get(k) {
            under(n.as_str().ok_or_else(|| format!("{k}: a name"))?)?;
        }
    }
    if let Some(c) = v.get("cell") {
        let fn_name = c.get("fn").and_then(Value::as_str).ok_or("cell.fn: a name")?;
        under(fn_name)?;
    }
    Ok(())
}

/// The clock of one run: every instant it writes is this one.
pub(crate) struct FixedClock(pub(crate) String);

impl Clock for FixedClock {
    fn now(&self) -> String {
        self.0.clone()
    }
}

/// The folder as it is, verified (9.10: receipts by section 10, descriptors by their hash, index files in layout).
pub(crate) struct FolderState {
    /// Every file of the folder, by its path with `/`.
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    /// The folder's key document (when there is one).
    pub(crate) keydoc: Option<Vec<u8>>,
    /// Every receipt, by hash.
    pub(crate) receipts: BTreeMap<String, Version>,
    /// Every descriptor, by its `fn_hash`.
    pub(crate) descriptors: BTreeMap<String, Vec<u8>>,
    /// The bindings file of each name.
    pub(crate) bindings: BTreeMap<String, Vec<Binding>>,
}

impl FolderState {
    fn read(folder: &Path, host: &str, key: &MachineKey) -> Result<FolderState, Error> {
        let files = snapshot(folder)?;
        let keydoc = files.get(".well-known/datumesh.json").cloned();
        let keys = match &keydoc {
            Some(doc) => {
                let entries = key_entries(doc);
                if !entries.iter().any(|e| e.get("id").and_then(Value::as_str) == Some(key.key_id())) {
                    return Err(Error::Request(format!(
                        "{}: the folder's key document does not hold this key; a rotation is not supported, so the folder cannot be published with another key",
                        folder.display()
                    )));
                }
                datumesh_core::key_document_from_response(host, 200, Some(doc))
                    .map_err(|e| Error::Request(format!("{}: the folder's key document: {e}", folder.display())))?;
                let mut keys = Keys::new();
                keys.insert_response(host, 200, Some(doc));
                keys
            }
            None => {
                if files.keys().any(|k| k.starts_with("receipts/")) {
                    return Err(Error::Request(format!("{}: receipts but no key document", folder.display())));
                }
                Keys::new()
            }
        };
        let mut receipts = BTreeMap::new();
        let mut descriptors = BTreeMap::new();
        let mut bindings = BTreeMap::new();
        for (rel, bytes) in &files {
            if let Some(hash) = rel.strip_prefix("receipts/").and_then(|r| r.strip_suffix(".json")) {
                let v = verify_receipt(bytes, &keys).map_err(|why| Error::Request(format!("{rel}: {why}")))?;
                if v.hash != hash {
                    return Err(Error::Request(format!("{rel}: holds the receipt {}, not this name", v.hash)));
                }
                receipts.insert(hash.to_string(), v);
            } else if let Some(h) = rel.strip_prefix("descriptors/").and_then(|r| r.strip_suffix(".json")) {
                let got = datumesh_core::function_hash(bytes).map_err(|e| Error::Request(format!("{rel}: {e}")))?;
                if got != h {
                    return Err(Error::Request(format!("{rel}: a descriptor whose hash is {got}")));
                }
                descriptors.insert(h.to_string(), bytes.clone());
            } else if let Some(name) = rel.strip_prefix("bindings/").and_then(|r| r.strip_suffix(".json")) {
                let list = parse_bindings(bytes, name).map_err(|why| Error::Request(format!("{rel}: {why}")))?;
                bindings.insert(name.to_string(), list);
            }
        }
        for v in receipts.values() {
            if !descriptors.contains_key(&v.cell.fn_hash) {
                return Err(Error::Request(format!("{}: its descriptor is not in the folder", v.name())));
            }
        }
        Ok(FolderState { files, keydoc, receipts, descriptors, bindings })
    }
}

/// A receipt verified by section 10 with `keys` alone, read as a [`Version`].
pub(crate) fn verify_receipt(bytes: &[u8], keys: &Keys) -> Result<Version, String> {
    let v = datumesh_core::verify(bytes, keys, None, None);
    let hash = match (v.ok, v.hash) {
        (true, Some(h)) => h,
        _ => return Err(format!("{}: {}", v.code.map(|c| c.as_str()).unwrap_or("E_SIGNATURE"), v.detail)),
    };
    let r = json::parse(bytes).map_err(|e| e.to_string())?;
    let cell_json = r.get("cell").ok_or("no cell")?.clone();
    let cell = Cell::from_value(&cell_json).map_err(|e| e.to_string())?;
    let field = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_string).ok_or(format!("no {k}"));
    Ok(Version { cell, cell_json, tx: field("tx")?, asof: field("asof")?, hash })
}

/// Every file under `dir`, by its path with `/` (dotfiles included); none when there is no folder.
pub(crate) fn snapshot(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), Error> {
        let entries = std::fs::read_dir(at).map_err(|e| Error::Request(format!("{}: {e}", at.display())))?;
        for e in entries {
            let p = e.map_err(|e| Error::Request(e.to_string()))?.path();
            if p.is_dir() {
                walk(root, &p, out)?;
            } else {
                let rel = p
                    .strip_prefix(root)
                    .map_err(|e| Error::Request(e.to_string()))?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                let bytes = std::fs::read(&p).map_err(|e| Error::Request(format!("{}: {e}", p.display())))?;
                out.insert(rel, bytes);
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    if dir.exists() {
        if !dir.is_dir() {
            return Err(Error::Request(format!("{}: not a folder", dir.display())));
        }
        walk(dir, dir, &mut out)?;
    }
    Ok(out)
}

/// A bindings file of `name` (9.10): its bindings, strictly ascending, each closed one before the next begins.
pub(crate) fn parse_bindings(text: &[u8], name: &str) -> Result<Vec<Binding>, String> {
    let doc = json::parse(text).map_err(|e| e.to_string())?;
    if doc.get("name").and_then(Value::as_str) != Some(name) {
        return Err("a bindings file names its function".into());
    }
    let Some(Value::Array(entries)) = doc.get("bindings") else { return Err("bindings is an array".into()) };
    let mut out: Vec<Binding> = Vec::new();
    for e in entries {
        let fn_hash = e.get("fn_hash").and_then(Value::as_str).ok_or("a binding with a fn_hash")?.to_string();
        let since = instant(e.get("since"))?;
        let until = match e.get("until") {
            None => None,
            Some(u) => Some(instant(Some(u))?),
        };
        if until.as_ref().is_some_and(|u| *u <= since) {
            return Err("a binding's until is later than its since".into());
        }
        if let Some(prev) = out.last() {
            if since <= prev.since {
                return Err("bindings are strictly ascending by since".into());
            }
            if prev.until.as_ref().is_some_and(|u| since < *u) {
                return Err("a binding begins before the close of the one before".into());
            }
        }
        out.push(Binding { fn_hash, since, until });
    }
    Ok(out)
}

fn instant(v: Option<&Value>) -> Result<String, String> {
    match v.and_then(Value::as_str) {
        Some(s) if lexical::check_instant(s, "$").is_ok() => Ok(s.to_string()),
        _ => Err("an instant".into()),
    }
}

/// Publishes the lines into a store of this run and derives the folder's new state. Returns the files to write (path,
/// bytes, whether it existed) and the report's counts.
#[allow(clippy::too_many_arguments)]
fn publish_in(
    tmp: &Path,
    config: &Config,
    folder: &Path,
    host: &str,
    key: &MachineKey,
    state: &FolderState,
    lines: &[Value],
    cells: &[&Value],
    functions: usize,
    now: &str,
    err: &mut dyn Write,
) -> Result<(Writes, Vec<(String, Value)>), Error> {
    let _ = (config, folder);
    let store_path = tmp.join("store.sqlite");
    let sqlite = SqliteStore::open(&store_path).map_err(|e| Error::Store(format!("{}: {e}", store_path.display())))?;
    datumesh_store::migrate::sqlite::apply(&sqlite).map_err(|e| Error::Store(e.to_string()))?;
    let store: Arc<dyn Store + Send + Sync> = Arc::new(sqlite);
    let keydoc = match &state.keydoc {
        Some(d) => d.clone(),
        None => local_key_document(host, &[key.entry()])?,
    };
    let se = |e: &dyn std::fmt::Display| Error::Store(e.to_string());
    store.put_namespace(host, &keydoc, now).map_err(|e| se(&e))?;
    for bytes in state.descriptors.values() {
        store.put_descriptor(bytes).map_err(|e| se(&e))?;
    }
    for (name, list) in &state.bindings {
        if let Some(open) = list.last().filter(|b| b.until.is_none()) {
            store.bind_name(name, &open.fn_hash, &open.since).map_err(|e| se(&e))?;
        }
    }

    // A figure over the rows of a value (`where`, SPEC 15.13) counts for its time the version that took a row out of them (8.2),
    // which the store can tell only when it holds what the cell said before. So the folder's versions of the cells this run
    // writes go in before the run's own. A run without such a formula goes on as ever.
    let names_where = |text: &str| text.to_ascii_lowercase().contains("where");
    if lines.iter().filter_map(|l| l.get("source").and_then(Value::as_str)).any(names_where)
        || state.descriptors.values().any(|d| names_where(&String::from_utf8_lossy(d)))
    {
        let mut first: BTreeMap<(String, Vec<u8>), &str> = BTreeMap::new();
        for c in cells {
            let Some(cell) = c.get("cell") else { continue };
            let name = cell.get("fn").and_then(Value::as_str).unwrap_or_default().to_string();
            let args = cell.get("args").map_or_else(|| b"{}".to_vec(), Value::to_jcs);
            let tx = c.get("tx").and_then(Value::as_str).unwrap_or_default();
            first.entry((name, args)).and_modify(|t| *t = (*t).min(tx)).or_insert(tx);
        }
        let mut before: Vec<&Version> = state
            .receipts
            .values()
            .filter(|v| {
                let args = v.cell_json.get("args").map(Value::to_jcs).unwrap_or_default();
                first.get(&(v.name(), args)).is_some_and(|tx| v.tx.as_str() < *tx)
            })
            .collect();
        before.sort_by(|a, b| (a.tx.as_str(), a.hash.as_str()).cmp(&(b.tx.as_str(), b.hash.as_str())));
        for v in before {
            let Some(bytes) = state.files.get(&format!("receipts/{}.json", v.hash)) else { continue };
            let h = store.put_receipt(bytes).map_err(|e| se(&e))?;
            store.put_version(&v.cell.id(), &v.tx, &h).map_err(|e| se(&e))?;
        }
    }

    // The lines, through publish-stored with this run's key and clock.
    // The publish clock (publish-stored's rule A: a start is not earlier than the clock). A function's first binding
    // in the folder is published with a clock at its own start, so a history can be carried (as the mesh's own seeds
    // are published, tests/common). Everything else, a rebind or a close included, uses the command's clock.
    let publish = |batch: &[&Value], clock_at: &str, file: &str| -> Result<(), Error> {
        let input = tmp.join(file);
        let text: String = batch.iter().map(|l| format!("{}\n", String::from_utf8_lossy(&l.to_jcs()))).collect();
        std::fs::write(&input, text).map_err(|e| Error::Request(format!("{}: {e}", input.display())))?;
        let clock: Arc<dyn Clock + Send + Sync> = Arc::new(FixedClock(clock_at.to_string()));
        let opts = datumesh_http::publish::PublishOptions { clock, backfill: None };
        datumesh_http::publish::publish_stored_with(
            &*store,
            key.signing_key(),
            host,
            &[host.to_string()],
            &input,
            &opts,
        )
        .map_err(|e| Error::Request(e.to_string()))?;
        Ok(())
    };
    let mut first_bound: BTreeSet<String> = BTreeSet::new();
    let mut rest: Vec<&Value> = Vec::new();
    let mut n = 0;
    for l in lines {
        let name = l.get("function").or(l.get("formula")).and_then(Value::as_str);
        match name {
            Some(name) if !state.bindings.contains_key(name) && first_bound.insert(name.to_string()) => {
                let start = l.get("bound").and_then(Value::as_str).unwrap_or(now).to_string();
                n += 1;
                publish(&[l], &start, &format!("first-{n}.jsonl"))?;
            }
            // A rebind that carries its own start (later than the folder's last binding of the name, earlier than the
            // clock) is published at that start, as a first binding is: the folder's history is not the clock's.
            Some(name)
                if l.get("bound").and_then(Value::as_str).is_some_and(|b| {
                    b < now
                        && state
                            .bindings
                            .get(name)
                            .and_then(|list| list.last())
                            .is_some_and(|last| b > last.since.as_str())
                }) =>
            {
                let start = l.get("bound").and_then(Value::as_str).unwrap_or(now).to_string();
                n += 1;
                publish(&[l], &start, &format!("rebind-{n}.jsonl"))?;
            }
            _ => rest.push(l),
        }
    }
    publish(&rest, now, "lines.jsonl")?;

    // Bindings: the folder's, then what this run bound and closed.
    let mut bindings = state.bindings.clone();
    let mut touched: BTreeSet<String> = BTreeSet::new();
    for l in lines.iter() {
        if let Some(name) = l.get("function").or_else(|| l.get("formula")).and_then(Value::as_str) {
            touched.insert(name.to_string());
        }
    }
    for name in touched {
        let stored = store.resolve_binding(&name, "9999-12-31T23:59:59.999999Z").map_err(|e| se(&e))?;
        let Some(b) = stored else { return Err(Error::Request(format!("{name}: not bound after publishing it"))) };
        let list = bindings.entry(name.clone()).or_default();
        match list.last() {
            Some(last) if last.fn_hash == b.fn_hash && last.since == b.tx => {}
            Some(last) => {
                let after = last.until.clone().unwrap_or_else(|| last.since.clone());
                if b.tx <= after || (last.until.is_none() && b.tx <= last.since) {
                    return Err(Error::Request(format!("{name}: a binding that does not extend the folder's")));
                }
                list.push(Binding { fn_hash: b.fn_hash, since: b.tx, until: None });
            }
            None => list.push(Binding { fn_hash: b.fn_hash, since: b.tx, until: None }),
        }
    }
    for l in lines.iter().filter_map(|l| l.get("close").and_then(Value::as_str)) {
        let list = bindings.entry(l.to_string()).or_default();
        match list.last_mut() {
            Some(last) if last.until.is_none() => {
                if now <= last.since.as_str() {
                    return Err(Error::Request(format!("{l}: a close before its binding")));
                }
                last.until = Some(now.to_string());
            }
            _ => return Err(Error::Request(format!("{l}: not bound, so it cannot be closed"))),
        }
    }

    // A bindings file only grows: each binding on disk is still there, and the last may gain its until.
    for (name, old) in &state.bindings {
        let new = bindings.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let same_upto = |a: &Binding, b: &Binding| a.fn_hash == b.fn_hash && a.since == b.since;
        let grows = new.len() >= old.len()
            && old.iter().zip(new).enumerate().all(|(i, (o, n))| {
                if i + 1 < old.len() {
                    o == n
                } else {
                    same_upto(o, n) && (o.until == n.until || o.until.is_none())
                }
            });
        if !grows {
            return Err(Error::Request(format!("{name}: its bindings file would be rewritten, not grown")));
        }
    }
    // Receipts of this run: each cell line's version, bound at its tx, verified with the key document this run writes.
    let mut seed_keys = Keys::new();
    seed_keys.insert_response(host, 200, Some(&keydoc));
    let mut receipts = state.receipts.clone();
    let mut new_hashes: BTreeSet<String> = BTreeSet::new();
    for c in cells {
        let cell = c.get("cell").ok_or_else(|| Error::Request("a cell line".into()))?;
        let fn_name = cell.get("fn").and_then(Value::as_str).unwrap_or_default();
        let tx = c.get("tx").and_then(Value::as_str).unwrap_or_default();
        let fn_hash = store
            .resolve_name(fn_name, tx)
            .map_err(|e| se(&e))?
            .ok_or_else(|| Error::Request(format!("{fn_name}: not bound at {tx}")))?;
        let (ns, f) = fn_name.rsplit_once('/').unwrap_or(("", fn_name));
        let args = cell.get("args").cloned().unwrap_or(Value::Object(Vec::new()));
        let id_cell = Cell::from_value(&Value::Object(vec![
            ("args".into(), args),
            ("fn".into(), Value::String(f.into())),
            ("fn_hash".into(), Value::String(fn_hash.clone())),
            ("ns".into(), Value::String(ns.into())),
        ]))
        .map_err(|e| Error::Request(format!("{fn_name}: {e}")))?;
        let v = store
            .version_asof(&id_cell.id(), tx)
            .map_err(|e| se(&e))?
            .ok_or_else(|| Error::Request(format!("{fn_name} at {tx}: no version was stored")))?;
        if v.tx != tx {
            return Err(Error::Request(format!("{fn_name} at {tx}: the version stored has another tx")));
        }
        let bytes = store
            .receipt(&v.receipt_hash)
            .map(|b| b.to_vec())
            .ok_or_else(|| Error::Request("a receipt was not stored".into()))?;
        let ver = verify_receipt(&bytes, &seed_keys).map_err(|e| Error::Request(format!("{fn_name}: {e}")))?;
        if ver.hash != v.receipt_hash {
            return Err(Error::Request(format!("{fn_name} at {tx}: the receipt stored has another hash")));
        }
        if json::parse(&bytes).ok().and_then(|r| r.get("value").and_then(|x| x.get("type")).cloned())
            == Some(Value::String("blob".into()))
        {
            return Err(Error::Request(format!("{fn_name}: a blob value is not published to a folder yet")));
        }
        let open = binding_at(bindings.get(&format!("{ns}/{f}")).map(Vec::as_slice).unwrap_or(&[]), tx);
        if open.map(|b| b.fn_hash.as_str()) != Some(fn_hash.as_str()) {
            return Err(Error::Request(format!("{fn_name}: not bound as of {tx}")));
        }
        if !receipts.contains_key(&ver.hash) {
            new_hashes.insert(ver.hash.clone());
            receipts.insert(ver.hash.clone(), ver.clone());
        }
    }
    // Computed outputs (route 2): every held output of the run's formulas, computed under this host's key, with the
    // lineage the folder must carry (every input receipt, every slice's manifest).
    let mut manifests: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut formula_lines: Vec<crate::files_compute::FormulaLine<'_>> = lines
        .iter()
        .filter_map(|l| {
            Some(crate::files_compute::FormulaLine {
                name: l.get("formula")?.as_str()?,
                source: l.get("source")?.as_str()?,
                signature: l.get("signature")?,
                bound: l.get("bound").and_then(Value::as_str).unwrap_or(now),
                in_folder: false,
            })
        })
        .collect();
    // The formulas the folder already binds (open, and not in this run's lines) are computed too, for what this run
    // changes: their body and signature are in their descriptors.
    let run_names: BTreeSet<&str> = formula_lines.iter().map(|f| f.name).collect();
    let held_formulas: Vec<(String, String, Value)> = bindings
        .iter()
        .filter(|(name, _)| !run_names.contains(name.as_str()))
        .filter_map(|(name, list)| {
            let open = list.last().filter(|b| b.until.is_none())?;
            let d = json::parse(state.descriptors.get(&open.fn_hash)?).ok()?;
            let code = d.get("code")?;
            if code.get("lang").and_then(Value::as_str) != Some("formula") {
                return None;
            }
            Some((name.clone(), code.get("body")?.as_str()?.to_string(), d.get("signature")?.clone()))
        })
        .collect();
    for (name, source, signature) in &held_formulas {
        formula_lines.push(crate::files_compute::FormulaLine { name, source, signature, bound: now, in_folder: true });
    }
    if !formula_lines.is_empty() {
        // The stored cells the folder already holds are inputs the engine may read: seeded, oldest first.
        let is_stored =
            |h: &str| {
                state.descriptors.get(h).and_then(|d| json::parse(d).ok()).is_some_and(|d| {
                    d.get("code").and_then(|c| c.get("lang")).and_then(Value::as_str) == Some("stored")
                })
            };
        let mut seed: Vec<&Version> = state.receipts.values().filter(|v| is_stored(&v.cell.fn_hash)).collect();
        seed.sort_by(|a, b| (a.tx.as_str(), a.hash.as_str()).cmp(&(b.tx.as_str(), b.hash.as_str())));
        for v in seed {
            let id = v.cell.id();
            if store.latest(&id).map_err(|e| se(&e))?.is_some_and(|l| l.tx.as_str() >= v.tx.as_str()) {
                continue;
            }
            let Some(bytes) = state.files.get(&format!("receipts/{}.json", v.hash)) else { continue };
            let h = store.put_receipt(bytes).map_err(|e| se(&e))?;
            store.put_version(&id, &v.tx, &h).map_err(|e| se(&e))?;
        }
        let held_ids: BTreeSet<String> = state.receipts.values().map(|v| v.cell.id()).collect();
        // What this run changed: the cells that gained a version. An output the folder holds is computed again when its
        // lineage reads one of them (a new version of a cell it read, or a new cell of a slice it read).
        let changed: Vec<&Version> = new_hashes.iter().filter_map(|h| receipts.get(h)).collect();
        let changed_ids: BTreeSet<String> = changed.iter().map(|v| v.cell.id()).collect();
        let mut latest_of: BTreeMap<String, &Version> = BTreeMap::new();
        for v in state.receipts.values() {
            let id = v.cell.id();
            if latest_of.get(&id).is_none_or(|o| (o.tx.as_str(), o.hash.as_str()) < (v.tx.as_str(), v.hash.as_str())) {
                latest_of.insert(id, v);
            }
        }
        let receipt_inputs = |hash: &str| -> Vec<String> {
            let Some(bytes) = state.files.get(&format!("receipts/{hash}.json")) else { return Vec::new() };
            match json::parse(bytes).ok().and_then(|r| r.get("inputs").cloned()) {
                Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                _ => Vec::new(),
            }
        };
        let manifest_of = |entry: &str| -> Option<datumesh_core::Manifest> {
            let (slice_id, members_hash) = entry.strip_prefix("slice:")?.split_once(':')?;
            let bytes = state.files.get(&format!("manifest/{slice_id}/{members_hash}"))?;
            datumesh_core::Manifest::from_json(bytes).ok()
        };
        // Whether the cell of a version is one of the slice's; one that cannot be read is taken for one.
        let takes = |slice: &datumesh_core::Slice, v: &Version| -> bool {
            let r = match state.files.get(&format!("receipts/{}.json", v.hash)) {
                Some(b) => datumesh_core::Receipt::from_json(b).ok(),
                None => store.receipt(&v.hash).and_then(|b| datumesh_core::Receipt::from_json(&b).ok()),
            };
            v.name() == slice.function_name()
                && (v.cell.fn_hash != slice.fn_hash() || r.is_none_or(|r| slice.contains(&r)))
        };
        // Whether the changed cell may change the list. The rows of a value are found by value, not by member (SPEC 15.13): a row
        // that comes in is named by nothing, so every value the cell ever recorded counts.
        let touches = |m: &datumesh_core::Manifest, c: &Version| -> bool {
            let Some((cells, value)) = m.slice().value_part() else { return takes(m.slice(), c) };
            let had = || store.cell_values(&c.cell.id()).ok().is_none_or(|all| all.contains(value));
            takes(cells, c) && (c.cell.fn_hash != cells.fn_hash() || had())
        };
        // The latest version of each cell, this run's included.
        let mut newest: BTreeMap<String, &Version> = BTreeMap::new();
        for v in receipts.values() {
            let id = v.cell.id();
            if newest.get(&id).is_none_or(|o| (o.tx.as_str(), o.hash.as_str()) < (v.tx.as_str(), v.hash.as_str())) {
                newest.insert(id, v);
            }
        }
        // 0.7.0 to 0.7.2 did not see a new cell beside the only one of a list, nor a change below a list of computed figures,
        // and published on with the old figure. A folder they wrote comes right at the next publish: such a list is held
        // against the cells there are, and a computed figure that was read against its newest version.
        let passed_over = |m: &datumesh_core::Manifest| -> bool {
            let [only] = m.members() else { return false };
            is_stored(m.slice().fn_hash())
                && newest
                    .values()
                    .any(|v| v.hash != *only && v.cell.fn_hash == m.slice().fn_hash() && takes(m.slice(), v))
        };
        let is_dirty = |id: &str| -> bool {
            let Some(top) = latest_of.get(id) else { return false };
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut todo = vec![top.hash.clone()];
            while let Some(h) = todo.pop() {
                if !seen.insert(h.clone()) {
                    continue;
                }
                let inputs = receipt_inputs(&h);
                // The receipt reads the rows of a value: another list of it may have been read at their keys alone, and then
                // has not all the cells there are.
                let by_value = inputs.iter().any(|i| manifest_of(i).is_some_and(|m| m.slice().value_part().is_some()));
                for i in inputs {
                    // What a list is read of, computed figures too, is followed as a cell read by itself is.
                    let read: Vec<String> = if i.starts_with("slice:") {
                        // Not in the folder (another host's list): any change may be in it.
                        let Some(m) = manifest_of(&i) else {
                            if changed.is_empty() {
                                continue;
                            }
                            return true;
                        };
                        if changed.iter().any(|c| touches(&m, c)) || (!by_value && passed_over(&m)) {
                            return true;
                        }
                        m.members().to_vec()
                    } else {
                        vec![i]
                    };
                    for r in read {
                        let Some(v) = state.receipts.get(&r) else { continue };
                        let id = v.cell.id();
                        let superseded = || newest.get(&id).is_some_and(|n| n.hash != r) && !is_stored(&v.cell.fn_hash);
                        if changed_ids.contains(&id) || superseded() {
                            return true;
                        }
                        todo.push(r);
                    }
                }
            }
            false
        };
        // The open and ranged arguments of a slice of cells.
        let open_of = |cells: &datumesh_core::Slice| -> BTreeSet<String> {
            let v = cells.to_value();
            let Some(Value::Object(args)) = v.get("args") else { return BTreeSet::new() };
            args.iter().filter(|(_, a)| a.get("value").is_none()).map(|(k, _)| k.clone()).collect()
        };
        // The folder's figures that still stand go into this run's store as held ones: a figure above them that is worked out
        // again then reads them as they are, and does not make them anew beside themselves. One that cannot be put in is made.
        for (id, v) in latest_of.iter().filter(|(id, v)| !is_stored(&v.cell.fn_hash) && !is_dirty(id)) {
            let Some(bytes) = state.files.get(&format!("receipts/{}.json", v.hash)) else { continue };
            let entries = receipt_inputs(&v.hash).into_iter().filter(|i| i.starts_with("slice:"));
            let manifests: Option<Vec<datumesh_core::Manifest>> = entries.map(|i| manifest_of(&i)).collect();
            let Some(manifests) = manifests else { continue };
            let _ = manifests
                .iter()
                .try_for_each(|m| store.put_manifest(&m.canonical()).map(drop))
                .and_then(|()| store.put_receipt(bytes))
                .and_then(|h| store.put_computed(id, &v.tx, &h).map(|()| h))
                .and_then(|h| {
                    // Beside the rows of a value another list may have been read at their keys alone, which the folder does not
                    // say. The figure stands, so its members are those at their own keys either way.
                    let Some(names) = manifests.iter().find_map(|m| m.slice().value_part().map(|(c, _)| open_of(c)))
                    else {
                        return Ok(());
                    };
                    let keyed = manifests.iter().filter(|m| {
                        m.slice().value_part().is_none()
                            && is_stored(m.slice().fn_hash())
                            && names.is_subset(&open_of(m.slice()))
                    });
                    let names: Vec<String> = names.iter().cloned().collect();
                    let reads: Vec<datumesh_store::KeyedRead> =
                        keyed.map(|m| datumesh_store::KeyedRead::new(&h, &m.entry(), &names)).collect();
                    store.put_keyed_reads(&reads)
                });
        }
        let members_of = |name: &str| -> Vec<Value> {
            let list = bindings.get(name).map(Vec::as_slice).unwrap_or(&[]);
            let Some(b) = binding_at(list, now) else { return Vec::new() };
            receipts
                .values()
                .filter(|v| v.name() == name && v.cell.fn_hash == b.fn_hash)
                .map(|v| v.cell_json.get("args").cloned().unwrap_or(Value::Object(Vec::new())))
                .collect()
        };
        let outputs = crate::files_compute::compute_outputs(
            &store,
            host,
            key,
            &config.licence,
            now,
            &formula_lines,
            &members_of,
            &|id| held_ids.contains(id) && !is_dirty(id),
            err,
        )?;
        for h in &outputs.receipts {
            if receipts.contains_key(h) {
                continue;
            }
            let bytes = store
                .receipt(h)
                .map(|b| b.to_vec())
                .ok_or_else(|| Error::Request(format!("the receipt {h} of an output's lineage was not stored")))?;
            let ver = verify_receipt(&bytes, &seed_keys).map_err(|e| Error::Request(format!("{h}: {e}")))?;
            if ver.hash != *h {
                return Err(Error::Request(format!("{h}: the receipt stored has another hash")));
            }
            new_hashes.insert(ver.hash.clone());
            receipts.insert(ver.hash.clone(), ver);
        }
        manifests = outputs.manifests;
    }
    let mut new_receipts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for h in &new_hashes {
        let bytes =
            store.receipt(h).map(|b| b.to_vec()).ok_or_else(|| Error::Request("a receipt was not stored".into()))?;
        new_receipts.insert(h.clone(), bytes);
    }

    // Descriptors of every bound function: the folder's, and the ones this run bound.
    let mut descriptors: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for list in bindings.values() {
        for b in list {
            if !state.descriptors.contains_key(&b.fn_hash) && !descriptors.contains_key(&b.fn_hash) {
                let d = store
                    .descriptor(&b.fn_hash)
                    .map(|d| d.to_vec())
                    .ok_or_else(|| Error::Request(format!("{}: no descriptor", b.fn_hash)))?;
                descriptors.insert(b.fn_hash.clone(), d);
            }
        }
    }

    // What the folder must look like, derived: versions, members, catalogue. Every change is checked to grow.
    let mut writes: Vec<(String, Vec<u8>, bool)> = Vec::new();
    let existing = |rel: &str| state.files.get(rel);
    let push = |rel: String, bytes: Vec<u8>, writes: &mut Vec<(String, Vec<u8>, bool)>| {
        let old = existing(&rel);
        if old.map(Vec::as_slice) != Some(bytes.as_slice()) {
            writes.push((rel, bytes, old.is_some()));
        }
    };
    for (h, bytes) in &new_receipts {
        push(format!("receipts/{h}.json"), bytes.clone(), &mut writes);
    }
    for (h, bytes) in &descriptors {
        push(format!("descriptors/{h}.json"), bytes.clone(), &mut writes);
    }
    for (path, bytes) in &manifests {
        push(path.clone(), bytes.clone(), &mut writes);
    }
    let mut by_cell: BTreeMap<String, Vec<&Version>> = BTreeMap::new();
    for v in receipts.values() {
        by_cell.entry(v.cell.id()).or_default().push(v);
    }
    for (id, versions) in &mut by_cell {
        versions.sort_by(|a, b| (a.tx.as_str(), a.hash.as_str()).cmp(&(b.tx.as_str(), b.hash.as_str())));
        let entries: Vec<(String, String, String)> =
            versions.iter().map(|v| (v.tx.clone(), v.asof.clone(), v.hash.clone())).collect();
        let old = old_versions(&state.files, id, host)?;
        if old.len() > entries.len() || old.iter().zip(&entries).any(|(o, n)| o != n) {
            return Err(Error::Request(format!("{id}: the versions file would be rewritten, not grown")));
        }
        let cell = versions[0].cell_json.clone();
        for (k, chunk) in entries.chunks(PAGE).enumerate() {
            let next = (k + 1 < entries.len().div_ceil(PAGE)).then(|| page_url(host, &format!("versions/{id}"), k + 2));
            let page = versions_page(&cell, chunk, next.as_deref());
            push(page_path(&format!("versions/{id}"), k + 1), page, &mut writes);
        }
    }
    // Members: the stored cells of each function, at the function's current fn_hash.
    let mut catalog_entries: Vec<(String, usize)> = Vec::new();
    for (name, list) in &bindings {
        let Some(current) = list.last() else { continue };
        let mut members: BTreeMap<String, Value> = BTreeMap::new();
        for v in receipts.values().filter(|v| v.name() == *name && v.cell.fn_hash == current.fn_hash) {
            members.entry(v.cell.id()).or_insert_with(|| v.cell_json.get("args").cloned().unwrap_or(Value::Null));
        }
        // A rebind starts the members file again: it names the new `fn_hash`, and lists the new function's cells only
        // (the old pages are no longer linked from it).
        let old_fn_hash = old_members_fn_hash(&state.files, name)?;
        let rebound = old_fn_hash.as_deref().is_some_and(|h| h != current.fn_hash);
        let old = if rebound { Vec::new() } else { old_members(&state.files, name, host)? };
        // Publication order (9.10): the members on disk keep their places; the cells this run adds follow, in ascending
        // cell id among themselves. A cell appears once.
        let on_disk: BTreeSet<&str> = old.iter().map(|(id, _)| id.as_str()).collect();
        for (id, _) in &old {
            if !members.contains_key(id) {
                return Err(Error::Request(format!("{name}: a member on the folder is not a stored cell now")));
            }
        }
        let mut ordered: Vec<(String, Value)> = old.clone();
        ordered.extend(members.into_iter().filter(|(id, _)| !on_disk.contains(id.as_str())));
        for (k, chunk) in ordered.chunks(PAGE).enumerate() {
            let next =
                (k + 1 < ordered.len().div_ceil(PAGE)).then(|| page_url(host, &format!("members/{name}"), k + 2));
            let page = members_page(name, &current.fn_hash, chunk, next.as_deref());
            push(page_path(&format!("members/{name}"), k + 1), page, &mut writes);
        }
        catalog_entries.push((name.clone(), ordered.len()));
        let bfile = format!("bindings/{name}.json");
        push(bfile, bindings_file(name, list), &mut writes);
    }
    let catalog = catalog_file(host, &catalog_entries, &state.files, now, &lines_catalog(lines))?;
    if let Some(bytes) = catalog {
        push("catalog.json".into(), bytes, &mut writes);
    }
    // The fixed files: written once; a file of another content is never overwritten.
    let fixed = fixed_files(host, &keydoc)?;
    for (rel, bytes) in fixed {
        match state.files.get(&rel) {
            None => writes.push((rel, bytes, false)),
            Some(old) if *old == bytes => {}
            Some(_) if rel == ".well-known/datumesh.json" => {}
            Some(_) => {
                return Err(Error::Request(format!("{rel}: exists with other content; it is not overwritten")));
            }
        }
    }
    let report = vec![
        ("cells".to_string(), Value::String(cells.len().to_string())),
        ("functions".to_string(), Value::String(functions.to_string())),
        ("versions".to_string(), Value::String(new_hashes.len().to_string())),
    ];
    Ok((writes, report))
}

/// The catalogue lines of the input: name to (label, description, facets).
fn lines_catalog(lines: &[Value]) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for l in lines {
        if let Some(name) = l.get("catalog").and_then(Value::as_str) {
            out.insert(name.to_string(), l.clone());
        }
    }
    out
}

/// The catalogue of the folder with this run's functions (9.10): its bytes when its entries changed, `None` when not.
fn catalog_file(
    host: &str,
    counts: &[(String, usize)],
    files: &BTreeMap<String, Vec<u8>>,
    now: &str,
    catalog_lines: &BTreeMap<String, Value>,
) -> Result<Option<Vec<u8>>, Error> {
    let old = match files.get("catalog.json") {
        Some(bytes) => json::parse(bytes).ok(),
        None => None,
    };
    let old_entries: BTreeMap<String, Value> = match old.as_ref().and_then(|v| v.get("entries")) {
        Some(Value::Array(es)) => es
            .iter()
            .filter_map(|e| e.get("name").and_then(Value::as_str).map(|n| (n.to_string(), e.clone())))
            .collect(),
        _ => BTreeMap::new(),
    };
    let mut entries: Vec<Value> = Vec::new();
    for (name, cells) in counts {
        let line = catalog_lines.get(name);
        let prev = old_entries.get(name);
        let pick =
            |k: &str| -> Option<Value> { line.and_then(|l| l.get(k)).or_else(|| prev.and_then(|p| p.get(k))).cloned() };
        let mut m = vec![
            ("cells".to_string(), json::parse(cells.to_string().as_bytes()).unwrap_or(Value::Null)),
            ("kind".to_string(), Value::String("function".into())),
            ("name".to_string(), Value::String(name.clone())),
            ("publisher".to_string(), Value::String(host.into())),
        ];
        for k in ["label", "description", "facets"] {
            if let Some(v) = pick(k) {
                m.push((k.to_string(), v));
            }
        }
        entries.push(Value::Object(m));
    }
    let same = old_entries.len() == entries.len()
        && entries.iter().all(|e| {
            let name = e.get("name").and_then(Value::as_str).unwrap_or_default();
            old_entries.get(name).map(|o| o.to_jcs()) == Some(e.to_jcs())
        });
    if same && old.is_some() {
        return Ok(None);
    }
    let doc = Value::Object(vec![
        ("entries".into(), Value::Array(entries)),
        ("generated".into(), Value::String(now.into())),
        ("host".into(), Value::String(host.into())),
        ("proto".into(), Value::String(PROTO.into())),
    ]);
    Ok(Some(doc.to_jcs()))
}

/// The fixed files of a host: the key document, the files document, `.nojekyll`, `_headers` and `README.txt`.
fn fixed_files(host: &str, keydoc: &[u8]) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut out = Vec::new();
    let origin = format!("https://{host}");
    let files = Value::Object(
        TEMPLATES.iter().map(|(k, path)| (k.to_string(), Value::String(format!("{origin}/{path}")))).collect(),
    );
    let doc = Value::Object(vec![
        ("files".into(), files),
        ("host".into(), Value::String(host.into())),
        ("proto".into(), Value::String(PROTO.into())),
    ]);
    out.push((".well-known/datumesh.json".to_string(), keydoc.to_vec()));
    out.push((".well-known/datumesh-files.json".to_string(), doc.to_jcs()));
    out.push((".nojekyll".to_string(), Vec::new()));
    out.push(("_headers".to_string(), HEADERS.as_bytes().to_vec()));
    out.push(("README.txt".to_string(), README.as_bytes().to_vec()));
    Ok(out)
}

/// The entries of a cell's versions file as they are on disk (all its pages), `(tx, asof, receipt)`.
fn old_versions(
    files: &BTreeMap<String, Vec<u8>>,
    id: &str,
    host: &str,
) -> Result<Vec<(String, String, String)>, Error> {
    let mut out = Vec::new();
    let mut k = 1;
    loop {
        let rel = page_path(&format!("versions/{id}"), k);
        let Some(bytes) = files.get(&rel) else { break };
        let (entries, next) = parse_versions(bytes, id, host).map_err(|e| Error::Request(format!("{rel}: {e}")))?;
        out.extend(entries);
        if next.is_none() {
            break;
        }
        k += 1;
    }
    Ok(out)
}

/// The members of a function as they are on disk (all its pages), `(cell id, args)`.
fn old_members(files: &BTreeMap<String, Vec<u8>>, name: &str, host: &str) -> Result<Vec<(String, Value)>, Error> {
    let mut out = Vec::new();
    let mut k = 1;
    loop {
        let rel = page_path(&format!("members/{name}"), k);
        let Some(bytes) = files.get(&rel) else { break };
        let (entries, next) = parse_members(bytes, name, host).map_err(|e| Error::Request(format!("{rel}: {e}")))?;
        out.extend(entries);
        if next.is_none() {
            break;
        }
        k += 1;
    }
    Ok(out)
}

/// The `fn_hash` of a function's members file on disk, when there is one.
fn old_members_fn_hash(files: &BTreeMap<String, Vec<u8>>, name: &str) -> Result<Option<String>, Error> {
    let Some(bytes) = files.get(&page_path(&format!("members/{name}"), 1)) else { return Ok(None) };
    let doc = json::parse(bytes).map_err(|e| Error::Request(format!("members/{name}.json: {e}")))?;
    Ok(doc.get("fn_hash").and_then(Value::as_str).map(str::to_string))
}

/// A bindings file's bytes.
fn bindings_file(name: &str, list: &[Binding]) -> Vec<u8> {
    let entries: Vec<Value> = list
        .iter()
        .map(|b| {
            let mut m = vec![
                ("fn_hash".to_string(), Value::String(b.fn_hash.clone())),
                ("since".to_string(), Value::String(b.since.clone())),
            ];
            if let Some(u) = &b.until {
                m.push(("until".to_string(), Value::String(u.clone())));
            }
            Value::Object(m)
        })
        .collect();
    Value::Object(vec![("bindings".into(), Value::Array(entries)), ("name".into(), Value::String(name.into()))])
        .to_jcs()
}

/// A versions page of a cell.
fn versions_page(cell: &Value, entries: &[(String, String, String)], next: Option<&str>) -> Vec<u8> {
    let vs: Vec<Value> = entries
        .iter()
        .map(|(tx, asof, r)| {
            Value::Object(vec![
                ("asof".into(), Value::String(asof.clone())),
                ("receipt".into(), Value::String(r.clone())),
                ("tx".into(), Value::String(tx.clone())),
            ])
        })
        .collect();
    let mut m = vec![("cell".to_string(), cell.clone()), ("versions".to_string(), Value::Array(vs))];
    if let Some(n) = next {
        m.push(("next".into(), Value::String(n.into())));
    }
    Value::Object(m).to_jcs()
}

/// A members page of a function.
fn members_page(name: &str, fn_hash: &str, members: &[(String, Value)], next: Option<&str>) -> Vec<u8> {
    let ms: Vec<Value> = members
        .iter()
        .map(|(id, args)| {
            Value::Object(vec![("args".into(), args.clone()), ("cell_id".into(), Value::String(id.clone()))])
        })
        .collect();
    let mut m = vec![
        ("fn_hash".to_string(), Value::String(fn_hash.into())),
        ("members".to_string(), Value::Array(ms)),
        ("name".to_string(), Value::String(name.into())),
    ];
    if let Some(n) = next {
        m.push(("next".into(), Value::String(n.into())));
    }
    Value::Object(m).to_jcs()
}

/// The path of a slice manifest in a folder (route 2): `manifest/<slice id>/<members hash>`, no extension. The files
/// document does not list it (its members are the layout of F3, unchanged); a reader falls back to this path.
pub(crate) const MANIFEST_PATH: &str = "manifest/{slice_id}/{members_hash}";

/// The path of page `k` of an index: `<base>.json` for the first, `<base>@<k>.json` after it.
pub(crate) fn page_path(base: &str, k: usize) -> String {
    if k == 1 {
        format!("{base}.json")
    } else {
        format!("{base}@{k}.json")
    }
}

/// The URL of page `k` on the host.
fn page_url(host: &str, base: &str, k: usize) -> String {
    format!("https://{host}/{}", page_path(base, k))
}

/// A versions page: its entries and its `next`.
pub(crate) fn parse_versions(text: &[u8], id: &str, host: &str) -> Result<(VersionEntries, Option<String>), String> {
    let doc = json::parse(text).map_err(|e| e.to_string())?;
    let cell = doc.get("cell").ok_or("a cell")?;
    if Cell::from_value(cell).map_err(|e| e.to_string())?.id() != id {
        return Err("the cell is not the one asked".into());
    }
    let Some(Value::Array(vs)) = doc.get("versions") else { return Err("versions is an array".into()) };
    let mut out = Vec::new();
    for v in vs {
        let g = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string).ok_or(format!("a version's {k}"));
        out.push((g("tx")?, g("asof")?, g("receipt")?));
    }
    let next = doc.get("next").and_then(Value::as_str).map(str::to_string);
    if next.is_some() && out.len() != PAGE {
        return Err("a page with next holds 1,000 entries".into());
    }
    let _ = host;
    Ok((out, next))
}

/// A members page: its entries (cell id and arguments) and its `next`.
pub(crate) fn parse_members(text: &[u8], name: &str, host: &str) -> Result<(MemberEntries, Option<String>), String> {
    let doc = json::parse(text).map_err(|e| e.to_string())?;
    if doc.get("name").and_then(Value::as_str) != Some(name) {
        return Err("a members file names its function".into());
    }
    let Some(Value::Array(ms)) = doc.get("members") else { return Err("members is an array".into()) };
    let mut out = Vec::new();
    for m in ms {
        let id = m.get("cell_id").and_then(Value::as_str).ok_or("a member's cell_id")?.to_string();
        let args = m.get("args").cloned().ok_or("a member's args")?;
        out.push((id, args));
    }
    let next = doc.get("next").and_then(Value::as_str).map(str::to_string);
    if next.is_some() && out.len() != PAGE {
        return Err("a page with next holds 1,000 entries".into());
    }
    let _ = host;
    Ok((out, next))
}
