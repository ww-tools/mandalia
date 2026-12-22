//! Which table keeps which kind of row, how a row is named, and which of its fields are copied
//! into columns. The columns are copies for searching only: the body is the truth.

use domain::state::{Entity, EntityRef};
use serde_json::Value;

/// The version of the JSON of every body written now. A reader of an older body upgrades it in
/// `upgrade_body` before it is understood.
pub(crate) const BODY_SCHEMA: u32 = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ty {
    Text,
    Int,
}

/// One searchable column: its name, the path of the field in the body (dots go into
/// objects) and the type.
pub(crate) struct Col {
    pub name: &'static str,
    pub path: &'static str,
    pub ty: Ty,
}

pub(crate) struct Table {
    /// The name `Entity` carries in JSON.
    pub kind: &'static str,
    pub table: &'static str,
    pub cols: &'static [Col],
    /// Added to the upsert: a row that matches is only replaced when this is true.
    pub guard: Option<&'static str>,
    /// Kept in the order they were made, so that a load gives back an equal state.
    pub ordered: bool,
}

const fn t(name: &'static str, path: &'static str) -> Col {
    Col {
        name,
        path,
        ty: Ty::Text,
    }
}
const fn n(name: &'static str, path: &'static str) -> Col {
    Col {
        name,
        path,
        ty: Ty::Int,
    }
}

const fn table(kind: &'static str, table: &'static str, cols: &'static [Col]) -> Table {
    Table {
        kind,
        table,
        cols,
        guard: None,
        ordered: false,
    }
}

const fn ordered(kind: &'static str, table: &'static str, cols: &'static [Col]) -> Table {
    Table {
        kind,
        table,
        cols,
        guard: None,
        ordered: true,
    }
}

/// The outbox row owns an effect while it is pending: its count of tries and its next time, and
/// after that its recorded result, are written by the outbox executor before the state hears of
/// them. A later write of the state's older copy of a pending effect (it still holds the values
/// the effect was created with) must undo none of that.
const KEEP_RECORDED_RESULT: &str =
    "NOT (excluded.state = 'pending' AND outbox.state IN ('pending', 'done'))";

pub(crate) const TABLES: &[Table] = &[
    table("meta", "meta", &[]),
    table("project", "projects", &[t("project_key", "key")]),
    table(
        "ticket",
        "tickets",
        &[
            t("project", "project"),
            t("state", "state"),
            t("kind", "kind"),
            t("assignee", "assignee"),
            t("parent", "parent"),
        ],
    ),
    table(
        "run",
        "runs",
        &[
            t("project", "project"),
            t("state", "state"),
            t("ticket", "ticket"),
        ],
    ),
    table(
        "step",
        "steps",
        &[t("run", "run"), t("state", "state"), t("name", "name")],
    ),
    table(
        "attempt",
        "attempts",
        &[
            t("run", "run"),
            t("step", "step"),
            t("ticket", "ticket"),
            t("runner", "runner"),
            t("state", "state"),
        ],
    ),
    table("runner", "runners", &[n("last_seen", "last_seen")]),
    table("account", "accounts", &[]),
    table("credential", "credentials", &[t("subject", "subject")]),
    table("terms", "terms_accepted", &[t("option", "option")]),
    table("check", "credential_checks", &[n("refused", "refused")]),
    table("wait", "waits", &[n("deadline", "deadline")]),
    table(
        "incident",
        "incidents",
        &[
            t("kind", "kind"),
            t("state", "state"),
            t("fingerprint", "fingerprint"),
            n("last", "last"),
        ],
    ),
    Table {
        kind: "effect",
        table: "outbox",
        cols: &[
            t("state", "state"),
            t("kind", "kind"),
            n("next_try", "next_try"),
            n("created", "created"),
            n("tries", "tries"),
        ],
        guard: Some(KEEP_RECORDED_RESULT),
        ordered: false,
    },
    table(
        "service",
        "services",
        &[t("project", "project"), n("enabled", "enabled")],
    ),
    table(
        "schedule",
        "schedules",
        &[
            t("project", "project"),
            n("enabled", "enabled"),
            n("next_due", "next_due"),
        ],
    ),
    table(
        "artifact",
        "artifacts",
        &[t("ticket", "ticket"), t("run", "run"), t("name", "name")],
    ),
    ordered(
        "gate_result",
        "gate_results",
        &[t("tree", "key.tree"), t("gate", "key.gate"), n("at", "at")],
    ),
    ordered(
        "verdict",
        "verdicts",
        &[t("tree", "tree"), t("patch_id", "patch_id"), n("at", "at")],
    ),
    ordered(
        "flake",
        "flakes",
        &[
            t("project", "project"),
            t("test", "test"),
            n("quarantined", "quarantined"),
        ],
    ),
    ordered(
        "finding_class",
        "finding_classes",
        &[t("project", "project"), t("class", "class")],
    ),
    ordered(
        "eval_case",
        "eval_cases",
        &[
            t("ticket", "ticket"),
            t("project", "project"),
            n("at", "at"),
        ],
    ),
    ordered(
        "spend",
        "spend",
        &[
            t("project", "project"),
            t("ticket", "ticket"),
            n("at", "at"),
        ],
    ),
    table("change", "changes", &[n("verified", "verified")]),
    table("draft", "drafts", &[t("project", "project")]),
    table("onboarding", "onboardings", &[t("project", "project")]),
];

/// The columns of the permanent spend log, taken from a spend row's JSON.
pub(crate) const SPEND_LOG: &[Col] = &[
    n("at", "at"),
    t("project", "project"),
    t("ticket", "ticket"),
    t("account", "account"),
    t("profile", "profile"),
    t("brief", "brief"),
    t("step_kind", "step_kind"),
    t("outcome", "outcome"),
    n("cost", "cost"),
    n("tokens_in", "tokens_in"),
    n("tokens_out", "tokens_out"),
    n("cost_known", "cost_known"),
];

pub(crate) fn by_kind(kind: &str) -> Option<&'static Table> {
    TABLES.iter().find(|t| t.kind == kind)
}

/// The kind name of the row a reference names.
pub(crate) fn kind_of_ref(what: &EntityRef) -> &'static str {
    match what {
        EntityRef::Meta => "meta",
        EntityRef::Project(_) => "project",
        EntityRef::Ticket(_) => "ticket",
        EntityRef::Run(_) => "run",
        EntityRef::Step(_) => "step",
        EntityRef::Attempt(_) => "attempt",
        EntityRef::Runner(_) => "runner",
        EntityRef::Account(_) => "account",
        EntityRef::Credential(_) => "credential",
        EntityRef::Terms(_) => "terms",
        EntityRef::Check(_) => "check",
        EntityRef::Wait(_) => "wait",
        EntityRef::Incident(_) => "incident",
        EntityRef::Effect(_) => "effect",
        EntityRef::Service(_) => "service",
        EntityRef::Schedule(_) => "schedule",
        EntityRef::Artifact(_) => "artifact",
        EntityRef::GateResult(_) => "gate_result",
        EntityRef::Verdict(..) => "verdict",
        EntityRef::Flake(..) => "flake",
        EntityRef::FindingClass(..) => "finding_class",
        EntityRef::EvalCase(..) => "eval_case",
        EntityRef::Spend(_) => "spend",
        EntityRef::Change(_) => "change",
        EntityRef::Draft(_) => "draft",
        EntityRef::Onboarding(_) => "onboarding",
    }
}

/// The name a row has in its table: the JSON of what identifies it.
pub(crate) fn key_of(what: &EntityRef) -> String {
    match serde_json::to_value(what) {
        Ok(Value::Object(map)) => map
            .into_iter()
            .next()
            .map_or_else(String::new, |(_, v)| v.to_string()),
        Ok(Value::String(_)) | Ok(_) | Err(_) => "meta".to_string(),
    }
}

/// An entity as its kind and the JSON of its body.
pub(crate) fn split(entity: &Entity) -> Option<(String, Value)> {
    match serde_json::to_value(entity) {
        Ok(Value::Object(map)) => map.into_iter().next(),
        Ok(_) | Err(_) => None,
    }
}

/// What a column holds for this body: `None` is a NULL.
pub(crate) fn column_value(body: &Value, col: &Col) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    let mut at = body;
    for step in col.path.split('.') {
        match at.get(step) {
            Some(next) => at = next,
            None => return Sql::Null,
        }
    }
    match (col.ty, at) {
        (Ty::Text, Value::String(s)) => Sql::Text(s.clone()),
        (Ty::Text, Value::Number(x)) => Sql::Text(x.to_string()),
        (Ty::Text, Value::Bool(b)) => Sql::Text(b.to_string()),
        (Ty::Text, Value::Object(map)) if map.len() == 1 => map
            .keys()
            .next()
            .map_or(Sql::Null, |k| Sql::Text(k.clone())),
        (Ty::Int, Value::Number(x)) => x
            .as_i64()
            .or_else(|| x.as_u64().map(|u| i64::try_from(u).unwrap_or(i64::MAX)))
            .map_or(Sql::Null, Sql::Integer),
        (Ty::Int, Value::Bool(b)) => Sql::Integer(i64::from(*b)),
        (Ty::Text, _) | (Ty::Int, _) => Sql::Null,
    }
}

/// Brings a stored body written under an older body version up to the current one.
pub(crate) fn upgrade_body(schema: u32, body: Value) -> Option<Value> {
    (schema == BODY_SCHEMA).then_some(body)
}
