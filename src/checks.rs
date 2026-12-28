//! The checks beside a figure (SPEC 16.10, provisional): asked here, and said in words.
//!
//! The mesh's own walk does the work ([`datumesh_http::Mesh::checks`]). What is of this home is who is asked for another
//! host's cells ([`There`]): that host, when it may be fetched from, and else what is held of its classes. A host of plain
//! files (9.10) has no checks to ask for, so those of its cells are not known.
//!
//! Here the checks stand beside an answer, never in it, so that the answer is the same whether they were asked for or not.
//! Only over http (`serve`) are they a member of the envelope, as the specification has it.

use std::sync::Arc;

use datumesh_core::json::{self, Value};
use datumesh_core::{Cell, CheckStatus, Checks, Receipt};
use datumesh_engine::Figure;
use datumesh_http::checks::{class_of, OtherMeshes, Unsaid};

use crate::fetch::{host_of, with_eval_at, Shared, END};
use crate::gate::is_unrooted;
use crate::{Reply, Resolver};

/// The most cells of a figure's way that are looked at. One person waits here, and nobody else does: more than a mesh
/// takes. A walk of this many holds about 250 MB while it runs.
pub(crate) const MAX_CELLS: u64 = 250_000;

/// What is said when the checks were asked for and the answer says nothing of them: an earlier revision's mesh gave it.
const NOT_KNOWN: &str = "Its checks are not known: the mesh that answered does not say.";

/// What an answer has besides its figure.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask {
    /// The members a list gives at once.
    pub(crate) members: usize,
    /// Whether it has the checks beside the figure.
    pub(crate) checks: bool,
}

impl Ask {
    /// The figure alone.
    pub(crate) fn plain(members: usize) -> Ask {
        Ask { members, checks: false }
    }
}

/// Who is asked for the checks of other hosts' cells.
pub(crate) struct There(pub(crate) Arc<Shared>);

impl OtherMeshes for There {
    fn any(&self) -> bool {
        self.0.index.holds_other_hosts(&self.0.config.host).unwrap_or(true)
    }

    fn says(&self, fn_name: &str, asof: Option<&str>) -> bool {
        let s = &self.0;
        let host = host_of(fn_name);
        if host == s.config.host {
            return false;
        }
        if s.is_files_host(host) {
            return true;
        }
        if !is_unrooted(host) && s.may_fetch(host).is_ok() {
            if let Some(has) = s.classes.has_check(&s.client, host, fn_name, asof) {
                return has;
            }
        }
        // It cannot be asked now: its class as held here says it, when it is held, and nothing need be said of a function
        // that can be no method.
        class_of(fn_name).is_some_and(|(class, _)| !matches!(s.held_class(class, asof.unwrap_or(END)), Ok(Some(_))))
    }

    fn theirs(&self, fn_name: &str) -> bool {
        // A host that cannot be asked now: what is held here of its classes is looked at here.
        let (s, host) = (&self.0, host_of(fn_name));
        s.is_files_host(host) || (!is_unrooted(host) && s.may_fetch(host).is_ok())
    }

    fn checks(&self, cell: &Cell, asof: Option<&str>) -> Result<Checks, Unsaid> {
        let s = &self.0;
        let host = host_of(&cell.ns).to_string();
        if is_unrooted(&host) || s.is_files_host(&host) || s.may_fetch(&host).is_err() {
            return Err(Unsaid::Mesh);
        }
        match s.follow_job(&host, || s.client.cell_with_checks(&host, cell, asof)) {
            Ok(answer) => answer.checks_said(),
            Err(e) if crate::fetch::network_failure(&e).is_some() => Err(Unsaid::Mesh),
            Err(_) => Err(Unsaid::Cell),
        }
    }
}

impl Resolver {
    /// What the checks on the way of `figure` say as of `asof`, its instant (`current`: the arrival of a question that named
    /// none). What another host's cells bring is kept, as for any evaluation.
    pub(crate) fn checks_of(&self, figure: Figure<'_>, asof: &str, current: bool) -> Checks {
        let mesh = self.mesh();
        let at = (!current).then(|| asof.to_string());
        let looked = with_eval_at(at, || self.shared.evaluating(|| mesh.checks(figure, asof, current, None)));
        match looked {
            Ok((checks, ctx)) => {
                for c in &ctx.added {
                    mesh.stored_version_added(c);
                }
                self.own_writes_told(&mesh, &ctx.added);
                checks
            }
            // A list of another host that a check reads could not be had.
            Err(_) => {
                let mut nothing = Checks::default();
                nothing.unfinished = true;
                nothing
            }
        }
    }

    /// [`Resolver::checks_of`] for the figures at `cells` together, each check once: as of `asof`, or of now.
    pub(crate) fn checks_at(&self, cells: impl Iterator<Item = Cell>, asof: Option<&str>) -> Checks {
        let cells: Vec<(Cell, Option<String>)> = cells.map(|c| (c, None)).collect();
        match asof {
            Some(a) => self.checks_of(Figure::Reads(&cells), &datumesh_http::call::canonical_asof(a), false),
            None => self.checks_of(Figure::Reads(&cells), &self.clock_now(), true),
        }
    }

    /// The checks beside the figure of the envelope `answer` to a request as of `asof` (none: now); `None` when it has no
    /// value. A `stale` one's are as of its receipt's own instant.
    pub(crate) fn checks_beside(&self, answer: &Value, asof: Option<&str>) -> Option<Checks> {
        let receipt = Receipt::from_value(answer.get("receipt")?).ok()?;
        let cell = std::iter::once(receipt.cell().clone());
        match answer.get("outcome")?.as_str()? {
            "ok" => Some(self.checks_at(cell, asof)),
            "stale" => Some(self.checks_at(cell, Some(receipt.asof()))),
            _ => None,
        }
    }

    /// `reply`, the answer to a request as of `asof`, with the checks beside its figure when it has one; its envelope is
    /// left as it is.
    pub(crate) fn with_said(&self, mut reply: Reply, asof: Option<&str>) -> Reply {
        if reply.said.is_none() {
            reply.said = reply.envelope().and_then(|e| self.checks_beside(&e, asof)).map(Said::One);
        }
        reply
    }
}

/// What is said of the checks of an answer whose checks were asked for. It stands beside the answer, never in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// The mesh that answered does not say.
    NotKnown,
    /// Of the figure; of a list, all its members together, those not given too.
    One(Checks),
}

impl Said {
    /// As the member `checks` beside the answer; none when they are not known.
    pub(crate) fn value(&self) -> Option<Value> {
        match self {
            Said::NotKnown => None,
            Said::One(c) => Some(c.to_value()),
        }
    }

    /// In words.
    pub(crate) fn lines(&self) -> Vec<String> {
        match self {
            Said::NotKnown => vec![NOT_KNOWN.to_string()],
            Said::One(c) => words(c),
        }
    }
}

/// An answer, and what is said of its checks when they were asked for.
pub(crate) type Answered = (Value, Option<Said>);

/// `answer`, an object, with what is `said` of its checks beside its members.
pub(crate) fn beside(answer: Value, said: Option<&Said>) -> Value {
    let Some(checks) = said.and_then(Said::value) else { return answer };
    let Value::Object(mut m) = answer else { return answer };
    m.push(("checks".into(), checks));
    Value::Object(m)
}

/// The answer of a mesh asked with checks, `answer`, without its member `checks`, and what that says.
pub(crate) fn taken_out(answer: Value) -> Answered {
    let Value::Object(mut m) = answer else { return (answer, Some(Said::NotKnown)) };
    let checks = m.iter().position(|(k, _)| k == "checks").map(|at| m.remove(at).1);
    let said = checks.and_then(|c| Checks::from_value(&c).ok()).map_or(Said::NotKnown, Said::One);
    (Value::Object(m), Some(said))
}

/// `text` with the words of what is `said` of the checks under it.
pub(crate) fn under(text: String, said: Option<&Said>) -> String {
    let mut lines = vec![text];
    lines.extend(said.into_iter().flat_map(Said::lines));
    lines.join("\n")
}

/// What checks say, in words: one line, then a line for each of the first that do not agree. "Agreed" is never said of a
/// part.
pub(crate) fn words(c: &Checks) -> Vec<String> {
    let all = c.agreed.saturating_add(c.explained).saturating_add(c.not_agreed).saturating_add(c.not_checked);
    let mut rest = Vec::new();
    if c.not_checked > 0 && c.not_agreed > 0 {
        rest.push(format!("{} not checked", c.not_checked));
    }
    if c.explained > 0 && c.status() != CheckStatus::Explained {
        rest.push(format!("{} explained", c.explained));
    }
    let mut line = match c.status() {
        CheckStatus::NotAgreed => format!("Not agreed: {} of {all}.", c.not_agreed),
        CheckStatus::NotChecked if c.not_checked > 0 => format!("Not checked: {} of {all}.", c.not_checked),
        // How many there are below what was looked at is not known.
        CheckStatus::NotChecked => "Not checked: an unknown number.".to_string(),
        CheckStatus::Explained => format!("Explained: {} of {all}.", c.explained),
        CheckStatus::Agreed => format!("Checked: {all} agreed."),
        CheckStatus::NoCheck => "No check on its way.".to_string(),
        other => format!("Checks: {other}."),
    };
    if !rest.is_empty() {
        line.push_str(&format!(" {}.", rest.join(", ")));
    }
    if c.unfinished {
        line.push_str(" (not all looked at)");
    }
    let mut lines = vec![line];
    lines.extend(c.first_not_agreed.iter().map(|call| format!("  not agreed: {call}")));
    lines
}

/// The checks a class names (16.1 `checked_by`), of its describe answer, in words: a line for each method that has any.
pub(crate) fn class_lines(answer: &Value) -> Vec<String> {
    let Some(Value::Object(methods)) = answer.get("descriptor").and_then(|d| d.get("checked_by")) else {
        return Vec::new();
    };
    let names = |checks: &Value| match checks {
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    };
    methods.iter().map(|(method, checks)| format!("{method} is checked by {}.", names(checks))).collect()
}

/// Whether the JSON body `v` asks for the checks (5.9, 16.10): `"checks": true`, and no other value.
pub(crate) fn asked(v: &Value) -> Result<bool, crate::Error> {
    match v.get("checks") {
        None => Ok(false),
        Some(Value::Bool(true)) => Ok(true),
        Some(_) => Err(crate::Error::Request("checks: true, or left out".into())),
    }
}

/// Whether a mesh refused a body for a member it does not know: an earlier revision's answer to `checks`.
pub(crate) fn not_known(status: u16, body: &[u8]) -> bool {
    status == 400
        && json::parse(body)
            .is_ok_and(|v| v.get("error").and_then(Value::as_str) == Some(datumesh_core::ErrorCode::Schema.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(agreed: u64, explained: u64, not_agreed: u64, not_checked: u64) -> Checks {
        let mut c = Checks::default();
        (c.agreed, c.explained, c.not_agreed, c.not_checked) = (agreed, explained, not_agreed, not_checked);
        c
    }

    #[test]
    fn the_words() {
        let mut c = counts(2152, 5, 3, 40);
        c.first_not_agreed.push("a.example/ledger/bank_agrees(day: 2026-03-03)".into());
        assert_eq!(
            words(&c),
            [
                "Not agreed: 3 of 2200. 40 not checked, 5 explained.",
                "  not agreed: a.example/ledger/bank_agrees(day: 2026-03-03)"
            ]
        );
        assert_eq!(words(&counts(2200, 0, 0, 0)), ["Checked: 2200 agreed."]);
        assert_eq!(words(&Checks::default()), ["No check on its way."]);
        assert_eq!(words(&counts(10, 2, 0, 1)), ["Not checked: 1 of 13. 2 explained."]);
        assert_eq!(words(&counts(10, 2, 0, 0)), ["Explained: 2 of 12."]);
    }

    #[test]
    fn a_part_is_never_said_to_agree() {
        for mut c in [Checks::default(), counts(7, 0, 0, 0), counts(7, 1, 0, 0)] {
            c.unfinished = true;
            let said = words(&c).join("\n");
            assert!(said.starts_with("Not checked: ") && said.ends_with("(not all looked at)"), "{said}");
            assert!(!said.contains("agreed"), "{said}");
        }
    }
}
