//! The forward mesh's interval (datumesh-local 0.5.1, L7; DECISIONS-round-protocol D8): the MCP
//! tool `interval`, `{function, keys?, from, to}`, asks the forward mesh's `x_interval`
//! (`GET <origin>/x/interval/<full name>?<keys>&from=…&to=…`), with the function's alias resolved.
//! Its members come back with their receipts. Over [`LISTED`] members the answer summarises them,
//! gives the first [`LISTED`] and the call for the rest. The mesh's errors are passed through.

use datumesh_core::json::{self, Value};
use datumesh_core::Receipt;
use datumesh_http::client::pct;

use crate::checks::{Answered, Ask, Said};
use crate::resolver::{call_form, client_error};
use crate::{Error, Resolver};

/// The members listed in full; over this many the answer summarises and gives the call for the rest.
pub const LISTED: usize = 100;

fn num(n: usize) -> Value {
    json::parse(n.to_string().as_bytes()).unwrap_or(Value::Null)
}

/// A member as the answer gives it: the mesh's member, with its value (the receipt's) when it has none.
fn member(m: &Value) -> Value {
    let mut pairs = match m {
        Value::Object(p) => p.clone(),
        _ => Vec::new(),
    };
    if m.get("value").is_none() {
        if let Some(v) = m.get("receipt").and_then(|r| r.get("value")) {
            pairs.push(("value".into(), v.clone()));
        }
    }
    Value::Object(pairs)
}

/// A listed member (datumesh-local 0.5.5, NEXT-PATCH-QUEUE item 18): a compact row of its `call`, `value` and
/// `receipt_hash`. The call carries the keys, and the answer carries the as-of; the receipt was verified before.
fn listed(m: &Value) -> Value {
    let Some(r) = m.get("receipt").and_then(|x| Receipt::from_value(x).ok()) else { return member(m) };
    Value::Object(vec![
        ("call".into(), Value::String(call_form(r.cell()))),
        ("value".into(), m.get("value").cloned().unwrap_or_else(|| Value::String(r.value().lexical().to_string()))),
        ("receipt_hash".into(), Value::String(r.hash().to_string())),
    ])
}

fn keys_of(m: &Value) -> Value {
    m.get("keys").cloned().unwrap_or(Value::Null)
}

impl Resolver {
    /// The interval of `function` (a full or aliased name) over `keys` and `from`..`to`, from the
    /// forward mesh (see the module documentation). Its first `listed` members are listed; over that many
    /// the answer summarises and gives the call for the rest.
    pub fn interval(
        &self,
        function: &str,
        keys: &[(String, String)],
        from: &str,
        to: &str,
        size: usize,
    ) -> Result<Value, Error> {
        self.interval_asking(function, keys, from, to, Ask::plain(size)).map(|(answer, _)| answer)
    }

    /// [`Resolver::interval`], with the checks of all its members together when they are asked for (16.10).
    pub(crate) fn interval_asking(
        &self,
        function: &str,
        keys: &[(String, String)],
        from: &str,
        to: &str,
        ask: Ask,
    ) -> Result<Answered, Error> {
        let size = ask.members;
        let s = &self.shared;
        let full = self.aliases_at(None).expand(function);
        if !datumesh_formula::names::is_function_name(&full) {
            return Err(Error::Request(format!("{function}: {}", not_a_function_name(&full))));
        }
        let mesh = s.config.forward_mesh.clone().ok_or_else(|| Error::Client {
            code: "E_NO_FORWARD_MESH".into(),
            detail: "no forward mesh is configured for an interval".into(),
        })?;
        s.may_fetch(&mesh).map_err(Error::ForeignUnavailable)?;
        let mut query: Vec<String> = keys.iter().map(|(k, v)| format!("{}={}", pct(k), pct(v))).collect();
        query.push(format!("from={}", pct(from)));
        query.push(format!("to={}", pct(to)));
        let url = self.peer_url(&format!("https://{mesh}/x/interval/{full}?{}", query.join("&")), &mesh);
        let (status, bytes) = match crate::fetch::range_get(&mesh, &url, s.config.timeout) {
            Err(e) => return Err(client_error(&e)),
            Ok(answer) => answer.map_err(Error::ForeignUnavailable)?,
        };
        let v = json::parse(&bytes).map_err(|e| Error::Client { code: "E_ENVELOPE".into(), detail: e.to_string() })?;
        if status != 200 {
            let code = ["error", "outcome"]
                .iter()
                .find_map(|k| v.get(k).and_then(Value::as_str))
                .map(str::to_string)
                .unwrap_or_else(|| format!("status {status}"));
            return Err(Error::Client { code, detail: format!("{url}: status {status}") });
        }
        let Some(Value::Array(members)) = v.get("members") else {
            return Err(Error::Client { code: "E_ENVELOPE".into(), detail: format!("{url}: no members") });
        };
        // Every member is verified like any other answer: the publisher's key document is held, then each
        // member's receipt is checked against it. A member that does not verify fails the whole answer.
        s.ensure_namespace(&mesh).map_err(|e| client_error(&e))?;
        let mut cells = Vec::with_capacity(members.len());
        for m in members {
            let Some(receipt) = m.get("receipt") else {
                return Err(Error::Client {
                    code: "E_ENVELOPE".into(),
                    detail: format!("{url}: a member has no receipt"),
                });
            };
            let checked = self.verify(&receipt.to_jcs());
            if checked.get("ok") != Some(&Value::Bool(true)) {
                let code = checked.get("code").and_then(Value::as_str).unwrap_or("E_RECEIPT_UNVERIFIED").to_string();
                let detail = checked.get("detail").and_then(Value::as_str).unwrap_or("").to_string();
                let key = m.get("keys").map(Value::to_jcs).unwrap_or_default();
                return Err(Error::Client {
                    code: code.clone(),
                    detail: format!(
                        "member {} of {full}: its receipt does not verify ({code}): {detail}",
                        String::from_utf8_lossy(&key)
                    ),
                });
            }
            cells.extend(Receipt::from_value(receipt).ok().map(|r| r.cell().clone()));
        }
        let said = ask.checks.then(|| Said::One(self.checks_at(cells.into_iter(), None)));
        let mut out = vec![
            ("function".to_string(), Value::String(full.clone())),
            (
                "keys".to_string(),
                Value::Object(keys.iter().map(|(k, x)| (k.clone(), Value::String(x.clone()))).collect()),
            ),
            ("from".to_string(), Value::String(from.to_string())),
            ("to".to_string(), Value::String(to.to_string())),
            ("count".to_string(), num(members.len())),
            ("members".to_string(), Value::Array(members.iter().take(size).map(listed).collect())),
        ];
        if members.len() > size {
            out.push(("summary".to_string(), summary(members)));
            // The call for the rest: the members after the listed ones, to the same end.
            let next_from = members
                .get(size)
                .and_then(|m| keys_of(m).get("date").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| from.to_string());
            let args = Value::Object(vec![
                ("function".into(), Value::String(full)),
                (
                    "keys".into(),
                    Value::Object(keys.iter().map(|(k, x)| (k.clone(), Value::String(x.clone()))).collect()),
                ),
                ("from".into(), Value::String(next_from)),
                ("to".into(), Value::String(to.to_string())),
            ]);
            out.push((
                "rest".to_string(),
                Value::Object(vec![("tool".into(), Value::String("interval".into())), ("arguments".into(), args)]),
            ));
        }
        Ok((Value::Object(out), said))
    }
}

/// The summary of more than [`LISTED`] members: the count, the first and last keys and, for
/// numbers, the minimum, maximum and mean.
fn summary(members: &[Value]) -> Value {
    let values: Vec<f64> = members
        .iter()
        .filter_map(|m| m.get("receipt").and_then(|r| r.get("value")).and_then(Value::as_str))
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    let stat = |x: Option<f64>| match x {
        Some(x) => json::parse(format!("{x}").as_bytes()).unwrap_or(Value::Null),
        None => Value::Null,
    };
    let min = values.iter().copied().reduce(f64::min);
    let max = values.iter().copied().reduce(f64::max);
    let mean = (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64);
    Value::Object(vec![
        ("count".into(), num(members.len())),
        ("first".into(), members.first().map_or(Value::Null, keys_of)),
        ("last".into(), members.last().map_or(Value::Null, keys_of)),
        ("min".into(), stat(min)),
        ("max".into(), stat(max)),
        ("mean".into(), stat(mean)),
    ])
}

/// The refusal of a name that is not a function name (SPEC 2.2, 2.3): `E_CANON_NAME`, the first segment at fault, and
/// the rule; the segment made a name when that does it.
pub(crate) fn not_a_function_name(full: &str) -> String {
    use datumesh_formula::names::{is_dns_name, is_name};
    let segments: Vec<&str> = full.split('/').collect();
    let last = segments.len() - 1;
    let (at, what) = match segments.iter().enumerate().find(|(i, s)| {
        if *i == 0 {
            !is_dns_name(s)
        } else if *i == last {
            !is_name(s)
        } else {
            !is_name(s) && !is_dns_name(s)
        }
    }) {
        Some((0, s)) if segments.len() > 1 => (*s, "the host (the first segment), is not a DNS name"),
        Some((0, s)) => (*s, "has no host and no function: it is not a name of the form host/segments"),
        Some((i, s)) if i == last => (*s, "the function (the last segment), is not a name"),
        Some((_, s)) => (*s, "a middle segment, is neither a name nor a DNS name"),
        None => (full, "is longer than a function name may be (512 bytes)"),
    };
    let fixed: String = at.to_lowercase().replace('-', "_");
    let hint = if !at.is_empty() && at != full && is_name(&fixed) && fixed != at {
        format!(" (here: {fixed})")
    } else {
        String::new()
    };
    format!(
        "E_CANON_NAME not a function name: \"{at}\", {what}; a function name is the host (a DNS name: lowercase a-z, 0-9, \"-\" and \".\") then \"/\" and segments, each a name or a DNS name, and the last segment a name: lowercase a-z and 0-9, in words joined by single \"_\", starting with a letter{hint}"
    )
}
