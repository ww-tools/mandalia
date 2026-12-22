//! From the parsed settings to the numbers the engine decides with (`domain::policy::Policy`).
//!
//! Every field of the policy either has a setting, listed in `MAPPED`, or is fixed by the
//! spec, listed in `CONSTANTS` with the reason. A test keeps the two tables and the policy
//! equal, so a field added to the policy without a decision about it fails the build.

use crate::def::Def;
use crate::model::{Config, MergeMode, RuntimeAccount, RuntimeKind};
use crate::parse::{Problem, def_of};
use domain::policy::{MergeMode as PolicyMerge, Policy, ProfileSettings};
use domain::time::{Span, Time};
use domain::types::AccountId;
use serde_json::Value;

/// The policy fields a setting decides: the field as the policy writes it, and the key of
/// `config.toml` as `keys.rs` writes it.
pub const MAPPED: &[(&str, &str)] = &[
    ("limits.max_parallel", "limits.max_parallel"),
    ("limits.per_project", "limits.per_project"),
    ("limits.tick_seconds", "limits.tick_seconds"),
    (
        "budget.reserve_for_human_percent",
        "budget.reserve_for_human_percent",
    ),
    (
        "budget.self_work_share_percent",
        "budget.self_work_share_percent",
    ),
    ("budget.weekly_floor", "budget.weekly_floor"),
    (
        "budget.self_work_sprint_until",
        "budget.self_work_sprint_until",
    ),
    (
        "budget.ticket_cost_ceiling.small",
        "budget.ticket_cost_ceiling.small",
    ),
    (
        "budget.ticket_cost_ceiling.standard",
        "budget.ticket_cost_ceiling.standard",
    ),
    (
        "budget.ticket_cost_ceiling.large",
        "budget.ticket_cost_ceiling.large",
    ),
    ("escalation.escalate_at", "policy.work_failures_escalate_at"),
    ("escalation.diagnose_at", "policy.work_failures_diagnose_at"),
    ("escalation.park_at", "policy.work_failures_park_at"),
    ("merge", "policy.merge"),
    ("accounts_with_credential", "runtime_account.runtime"),
    ("account_parallel", "runtime_account.parallel"),
    ("profiles.small.account", "profiles.account"),
    ("profiles.small.model", "profiles.model"),
    ("profiles.small.max_turns", "profiles.max_turns"),
    ("profiles.small.timeout", "profiles.timeout_minutes"),
    ("profiles.standard.account", "profiles.account"),
    ("profiles.standard.model", "profiles.model"),
    ("profiles.standard.max_turns", "profiles.max_turns"),
    ("profiles.standard.timeout", "profiles.timeout_minutes"),
    ("profiles.large.account", "profiles.account"),
    ("profiles.large.model", "profiles.model"),
    ("profiles.large.max_turns", "profiles.max_turns"),
    ("profiles.large.timeout", "profiles.timeout_minutes"),
    ("profiles.reviewer.account", "profiles.account"),
    ("profiles.reviewer.model", "profiles.model"),
    ("profiles.reviewer.max_turns", "profiles.max_turns"),
    ("profiles.reviewer.timeout", "profiles.timeout_minutes"),
    ("runner.labels", "runner.builtin.labels"),
    ("runner.capacity", "runner.builtin.capacity"),
    (
        "timeouts.no_progress_agent",
        "timeouts.agent_silence_seconds",
    ),
    (
        "timeouts.no_progress_command",
        "timeouts.command_silence_seconds",
    ),
    ("workspace_grace", "timeouts.workspace_grace_seconds"),
    ("unopened_after", "telemetry.unopened_after"),
    ("retention.spend", "retention.spend_days"),
    ("retention.verdicts", "retention.verdicts_days"),
    ("retention.gate_results", "retention.gate_results_days"),
    ("retention.eval_cases", "retention.eval_cases_days"),
    ("question_default_after", "questions.default_after_hours"),
];

#[cfg(test)]
const TIMING: &str = "The length of a lease or a wait is the engine's own timing, fixed by the spec and tried by the simulation; it is not a preference.";
#[cfg(test)]
const RETRY: &str = "The retry rule is fixed by the spec (04 section 3): thirty seconds doubling to thirty minutes, and an incident after six in a row or before ten minutes of silence.";
#[cfg(test)]
const SCOPE: &str = "A count the spec states as one number (04) so that every installation behaves the same way; it is not a preference.";

/// The policy fields no setting decides, each with the reason.
#[cfg(test)]
pub(crate) const CONSTANTS: &[(&str, &str)] = &[
    (
        "budget.window",
        "The share is defined over the last seven days (spec 04 section 7); another length would be another share.",
    ),
    ("timeouts.lease_ttl", TIMING),
    ("timeouts.heartbeat", TIMING),
    ("timeouts.gate", TIMING),
    ("timeouts.question_wait", TIMING),
    ("timeouts.incident_wait", TIMING),
    ("timeouts.approval_wait", TIMING),
    ("backoff.base", RETRY),
    ("backoff.cap", RETRY),
    ("backoff.incident_after", RETRY),
    ("backoff.outage_after", RETRY),
    (
        "weights.agent",
        "How much room a kind of step takes on a worker belongs to the kind of step, not to a preference.",
    ),
    (
        "weights.gates",
        "How much room a kind of step takes on a worker belongs to the kind of step, not to a preference.",
    ),
    (
        "weights.command",
        "How much room a kind of step takes on a worker belongs to the kind of step, not to a preference.",
    ),
    ("merge_rounds_max", SCOPE),
    (
        "replay_buffer_ticks",
        "The size of the safety record kept for incidents (spec 04 section 13): the last 2,000 ticks.",
    ),
    ("stall_ticks", SCOPE),
    ("duplicate_window", SCOPE),
    ("flake_sightings", SCOPE),
    ("flake_window", SCOPE),
    ("finding_class_window", SCOPE),
    ("cancel_grace_ticks", SCOPE),
    ("diagnosis_retries", SCOPE),
    ("unhealthy_checks", SCOPE),
];

fn problem(path: &str, message: &str) -> Problem {
    Problem::new(path, message)
}

fn days(n: u32) -> Span {
    Span::from_days(i64::from(n))
}

/// The limit the provider's declaration gives the way this account signs in.
fn declared(account: &RuntimeAccount) -> Option<u32> {
    let mode = account.auth?.as_str();
    let catalogue = providers::Catalogue::load().ok()?;
    let found = catalogue
        .options()
        .find(|o| o.adapter == account.runtime.as_str() && o.mode.as_str() == mode)?;
    found.parallel
}

fn profile(config: &Config, name: &str, into: &mut ProfileSettings) -> Result<(), Problem> {
    let Some(from) = config.profiles.get(name) else {
        return Ok(());
    };
    into.account = AccountId::parse(&from.account).map_err(|_| {
        problem(
            &format!("profiles.{name}.account"),
            "must be a name of lowercase letters, digits and hyphens",
        )
    })?;
    into.model.clone_from(&from.model);
    into.max_turns = from.max_turns;
    into.timeout = Span::from_minutes(i64::from(from.timeout_minutes));
    Ok(())
}

fn fill(config: &Config, policy: &mut Policy) -> Result<(), Problem> {
    policy.limits = config.limits.clone();
    let (from, into) = (&config.budget, &mut policy.budget);
    into.reserve_for_human_percent = u32::from(from.reserve_for_human_percent);
    into.self_work_share_percent = u32::from(from.self_work_share_percent);
    into.weekly_floor = from.weekly_floor;
    into.self_work_sprint_until = match &from.self_work_sprint_until {
        Some(text) => Some(Time::parse_rfc3339(text).map_err(|_| {
            problem(
                "budget.self_work_sprint_until",
                "must be a time like 2027-01-10T00:00:00Z",
            )
        })?),
        None => None,
    };
    into.ticket_cost_ceiling = from.ticket_cost_ceiling.clone();
    policy.escalation.escalate_at = config.policy.work_failures_escalate_at;
    policy.escalation.diagnose_at = config.policy.work_failures_diagnose_at;
    policy.escalation.park_at = config.policy.work_failures_park_at;
    policy.merge = match config.policy.merge {
        MergeMode::Auto => PolicyMerge::Auto,
        MergeMode::Approval => PolicyMerge::Approval,
    };
    // A practice account signs in with nothing; every other one hands its steps a credential.
    policy.accounts_with_credential = config
        .runtime_account
        .iter()
        .filter(|a| a.runtime != RuntimeKind::Scripted)
        .filter_map(|a| AccountId::parse(&a.id).ok())
        .collect();
    policy.account_parallel = config
        .runtime_account
        .iter()
        .filter_map(|a| {
            Some((
                AccountId::parse(&a.id).ok()?,
                a.parallel.or_else(|| declared(a))?,
            ))
        })
        .collect();
    profile(config, "small", &mut policy.profiles.small)?;
    profile(config, "standard", &mut policy.profiles.standard)?;
    profile(config, "large", &mut policy.profiles.large)?;
    profile(config, "reviewer", &mut policy.profiles.reviewer)?;
    policy
        .runner
        .labels
        .clone_from(&config.runner.builtin.labels);
    policy.runner.capacity = config.runner.builtin.capacity;
    let t = &config.timeouts;
    policy.timeouts.no_progress_agent = Span::from_secs(i64::from(t.agent_silence_seconds));
    policy.timeouts.no_progress_command = Span::from_secs(i64::from(t.command_silence_seconds));
    policy.workspace_grace = Span::from_secs(i64::from(t.workspace_grace_seconds));
    let r = &config.retention;
    policy.retention.spend = days(r.spend_days);
    policy.retention.verdicts = days(r.verdicts_days);
    policy.retention.gate_results = days(r.gate_results_days);
    policy.retention.eval_cases = days(r.eval_cases_days);
    policy.unopened_after = config.telemetry.unopened_after;
    let hours = i64::from(config.questions.default_after_hours);
    policy.question_default_after = Span::from_hours(hours);
    Ok(())
}

/// The key of `config.toml` a person would change for a problem with a field of the policy.
/// The policy's own names differ from the file's in a few places.
fn file_key(field: &str) -> String {
    let same_effort = field
        .strip_prefix("profiles.")
        .and_then(|f| f.split_once('.'));
    match same_effort {
        Some((effort, "timeout")) => format!("profiles.{effort}.timeout_minutes"),
        _ => MAPPED
            .iter()
            .find(|(f, _)| *f == field && !f.starts_with("profiles."))
            .map_or_else(|| field.to_string(), |(_, key)| (*key).to_string()),
    }
}

/// The policy the settings ask for: the spec's fixed numbers, and a setting where there is one.
/// Fails with the key of what is wrong, in plain words, when the settings do not make a
/// policy the engine would accept.
pub fn policy_of(config: &Config) -> Result<Policy, Vec<Problem>> {
    let mut policy = Policy::default();
    fill(config, &mut policy).map_err(|p| vec![p])?;
    let problems: Vec<Problem> = policy
        .validate()
        .into_iter()
        .map(|p| Problem::new(file_key(&p.path), p.message))
        .collect();
    if problems.is_empty() {
        Ok(policy)
    } else {
        Err(problems)
    }
}

/// True when the setting only takes effect after a restart (its definition says so).
fn needs_restart(key: &str) -> bool {
    def_of(key).is_some_and(|d: &Def| d.restart)
}

fn leaf<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, part| v.get(part))
}

fn set_leaf(value: &mut Value, path: &str, new: Value) -> bool {
    let Some((parents, last)) = path.rsplit_once('.') else {
        return value.as_object_mut().is_some_and(|o| {
            o.insert(path.to_string(), new);
            true
        });
    };
    let Some(parent) = parents
        .split('.')
        .try_fold(&mut *value, |v, part| v.get_mut(part))
    else {
        return false;
    };
    parent.as_object_mut().is_some_and(|o| {
        o.insert(last.to_string(), new);
        true
    })
}

/// The policy to give a running engine when the settings changed: like `policy_of`, except
/// that a setting whose definition says it needs a restart keeps the value the engine is
/// running with until the next start.
pub fn live_policy(config: &Config, running: &Policy) -> Result<Policy, Vec<Problem>> {
    let wanted = policy_of(config)?;
    let unreadable = || vec![problem("", "The running settings could not be compared.")];
    let mut value = serde_json::to_value(&wanted).map_err(|_| unreadable())?;
    let current = serde_json::to_value(running).map_err(|_| unreadable())?;
    for (field, key) in MAPPED {
        if needs_restart(key)
            && let Some(old) = leaf(&current, field)
        {
            set_leaf(&mut value, field, old.clone());
        }
    }
    serde_json::from_value(value).map_err(|_| unreadable())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;
    use crate::patch::Change;
    use serde_json::{Map, json};
    use std::collections::BTreeSet;

    /// Every value of a policy that is not itself a table, by its path.
    fn leaves(value: &Value, at: &str, out: &mut Vec<(String, Value)>) {
        match value {
            // One value of its own: an account is a key in it, not a field.
            Value::Object(_) if at == "account_parallel" => {
                out.push((at.to_string(), value.clone()));
            }
            Value::Object(map) => {
                for (k, v) in map {
                    let path = if at.is_empty() {
                        k.clone()
                    } else {
                        format!("{at}.{k}")
                    };
                    leaves(v, &path, out);
                }
            }
            other @ (Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)) => out.push((at.to_string(), other.clone())),
        }
    }

    fn leaves_of(policy: &Policy) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        leaves(&serde_json::to_value(policy).unwrap(), "", &mut out);
        out
    }

    fn config_with(changes: &[Change]) -> Config {
        let text = crate::patch("", changes).unwrap();
        let parsed = parse(&text);
        assert_eq!(parsed.problems, vec![]);
        parsed.config
    }

    fn set(path: &str, value: Value) -> Change {
        Change::Set {
            path: path.to_string(),
            value,
        }
    }

    #[test]
    fn every_field_of_the_policy_has_a_setting_or_a_reason_and_never_both() {
        // `backoff.outage_after` is left out of the saved form when it is the usual value, so
        // the list of fields is taken from a policy where it is not.
        let mut unusual = Policy::default();
        unusual.backoff.outage_after = domain::time::Span::from_minutes(6);
        let fields: BTreeSet<String> = leaves_of(&unusual)
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        let mapped: BTreeSet<String> = MAPPED.iter().map(|(f, _)| (*f).to_string()).collect();
        let fixed: BTreeSet<String> = CONSTANTS.iter().map(|(f, _)| (*f).to_string()).collect();
        assert_eq!(mapped.len(), MAPPED.len(), "a field is mapped twice");
        assert_eq!(fixed.len(), CONSTANTS.len(), "a field is listed twice");
        assert_eq!(
            mapped.intersection(&fixed).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "a field has a setting and is also called fixed"
        );
        let decided: BTreeSet<String> = mapped.union(&fixed).cloned().collect();
        assert_eq!(
            fields.difference(&decided).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "a field of the policy has neither a setting nor a reason"
        );
        assert_eq!(
            decided.difference(&fields).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "a table names a field the policy does not have"
        );
        for (field, reason) in CONSTANTS {
            assert!(reason.len() > 40, "{field} needs a real reason");
        }
        for (field, key) in MAPPED {
            assert!(def_of(key).is_some(), "{field}: {key} is not a key");
        }
    }

    #[test]
    fn the_default_settings_make_the_default_policy() {
        assert_eq!(policy_of(&Config::defaults()), Ok(Policy::default()));
    }

    #[test]
    fn a_sign_in_account_takes_one_step_at_a_time_unless_the_settings_say_more() {
        let of = |extra: &str| {
            let text = format!(
                "[[runtime_account]]\nid = \"plan\"\nruntime = \"claude-code\"\n\
                 provider = \"claude-subscription\"\nauth = \"subscription\"\n{extra}"
            );
            let policy = policy_of(&crate::parse(&text).config).unwrap();
            policy
                .account_parallel
                .values()
                .copied()
                .collect::<Vec<_>>()
        };
        assert_eq!(of(""), [1]);
        assert_eq!(of("parallel = 3\n"), [3]);
    }

    /// One change for each mapped field, and the key it is made through.
    fn one_change_each() -> Vec<(&'static str, Vec<Change>)> {
        let other = Change::AddBlock {
            kind: "runtime_account".to_string(),
            fields: {
                let mut f = Map::new();
                f.insert("id".to_string(), json!("other"));
                f.insert("runtime".to_string(), json!("scripted"));
                f
            },
        };
        let mut keyed = Map::new();
        keyed.insert("id".to_string(), json!("keyed"));
        keyed.insert("runtime".to_string(), json!("claude-code"));
        keyed.insert("provider".to_string(), json!("anthropic"));
        keyed.insert("auth".to_string(), json!("api_key"));
        keyed.insert("api_key".to_string(), json!("secret:runtime.keyed.api_key"));
        let mut all = vec![
            (
                "accounts_with_credential",
                vec![Change::AddBlock {
                    kind: "runtime_account".to_string(),
                    fields: keyed,
                }],
            ),
            (
                "account_parallel",
                vec![Change::AddBlock {
                    kind: "runtime_account".to_string(),
                    fields: {
                        let mut f = Map::new();
                        f.insert("id".to_string(), json!("both"));
                        f.insert("runtime".to_string(), json!("scripted"));
                        f.insert("parallel".to_string(), json!(2));
                        f
                    },
                }],
            ),
            (
                "limits.max_parallel",
                vec![set("limits.max_parallel", json!(6))],
            ),
            (
                "limits.per_project",
                vec![set("limits.per_project", json!(1))],
            ),
            (
                "limits.tick_seconds",
                vec![set("limits.tick_seconds", json!(9))],
            ),
            (
                "budget.reserve_for_human_percent",
                vec![set("budget.reserve_for_human_percent", json!(35))],
            ),
            (
                "budget.self_work_share_percent",
                vec![set("budget.self_work_share_percent", json!(45))],
            ),
            (
                "budget.weekly_floor",
                vec![set("budget.weekly_floor", json!(150))],
            ),
            (
                "budget.self_work_sprint_until",
                vec![set(
                    "budget.self_work_sprint_until",
                    json!("2027-01-10T00:00:00Z"),
                )],
            ),
            (
                "budget.ticket_cost_ceiling.small",
                vec![set("budget.ticket_cost_ceiling.small", json!(4))],
            ),
            (
                "budget.ticket_cost_ceiling.standard",
                vec![set("budget.ticket_cost_ceiling.standard", json!(12))],
            ),
            (
                "budget.ticket_cost_ceiling.large",
                vec![set("budget.ticket_cost_ceiling.large", json!(30))],
            ),
            (
                "escalation.escalate_at",
                vec![set("policy.work_failures_escalate_at", json!(1))],
            ),
            (
                "escalation.diagnose_at",
                vec![set("policy.work_failures_diagnose_at", json!(4))],
            ),
            (
                "escalation.park_at",
                vec![set("policy.work_failures_park_at", json!(8))],
            ),
            ("merge", vec![set("policy.merge", json!("approval"))]),
            (
                "runner.labels",
                vec![set("runner.builtin.labels", json!(["arm"]))],
            ),
            (
                "runner.capacity",
                vec![set("runner.builtin.capacity", json!(3))],
            ),
            (
                "timeouts.no_progress_agent",
                vec![set("timeouts.agent_silence_seconds", json!(30))],
            ),
            (
                "timeouts.no_progress_command",
                vec![set("timeouts.command_silence_seconds", json!(40))],
            ),
            (
                "workspace_grace",
                vec![set("timeouts.workspace_grace_seconds", json!(5))],
            ),
            (
                "unopened_after",
                vec![set("telemetry.unopened_after", json!(3))],
            ),
            (
                "retention.spend",
                vec![set("retention.spend_days", json!(100))],
            ),
            (
                "retention.verdicts",
                vec![set("retention.verdicts_days", json!(31))],
            ),
            (
                "retention.gate_results",
                vec![set("retention.gate_results_days", json!(32))],
            ),
            (
                "retention.eval_cases",
                vec![set("retention.eval_cases_days", json!(366))],
            ),
            (
                "question_default_after",
                vec![set("questions.default_after_hours", json!(0))],
            ),
        ];
        for effort in ["small", "standard", "large", "reviewer"] {
            let field = |what: &str| format!("profiles.{effort}.{what}");
            let key = |what: &str| format!("profiles.{effort}.{what}");
            let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
            all.push((
                leak(field("account")),
                vec![other.clone(), set(&key("account"), json!("other"))],
            ));
            all.push((leak(field("model")), vec![set(&key("model"), json!("m-2"))]));
            all.push((
                leak(field("max_turns")),
                vec![set(&key("max_turns"), json!(77))],
            ));
            all.push((
                leak(field("timeout")),
                vec![set(&key("timeout_minutes"), json!(11))],
            ));
        }
        all
    }

    #[test]
    fn each_setting_changes_its_field_of_the_policy_and_no_other() {
        let tried = one_change_each();
        let tried_fields: BTreeSet<&str> = tried.iter().map(|(f, _)| *f).collect();
        let mapped: BTreeSet<&str> = MAPPED.iter().map(|(f, _)| *f).collect();
        assert_eq!(tried_fields, mapped, "a mapped field has no test");
        let base = leaves_of(&Policy::default());
        for (field, changes) in tried {
            let policy = policy_of(&config_with(&changes)).unwrap();
            let changed: Vec<String> = leaves_of(&policy)
                .into_iter()
                .zip(&base)
                .filter(|(now, was)| now != *was)
                .map(|(now, _)| now.0)
                .collect();
            assert_eq!(changed, vec![field.to_string()], "{changes:?}");
        }
    }

    #[test]
    fn a_setting_that_makes_no_policy_is_a_problem_with_its_key() {
        // Seven days is the least spending records may be kept: the weekly share needs them.
        let mut config = Config::defaults();
        config.retention.spend_days = 3;
        let problems = policy_of(&config).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].path, "retention.spend_days");
        let mut config = Config::defaults();
        config.budget.self_work_sprint_until = Some("soon".to_string());
        assert_eq!(
            policy_of(&config).unwrap_err()[0].path,
            "budget.self_work_sprint_until"
        );
        let mut config = Config::defaults();
        config.profiles.get_mut("small").unwrap().account = "Not_Valid".to_string();
        assert_eq!(
            policy_of(&config).unwrap_err()[0].path,
            "profiles.small.account"
        );
    }

    #[test]
    fn a_refused_setting_is_named_by_a_key_that_exists_in_the_file() {
        let mut config = Config::defaults();
        config.retention.spend_days = 3;
        config.profiles.get_mut("small").unwrap().timeout_minutes = 0;
        config.runner.builtin.capacity = 0;
        let problems = policy_of(&config).unwrap_err();
        assert!(!problems.is_empty());
        for p in problems {
            let key = if p.path.starts_with("profiles.") {
                p.path.replacen("small.", "", 1)
            } else {
                p.path.clone()
            };
            assert!(def_of(&key).is_some() || def_of(&p.path).is_some(), "{p}");
        }
    }

    #[test]
    fn the_retention_keys_hold_the_bounds_the_domain_validates() {
        for (key, field) in [
            ("retention.spend_days", "spend"),
            ("retention.verdicts_days", "verdicts"),
            ("retention.gate_results_days", "gate_results"),
            ("retention.eval_cases_days", "eval_cases"),
        ] {
            let def = def_of(key).unwrap();
            let crate::def::Ty::Int { min, max } = def.ty else {
                panic!("{key} is not a number of days");
            };
            let at = |days: i64| {
                let mut r = domain::policy::Retention::default();
                match field {
                    "spend" => r.spend = Span::from_days(days),
                    "verdicts" => r.verdicts = Span::from_days(days),
                    "gate_results" => r.gate_results = Span::from_days(days),
                    _ => r.eval_cases = Span::from_days(days),
                }
                Policy {
                    retention: r,
                    ..Policy::default()
                }
            };
            assert!(at(min).validate().is_empty(), "{key} at its least");
            assert!(at(max).validate().is_empty(), "{key} at its most");
            assert!(!at(min - 1).validate().is_empty(), "{key} below its least");
            assert!(!at(max + 1).validate().is_empty(), "{key} above its most");
        }
    }

    #[test]
    fn a_running_engine_takes_a_changed_setting_unless_it_needs_a_restart() {
        let changed = config_with(&[
            set("limits.tick_seconds", json!(9)),
            set("limits.max_parallel", json!(6)),
            set("retention.verdicts_days", json!(40)),
        ]);
        let running = Policy::default();
        let live = live_policy(&changed, &running).unwrap();
        assert_eq!(live.limits.tick_seconds, 5, "waits for a restart");
        assert_eq!(live.limits.max_parallel, 6);
        assert_eq!(live.retention.verdicts, Span::from_days(40));
        assert_eq!(policy_of(&changed).unwrap().limits.tick_seconds, 9);
        // The only mapped setting that needs a restart is the tick; the rest reach a running engine.
        let waiting: Vec<&str> = MAPPED
            .iter()
            .filter(|(_, key)| needs_restart(key))
            .map(|(field, _)| *field)
            .collect();
        assert_eq!(waiting, vec!["limits.tick_seconds"]);
    }
}
