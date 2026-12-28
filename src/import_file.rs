//! `datumesh import-file <path> --function <name> [--key k=v]... --media <type> (--own | --relayed-from <name> <url>
//! [--retrieved <instant>]) [--licence <id>] [--summary <text>]` (ADDENDUM-python-files-and-route2.md 1; the name is
//! provisional): a file made into one signed stored cell whose value is the blob string `<sha256>:<length>:<media>`.
//! The bytes go in the store by hash; the function `<name>` is bound from the clock's now when it is not yet (with one
//! string argument for each `--key`, in the order given, and the return type `blob`); a name bound to another signature
//! is refused, never rebound. The whose-data rule is `import-table`'s.

use std::io::Write;
use std::path::Path;

use datumesh_core::json::Value;
use datumesh_core::{lexical, Scalar, Type};

use crate::Resolver;

/// The usage text (`datumesh import-file --help`).
pub(crate) const USAGE: &str = "usage: datumesh import-file <path> --function <name> [--key <arg>=<value>]... --media <type> (--own | --relayed-from <name> <https://url> [--retrieved <instant|date|now>]) [--licence <id>] [--summary <text>]
  The file's bytes are kept by their SHA-256, and one signed stored cell is written: the function <name> (bound now, one
  string argument for each --key, in the order given) has the value <sha256>:<length>:<media type>, a blob.
  --own: the data is the publisher's own; --relayed-from: it was taken from another body (its DNS name and the https://
  address it was taken from). A Python function reads the file as bytes: datumesh.blob(\"<name>\", <arg>=\"<value>\", ...).
";

/// What a run of the command ends with: a usage error (exit 2) or a refusal (exit 1).
pub(crate) enum Failed {
    Usage(String),
    Refused(String),
}

fn usage<T>(m: impl AsRef<str>) -> Result<T, Failed> {
    Err(Failed::Usage(format!("import-file: {}", m.as_ref())))
}

fn refused<T>(m: impl AsRef<str>) -> Result<T, Failed> {
    Err(Failed::Refused(format!("import-file: {}", m.as_ref())))
}

fn s(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

struct Args {
    path: Option<String>,
    function: Option<String>,
    keys: Vec<(String, String)>,
    media: Option<String>,
    own: bool,
    relayed: Option<(String, String)>,
    retrieved: Option<String>,
    licence: Option<String>,
    summary: Option<String>,
}

fn parse(rest: &[String]) -> Result<Args, Failed> {
    let mut a = Args {
        path: None,
        function: None,
        keys: Vec::new(),
        media: None,
        own: false,
        relayed: None,
        retrieved: None,
        licence: None,
        summary: None,
    };
    let value = |i: usize, flag: &str| -> Result<String, Failed> {
        match rest.get(i + 1) {
            Some(v) => Ok(v.clone()),
            None => usage(format!("{flag} takes a value")),
        }
    };
    let mut i = 0;
    while i < rest.len() {
        let flag = rest[i].as_str();
        match flag {
            "--function" => a.function = Some(value(i, flag)?),
            "--media" => a.media = Some(value(i, flag)?),
            "--retrieved" => a.retrieved = Some(value(i, flag)?),
            "--licence" => a.licence = Some(value(i, flag)?),
            "--summary" => a.summary = Some(value(i, flag)?),
            "--key" => {
                let v = value(i, flag)?;
                let Some((k, x)) = v.split_once('=') else { return usage(format!("--key {v}: write <arg>=<value>")) };
                a.keys.push((k.to_string(), x.to_string()));
            }
            "--own" => {
                a.own = true;
                i += 1;
                continue;
            }
            "--relayed-from" => {
                let name = value(i, flag)?;
                let Some(url) = rest.get(i + 2).cloned() else {
                    return usage("--relayed-from takes a name and an https:// URL");
                };
                if lexical::check_dns_name(&name, "--relayed-from").is_err() {
                    return usage(format!("--relayed-from {name}: not a DNS name (the source's domain)"));
                }
                if !(url.starts_with("https://") && url.len() > "https://".len()) {
                    return usage("--relayed-from: the address must be an https:// URL");
                }
                a.relayed = Some((name, url));
                i += 3;
                continue;
            }
            _ if flag.starts_with("--") => return usage(format!("unknown option {flag}")),
            _ => {
                if a.path.is_some() {
                    return usage("one file only");
                }
                a.path = Some(flag.to_string());
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    if a.own && a.relayed.is_some() {
        return usage(
            "--own and --relayed-from exclude each other: the data is either the publisher's own or relayed from another body.",
        );
    }
    if !a.own && a.relayed.is_none() {
        return usage(
            "whose data is this? Give --own if it is the publisher's own, or --relayed-from <name> <url> if it was taken from another body (its DNS name and the https:// address it was taken from).",
        );
    }
    Ok(a)
}

/// Runs the command with `r` (its clock is every "now" of the run).
pub(crate) fn run(r: &Resolver, rest: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<i32, Failed> {
    let a = parse(rest)?;
    let Some(path) = a.path.clone() else { return usage("no file: give the path of the file to import") };
    let Some(function) = a.function.clone() else { return usage("--function <name> is required") };
    let Some(media) = a.media.clone() else { return usage("--media <type> is required (for example text/csv)") };
    let Some(licence) = a.licence.clone() else {
        return usage("--licence is required: the licence's identifier (or its https:// address)");
    };
    if lexical::check_licence(&licence, "--licence").is_err() {
        return refused(format!("--licence {licence}: not a licence identifier or an https:// URL"));
    }
    let Some(summary) = a.summary.clone() else { return usage("--summary is required: a receipt needs a summary") };
    let mut seen: Vec<&str> = Vec::new();
    for (k, _) in &a.keys {
        if seen.contains(&k.as_str()) {
            return usage(format!("--key {k}: given twice"));
        }
        seen.push(k);
    }
    let bytes = std::fs::read(Path::new(&path)).map_err(|e| Failed::Refused(format!("import-file: {path}: {e}")))?;
    let sha = datumesh_core::sha256_hex(&bytes);
    let blob = format!("{sha}:{}:{media}", bytes.len());
    if let Err(e) = Scalar::from_lexical(Type::Blob, &blob) {
        return refused(format!("--media {media}: {e}"));
    }
    let now = r.clock_now();
    let name = r.expand_name(&function);
    let signature = obj(vec![
        (
            "args",
            Value::Object(
                a.keys
                    .iter()
                    .map(|(k, _)| (k.clone(), obj(vec![("type", s("string")), ("valid", Value::Bool(false))])))
                    .collect(),
            ),
        ),
        ("order", Value::Array(a.keys.iter().map(|(k, _)| s(k.clone())).collect())),
        ("returns", s("blob")),
    ]);
    let mut lines: Vec<Value> = Vec::new();
    let mut new = false;
    match r.bound_signature(&name) {
        // Bound at the clock of the publish, not at this one: a start that is past when the publish looks is refused (rule A),
        // and until datumesh-local 0.7.2 it always was.
        None => {
            new = true;
            lines.push(obj(vec![("function", s(function.clone())), ("signature", signature.clone())]));
        }
        Some(theirs) if theirs.to_jcs() == signature.to_jcs() => {}
        Some(theirs) => {
            return refused(format!(
                "{name} is bound to another signature: the keys give {}, the bound one is {}; a name is never rebound unasked",
                String::from_utf8_lossy(&signature.to_jcs()),
                String::from_utf8_lossy(&theirs.to_jcs())
            ))
        }
    }
    let args = Value::Object(
        a.keys.iter().map(|(k, v)| (k.clone(), obj(vec![("type", s("string")), ("value", s(v.clone()))]))).collect(),
    );
    let mut cell = vec![
        ("asof", s(now.clone())),
        ("cell", obj(vec![("args", args), ("fn", s(function.clone()))])),
        ("licence", s(licence)),
        ("summary", s(summary)),
        ("tx", s(now.clone())),
        ("value", obj(vec![("type", s("blob")), ("value", s(blob.clone()))])),
    ];
    if let Some((name, url)) = &a.relayed {
        let retrieved = match a.retrieved.as_deref() {
            None | Some("now") => now.clone(),
            Some(t) if t.len() == 10 => format!("{t}T00:00:00.000000Z"),
            Some(t) if t.len() == 20 && t.ends_with('Z') => format!("{}.000000Z", &t[..19]),
            Some(t) => t.to_string(),
        };
        if lexical::check_instant(&retrieved, "--retrieved").is_err() {
            return refused(format!("E_CANON_INSTANT --retrieved {retrieved}: not an instant, a date or now"));
        }
        cell.push((
            "source",
            obj(vec![("name", s(name.clone())), ("retrieved", s(retrieved)), ("url", s(url.clone()))]),
        ));
    }
    if new {
        // No earlier than its function: the clock of the publish as well.
        cell.retain(|(k, _)| *k != "asof" && *k != "tx");
    }
    lines.push(obj(cell));
    r.store().put_blob(&bytes).map_err(|e| Failed::Refused(format!("import-file: the store: {e}")))?;
    let lines_path = r.config().data_dir.join(format!("import-file-{}.jsonl", std::process::id()));
    let mut text = Vec::new();
    for l in &lines {
        text.extend(l.to_jcs());
        text.push(b'\n');
    }
    std::fs::write(&lines_path, &text).map_err(|e| Failed::Refused(format!("import-file: {e}")))?;
    let published = r.publish_cells(&lines_path);
    let _ = std::fs::remove_file(&lines_path);
    let published = published.map_err(|e| Failed::Refused(format!("import-file: {e}")))?;
    let _ = err;
    let report = obj(vec![
        ("bytes", s(bytes.len().to_string())),
        ("function", s(function)),
        ("sha256", s(sha)),
        ("written", s(published.counts.versions.to_string())),
    ]);
    writeln!(out, "{}", String::from_utf8_lossy(&report.to_jcs())).map_err(|e| Failed::Refused(e.to_string()))?;
    Ok(0)
}
