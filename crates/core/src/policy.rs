//! The part of `config.toml` the engine decides with (spec 06 section 2, spec 04). Every
//! number the engine uses is a field here with the spec's default; `State` holds one and
//! `Command::SetPolicy` replaces it after the API has validated it.

use crate::manifest::Problem;
use crate::time::{Money, Span, Time};
use crate::types::{AccountId, Effort, Profile, Role};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeMode {
    /// A passing gate set and verdict merge by themselves.
    Auto,
    /// A person approves each merge.
    Approval,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Running agent steps, all projects.
    pub max_parallel: u32,
    pub per_project: u32,
    pub tick_seconds: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_parallel: 4,
            per_project: 2,
            tick_seconds: 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CostCeiling {
    pub small: Money,
    pub standard: Money,
    pub large: Money,
}

impl Default for CostCeiling {
    fn default() -> Self {
        CostCeiling {
            small: Money::from_units(3),
            standard: Money::from_units(10),
            large: Money::from_units(25),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BudgetPolicy {
    pub reserve_for_human_percent: u32,
    pub self_work_share_percent: u32,
    /// A normal week's budget: the share is taken of the larger of actual spend and this.
    pub weekly_floor: Money,
    /// Until this time the share is treated as 100%.
    pub self_work_sprint_until: Option<Time>,
    pub ticket_cost_ceiling: CostCeiling,
    /// The trailing window the share is measured over.
    pub window: Span,
}

impl Default for BudgetPolicy {
    fn default() -> Self {
        BudgetPolicy {
            reserve_for_human_percent: 20,
            self_work_share_percent: 20,
            weekly_floor: Money::from_units(100),
            self_work_sprint_until: None,
            ticket_cost_ceiling: CostCeiling::default(),
            window: Span::from_days(7),
        }
    }
}

/// The work-failure thresholds (spec 04 section 5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Escalation {
    pub escalate_at: u32,
    pub diagnose_at: u32,
    pub park_at: u32,
}

impl Default for Escalation {
    fn default() -> Self {
        Escalation {
            escalate_at: 2,
            diagnose_at: 3,
            park_at: 6,
        }
    }
}

/// What an effort name maps to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSettings {
    pub account: AccountId,
    pub model: String,
    pub max_turns: u32,
    pub timeout: Span,
}

fn scripted(max_turns: u32, minutes: i64) -> ProfileSettings {
    ProfileSettings {
        account: AccountId::scripted(),
        model: "scripted".to_string(),
        max_turns,
        timeout: Span::from_minutes(minutes),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profiles {
    pub small: ProfileSettings,
    pub standard: ProfileSettings,
    pub large: ProfileSettings,
    pub reviewer: ProfileSettings,
}

impl Default for Profiles {
    fn default() -> Self {
        Profiles {
            small: scripted(150, 30),
            standard: scripted(300, 60),
            large: scripted(300, 90),
            reviewer: scripted(100, 20),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunnerDefaults {
    pub labels: Vec<String>,
    pub capacity: u32,
}

impl Default for RunnerDefaults {
    fn default() -> Self {
        RunnerDefaults {
            labels: vec!["linux".to_string(), "docker".to_string()],
            capacity: 8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeouts {
    pub lease_ttl: Span,
    pub heartbeat: Span,
    /// Agent steps: no log output, workspace change or result for this long ends the attempt.
    pub no_progress_agent: Span,
    /// Command and gate steps without their own setting.
    pub no_progress_command: Span,
    /// A gate with no `timeout_minutes`.
    pub gate: Span,
    /// A wait on a question that has no deadline of its own ends here, and the ticket parks.
    pub question_wait: Span,
    /// The bounded wait after an incident (environment failures, merge rounds).
    pub incident_wait: Span,
    /// A project pipeline's approval step without a deadline of its own.
    pub approval_wait: Span,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts {
            lease_ttl: Span::from_secs(60),
            heartbeat: Span::from_secs(15),
            no_progress_agent: Span::from_minutes(10),
            no_progress_command: Span::from_minutes(10),
            gate: Span::from_minutes(20),
            question_wait: Span::from_days(7),
            incident_wait: Span::from_hours(1),
            approval_wait: Span::from_hours(24),
        }
    }
}

/// The longest any wait or timeout may be: invariant 4 refuses a deadline further away.
pub const MAX_WAIT: Span = Span::from_days(400);

/// The shortest and longest time a row may be kept (`Command::Prune`).
pub(crate) const MIN_RETENTION: Span = Span::from_days(1);
pub(crate) const MAX_RETENTION: Span = Span::from_days(3650);

/// How long old rows are kept before `Command::Prune` removes them. A row that open work, a
/// running run or the budget window still needs is kept longer, whatever these say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Retention {
    /// Spend rows. Never shorter than `budget.window`, which the share is measured over.
    pub spend: Span,
    pub verdicts: Span,
    pub gate_results: Span,
    pub eval_cases: Span,
}

impl Default for Retention {
    fn default() -> Self {
        Retention {
            spend: Span::from_days(90),
            verdicts: Span::from_days(30),
            gate_results: Span::from_days(30),
            eval_cases: Span::from_days(365),
        }
    }
}

/// The longest an outage may last before it is an incident (spec 07 section 4, R9): an outage
/// of ten minutes must already be one.
pub(crate) const MAX_OUTAGE_BEFORE_INCIDENT: Span = Span::from_minutes(10);

/// Environment retries: 30 s doubling to 30 min; after `incident_after` in a row, or when the
/// other side has not answered for `outage_after`, whichever comes first, an incident.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backoff {
    pub base: Span,
    pub cap: Span,
    pub incident_after: u32,
    /// How long a connection may stay down before the outage is an incident; always shorter
    /// than ten minutes. Written only when it is not the usual five minutes, so that a state
    /// saved before this value existed still has the digest it was saved with.
    #[serde(skip_serializing_if = "is_usual_outage")]
    pub outage_after: Span,
}

fn is_usual_outage(span: &Span) -> bool {
    *span == Span::from_minutes(5)
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            base: Span::from_secs(30),
            cap: Span::from_minutes(30),
            incident_after: 6,
            outage_after: Span::from_minutes(5),
        }
    }
}

/// Capacity units each kind of step takes on a runner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weights {
    pub agent: u32,
    pub gates: u32,
    pub command: u32,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            agent: 2,
            gates: 2,
            command: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// The accounts whose agent steps need a credential handed to them.
    pub accounts_with_credential: BTreeSet<AccountId>,
    /// The most agent steps at once on an account that has such a limit.
    pub account_parallel: BTreeMap<AccountId, u32>,
    pub limits: Limits,
    pub budget: BudgetPolicy,
    pub escalation: Escalation,
    pub merge: MergeMode,
    pub profiles: Profiles,
    pub runner: RunnerDefaults,
    pub timeouts: Timeouts,
    pub backoff: Backoff,
    pub weights: Weights,
    /// Rebuilds of a merge candidate before an incident.
    pub merge_rounds_max: u32,
    /// Ticks of recorded inputs the replay ring buffer keeps.
    pub replay_buffer_ticks: u32,
    /// Consecutive ticks a ready, unheld item may go undispatched before a `stall` incident.
    pub stall_ticks: u32,
    /// A ticket closed this recently still blocks a near-duplicate.
    pub duplicate_window: Span,
    /// A file that no agent opened in this many attempts is reported.
    pub unopened_after: u32,
    /// A reversible question takes its recommended answer this long after it is asked;
    /// zero means never.
    pub question_default_after: Span,
    pub flake_sightings: u32,
    pub flake_window: Span,
    pub finding_class_window: Span,
    /// A workspace nobody wants is removed after this long.
    pub workspace_grace: Span,
    /// Ticks after a cancel by which no container or open change request may remain.
    pub cancel_grace_ticks: u32,
    /// Diagnoses that return nothing valid are retried this many times, then the ticket parks.
    pub diagnosis_retries: u32,
    /// Unhealthy checks in a row before a service is restarted.
    pub unhealthy_checks: u32,
    /// How long old spend, verdicts, gate results and evaluation cases are kept.
    pub retention: Retention,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            accounts_with_credential: BTreeSet::new(),
            account_parallel: BTreeMap::new(),
            limits: Limits::default(),
            budget: BudgetPolicy::default(),
            escalation: Escalation::default(),
            merge: MergeMode::Auto,
            profiles: Profiles::default(),
            runner: RunnerDefaults::default(),
            timeouts: Timeouts::default(),
            backoff: Backoff::default(),
            weights: Weights::default(),
            merge_rounds_max: 5,
            replay_buffer_ticks: 2_000,
            stall_ticks: 3,
            duplicate_window: Span::from_days(7),
            unopened_after: 20,
            question_default_after: Span::from_hours(24),
            flake_sightings: 3,
            flake_window: Span::from_days(7),
            finding_class_window: Span::from_days(30),
            workspace_grace: Span::from_hours(1),
            cancel_grace_ticks: 2,
            diagnosis_retries: 1,
            unhealthy_checks: 2,
            retention: Retention::default(),
        }
    }
}

impl Policy {
    pub fn profile(&self, profile: Profile) -> &ProfileSettings {
        match profile {
            Profile::Small => &self.profiles.small,
            Profile::Standard => &self.profiles.standard,
            Profile::Large => &self.profiles.large,
        }
    }

    /// The cost at which a ticket of this profile parks.
    pub fn ceiling(&self, profile: Profile) -> Money {
        let c = &self.budget.ticket_cost_ceiling;
        match profile {
            Profile::Small => c.small,
            Profile::Standard => c.standard,
            Profile::Large => c.large,
        }
    }

    /// The settings an agent step of `role` runs with: the role's effort, and the ticket's
    /// profile where the role says `request`.
    pub fn settings_for(&self, role: Role, profile: Profile) -> &ProfileSettings {
        match role.effort() {
            Effort::Request => self.profile(profile),
            Effort::Small => &self.profiles.small,
            Effort::Standard => &self.profiles.standard,
            Effort::Large => &self.profiles.large,
            Effort::Reviewer => &self.profiles.reviewer,
        }
    }

    /// Hard timeout of an agent step: small 30, standard 60, large 90 minutes; review 20.
    pub(crate) fn hard_timeout(&self, role: Role, profile: Profile) -> Span {
        self.settings_for(role, profile).timeout
    }

    pub fn validate(&self) -> Vec<Problem> {
        let mut check = Check(Vec::new());
        self.check_counts(&mut check);
        self.check_times(&mut check);
        self.check_retention(&mut check);
        check.0
    }

    fn check_retention(&self, check: &mut Check) {
        let r = &self.retention;
        for (path, span) in [
            ("retention.spend", r.spend),
            ("retention.verdicts", r.verdicts),
            ("retention.gate_results", r.gate_results),
            ("retention.eval_cases", r.eval_cases),
        ] {
            check.need(
                (MIN_RETENTION..=MAX_RETENTION).contains(&span),
                path,
                "must be between 1 day and 10 years",
            );
        }
        check.need(
            r.spend >= self.budget.window,
            "retention.spend",
            "must not be shorter than the window the budget is measured over",
        );
    }

    fn check_counts(&self, check: &mut Check) {
        let mut need = |ok: bool, path: &str, message: &str| check.need(ok, path, message);
        let e = &self.escalation;
        need(
            e.escalate_at >= 1,
            "policy.work_failures_escalate_at",
            "must be at least 1",
        );
        need(
            e.escalate_at <= e.diagnose_at,
            "policy.work_failures_diagnose_at",
            "must not come before the escalate threshold",
        );
        need(
            e.diagnose_at < e.park_at,
            "policy.work_failures_park_at",
            "must come after the diagnose threshold",
        );
        need(
            self.budget.reserve_for_human_percent <= 100,
            "budget.reserve_for_human_percent",
            "must be 0 to 100",
        );
        need(
            self.budget.self_work_share_percent <= 100,
            "budget.self_work_share_percent",
            "must be 0 to 100",
        );
        need(
            self.limits.max_parallel >= 1,
            "limits.max_parallel",
            "must be at least 1",
        );
        need(
            self.limits.per_project >= 1,
            "limits.per_project",
            "must be at least 1",
        );
        need(
            self.limits.tick_seconds >= 1,
            "limits.tick_seconds",
            "must be at least 1",
        );
        need(self.stall_ticks >= 1, "stall_ticks", "must be at least 1");
        need(
            self.unopened_after >= 1,
            "unopened_after",
            "must be at least 1",
        );
        need(
            self.merge_rounds_max >= 1,
            "merge_rounds_max",
            "must be at least 1",
        );
        need(
            self.replay_buffer_ticks >= 1,
            "replay_buffer_ticks",
            "must be at least 1",
        );
        need(
            self.backoff.base > Span::ZERO,
            "backoff.base",
            "must be positive",
        );
        need(
            self.backoff.cap >= self.backoff.base,
            "backoff.cap",
            "must not be below the base",
        );
        need(
            self.backoff.outage_after > Span::ZERO
                && self.backoff.outage_after < MAX_OUTAGE_BEFORE_INCIDENT,
            "backoff.outage_after",
            "must be positive and under ten minutes",
        );
        need(
            self.backoff.incident_after >= 1,
            "backoff.incident_after",
            "must be at least 1",
        );
        need(
            self.timeouts.lease_ttl > self.timeouts.heartbeat,
            "timeouts.lease_ttl",
            "must be longer than the heartbeat",
        );
    }

    fn check_times(&self, check: &mut Check) {
        let mut need = |ok: bool, path: &str, message: &str| check.need(ok, path, message);
        let t = &self.timeouts;
        for (path, span) in [
            ("timeouts.lease_ttl", t.lease_ttl),
            ("timeouts.heartbeat", t.heartbeat),
            ("timeouts.no_progress_agent", t.no_progress_agent),
            ("timeouts.no_progress_command", t.no_progress_command),
            ("timeouts.gate", t.gate),
            ("timeouts.question_wait", t.question_wait),
            ("timeouts.incident_wait", t.incident_wait),
            ("timeouts.approval_wait", t.approval_wait),
            ("profiles.small.timeout", self.profiles.small.timeout),
            ("profiles.standard.timeout", self.profiles.standard.timeout),
            ("profiles.large.timeout", self.profiles.large.timeout),
            ("profiles.reviewer.timeout", self.profiles.reviewer.timeout),
            ("budget.window", self.budget.window),
            ("flake_window", self.flake_window),
            ("finding_class_window", self.finding_class_window),
        ] {
            // A wait that is zero is a loop; one longer than any wait may be breaks invariant 4.
            need(
                span > Span::ZERO && span <= MAX_WAIT,
                path,
                "must be positive and at most 400 days",
            );
        }
        need(
            self.question_default_after >= Span::ZERO && self.question_default_after <= MAX_WAIT,
            "question_default_after",
            "must be between zero and 400 days",
        );
        need(
            self.duplicate_window >= Span::ZERO && self.workspace_grace >= Span::ZERO,
            "duplicate_window",
            "must not be negative",
        );
        for (path, weight) in [
            ("weights.agent", self.weights.agent),
            ("weights.gates", self.weights.gates),
            ("weights.command", self.weights.command),
        ] {
            need(weight >= 1, path, "must be at least 1");
        }
        for (path, ceiling) in [
            (
                "budget.ticket_cost_ceiling.small",
                self.budget.ticket_cost_ceiling.small,
            ),
            (
                "budget.ticket_cost_ceiling.standard",
                self.budget.ticket_cost_ceiling.standard,
            ),
            (
                "budget.ticket_cost_ceiling.large",
                self.budget.ticket_cost_ceiling.large,
            ),
        ] {
            need(ceiling > Money::ZERO, path, "must be positive");
        }
        need(
            self.unhealthy_checks >= 1,
            "unhealthy_checks",
            "must be at least 1",
        );
        need(
            self.runner.capacity >= 1,
            "runner.capacity",
            "must be at least 1",
        );
    }
}

/// The problems found so far.
struct Check(Vec<Problem>);

impl Check {
    fn need(&mut self, ok: bool, path: &str, message: &str) {
        if !ok {
            self.0.push(Problem {
                path: path.to_string(),
                message: message.to_string(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_specs_numbers() {
        let p = Policy::default();
        assert_eq!(
            (
                p.limits.max_parallel,
                p.limits.per_project,
                p.limits.tick_seconds
            ),
            (4, 2, 5)
        );
        assert_eq!(
            (
                p.budget.reserve_for_human_percent,
                p.budget.self_work_share_percent
            ),
            (20, 20)
        );
        assert_eq!(p.budget.weekly_floor, Money::from_units(100));
        assert_eq!(p.ceiling(Profile::Small), Money::from_units(3));
        assert_eq!(p.ceiling(Profile::Standard), Money::from_units(10));
        assert_eq!(p.ceiling(Profile::Large), Money::from_units(25));
        assert_eq!(
            (
                p.escalation.escalate_at,
                p.escalation.diagnose_at,
                p.escalation.park_at
            ),
            (2, 3, 6)
        );
        assert_eq!(p.merge, MergeMode::Auto);
        assert_eq!(
            p.hard_timeout(Role::Implement, Profile::Small),
            Span::from_minutes(30)
        );
        assert_eq!(
            p.hard_timeout(Role::Implement, Profile::Standard),
            Span::from_minutes(60)
        );
        assert_eq!(
            p.hard_timeout(Role::Implement, Profile::Large),
            Span::from_minutes(90)
        );
        assert_eq!(
            p.hard_timeout(Role::Review, Profile::Small),
            Span::from_minutes(20)
        );
        assert_eq!(
            p.hard_timeout(Role::Diagnose, Profile::Small),
            Span::from_minutes(90)
        );
        assert_eq!(p.timeouts.lease_ttl, Span::from_secs(60));
        assert_eq!(p.timeouts.heartbeat, Span::from_secs(15));
        assert_eq!(p.timeouts.no_progress_agent, Span::from_minutes(10));
        assert_eq!(p.timeouts.gate, Span::from_minutes(20));
        assert_eq!(
            (p.backoff.base, p.backoff.cap, p.backoff.incident_after),
            (Span::from_secs(30), Span::from_minutes(30), 6)
        );
        assert_eq!(
            (p.merge_rounds_max, p.replay_buffer_ticks, p.stall_ticks),
            (5, 2_000, 3)
        );
        assert_eq!((p.flake_sightings, p.flake_window), (3, Span::from_days(7)));
        assert_eq!(p.finding_class_window, Span::from_days(30));
        assert_eq!(p.duplicate_window, Span::from_days(7));
        assert_eq!(p.runner.capacity, 8);
        assert_eq!(p.profiles.small.max_turns, 150);
        assert_eq!(p.profiles.reviewer.max_turns, 100);
        assert!(p.validate().is_empty());
    }

    #[test]
    fn a_partial_policy_fills_in_defaults() {
        let p: Policy =
            serde_json::from_str(r#"{"limits":{"max_parallel":9},"merge":"approval"}"#).unwrap();
        assert_eq!(p.limits.max_parallel, 9);
        assert_eq!(p.limits.per_project, 2);
        assert_eq!(p.merge, MergeMode::Approval);
        assert_eq!(p.stall_ticks, 3);
        let empty: Policy = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Policy::default());
        assert_eq!(
            serde_json::from_str::<Policy>(&serde_json::to_string(&p).unwrap()).unwrap(),
            p
        );
    }

    #[test]
    fn validation_names_the_key() {
        let mut p = Policy::default();
        p.escalation.diagnose_at = 7;
        p.limits.max_parallel = 0;
        p.backoff.cap = Span::from_secs(1);
        let paths: Vec<String> = p.validate().into_iter().map(|x| x.path).collect();
        for want in [
            "policy.work_failures_park_at",
            "limits.max_parallel",
            "backoff.cap",
        ] {
            assert!(paths.contains(&want.to_string()), "{want} in {paths:?}");
        }
    }

    #[test]
    fn r09_an_outage_must_become_an_incident_before_ten_minutes() {
        assert!(Policy::default().backoff.outage_after < MAX_OUTAGE_BEFORE_INCIDENT);
        for bad in [Span::ZERO, Span::from_minutes(10), Span::from_minutes(30)] {
            let mut p = Policy::default();
            p.backoff.outage_after = bad;
            let paths: Vec<String> = p.validate().into_iter().map(|x| x.path).collect();
            assert_eq!(paths, vec!["backoff.outage_after".to_string()], "{bad:?}");
        }
        let mut p = Policy::default();
        p.backoff.outage_after = Span::from_minutes(9);
        assert!(p.validate().is_empty());
    }
}
