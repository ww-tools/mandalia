//! Attempts, leases and outcomes (spec 04 section 3). An attempt's lifecycle is
//! three distinct values, so an operation that makes no sense in a state has no
//! method to call: a finished attempt has no lease to renew.
//!
//! ```compile_fail
//! use domain::model::attempt::Finished;
//! use domain::model::attempt::Outcome;
//! use domain::time::Time;
//! // A finished attempt has no lease: `Finished` has no `renew` to call.
//! let mut done = Finished { at: Time::EPOCH, outcome: Outcome::Ok };
//! done.renew(Time::EPOCH);
//! ```
//!
//! The lease of a running attempt can be renewed, so the failure above is the missing method:
//!
//! ```
//! use domain::model::attempt::{Markers, Running};
//! use domain::time::Time;
//! let mut running = Running {
//!     started: Time::EPOCH,
//!     lease_expires: Time::EPOCH,
//!     hard_deadline: Time::EPOCH,
//!     last_progress: Time::EPOCH,
//!     markers: Markers::default(),
//! };
//! running.renew(Time::from_millis(60_000));
//! assert_eq!(running.lease_expires, Time::from_millis(60_000));
//! ```

use crate::output::Finding;
use crate::time::{Money, Span, Time};
use crate::types::{
    AccountId, AttemptId, BlobHash, Profile, ProjectId, Role, RunId, RunnerId, StepId, TicketId,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkDetail {
    GateFailed,
    CriteriaUnmet,
    ReviewFailed,
    NoResult,
    AgentFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvDetail {
    RunnerLost,
    TimeoutInfra,
    Flaky,
    BaseBroken,
    /// Failed on a base that main has moved past: nothing is known about main.
    BaseMoved,
    ForgeError,
    ImageError,
    EngineError,
    CredentialRejected,
    /// The AI provider was overloaded or failed.
    ProviderError,
}

impl EnvDetail {
    /// `credential_rejected` skips the backoff: it holds the account at once.
    pub(crate) fn skips_backoff(self) -> bool {
        match self {
            EnvDetail::CredentialRejected => true,
            EnvDetail::RunnerLost
            | EnvDetail::TimeoutInfra
            | EnvDetail::Flaky
            | EnvDetail::BaseBroken
            | EnvDetail::BaseMoved
            | EnvDetail::ForgeError
            | EnvDetail::ImageError
            | EnvDetail::EngineError
            | EnvDetail::ProviderError => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockedDetail {
    Question,
    NeedsHuman,
}

/// Every attempt ends with exactly one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Work(WorkDetail),
    Environment(EnvDetail),
    /// A usage hold: wait until the meter's reset time.
    Budget,
    Conflict,
    Blocked(BlockedDetail),
}

/// The class alone, for the spend ledger and metrics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeClass {
    Ok,
    Work,
    Environment,
    Budget,
    Conflict,
    Blocked,
}

impl Outcome {
    /// True only for `work` (L6, invariant 3).
    pub(crate) fn counts_as_work_failure(&self) -> bool {
        match self {
            Outcome::Work(_) => true,
            Outcome::Ok
            | Outcome::Environment(_)
            | Outcome::Budget
            | Outcome::Conflict
            | Outcome::Blocked(_) => false,
        }
    }

    pub fn class(&self) -> OutcomeClass {
        match self {
            Outcome::Ok => OutcomeClass::Ok,
            Outcome::Work(_) => OutcomeClass::Work,
            Outcome::Environment(_) => OutcomeClass::Environment,
            Outcome::Budget => OutcomeClass::Budget,
            Outcome::Conflict => OutcomeClass::Conflict,
            Outcome::Blocked(_) => OutcomeClass::Blocked,
        }
    }
}

/// What a heartbeat reports about a running attempt. Only a change in these (or a
/// report) is progress; a lease renewal is not (L30).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Markers {
    pub log_bytes: u64,
    pub workspace_changed: Option<Time>,
    /// Tokens and cost seen so far in this attempt. They never go down.
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost: Money,
    /// The program has said what it cost.
    pub cost_known: bool,
}

/// Granted, not yet reported running. There is no progress to measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leased {
    pub lease_expires: Time,
    pub hard_deadline: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub started: Time,
    pub lease_expires: Time,
    pub hard_deadline: Time,
    pub last_progress: Time,
    pub markers: Markers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    pub at: Time,
    pub outcome: Outcome,
}

impl Leased {
    pub fn renew(&mut self, until: Time) {
        self.lease_expires = until;
    }
}

impl Running {
    pub fn renew(&mut self, until: Time) {
        self.lease_expires = until;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptState {
    Leased(Leased),
    Running(Running),
    Finished(Finished),
}

/// An operation an attempt's current state does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptError {
    AlreadyFinished,
    NotLeased,
}

/// What `Attempt::lease` needs.
#[derive(Clone, Debug)]
pub struct NewAttempt {
    pub id: AttemptId,
    pub step: StepId,
    pub run: RunId,
    pub ticket: Option<TicketId>,
    pub project: ProjectId,
    pub runner: RunnerId,
    pub account: Option<AccountId>,
    pub profile: Option<Profile>,
    /// The agent role of the step; none for any other kind of step.
    pub role: Option<Role>,
    /// The mark of the role's brief text; empty for a step with no agent.
    pub brief: String,
    pub kernel_version: String,
    pub now: Time,
    pub lease_ttl: Span,
    pub hard_timeout: Span,
    pub no_progress_timeout: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub id: AttemptId,
    pub step: StepId,
    pub run: RunId,
    pub ticket: Option<TicketId>,
    pub project: ProjectId,
    pub runner: RunnerId,
    pub state: AttemptState,
    pub no_progress_timeout: Span,
    pub account: Option<AccountId>,
    pub profile: Option<Profile>,
    pub role: Option<Role>,
    pub brief: String,
    pub kernel_version: String,
    /// When the lease was granted.
    pub leased_at: Time,
    pub cost: Money,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// False when an agent ran and nobody said what it cost: the figures read "at least".
    pub cost_known: bool,
    /// The agent's own report has been counted. A late report is taken only before this.
    pub billed: bool,
    /// The person restarted its ticket since: what it cost is not against the new ceiling.
    #[serde(default)]
    pub(crate) before_restart: bool,
    pub inputs_opened: Vec<String>,
    pub inputs_offered: Vec<String>,
    /// Its result was refused and handed back: the step is not counted as failed for it.
    pub handed_back: bool,
    /// Why its result was refused and handed back.
    pub refused: Vec<String>,
    /// What this attempt's failure found to fix.
    pub findings: Vec<Finding>,
    pub log: Option<BlobHash>,
    pub result: Option<BlobHash>,
    /// Set when the kernel wants the runner to stop it and remove its container.
    pub cancel: bool,
}

impl Attempt {
    /// Grants a lease: the attempt starts in `Leased`.
    pub fn lease(new: NewAttempt) -> Attempt {
        Attempt {
            id: new.id,
            step: new.step,
            run: new.run,
            ticket: new.ticket,
            project: new.project,
            runner: new.runner,
            state: AttemptState::Leased(Leased {
                lease_expires: new.now.plus(new.lease_ttl),
                hard_deadline: new.now.plus(new.hard_timeout),
            }),
            no_progress_timeout: new.no_progress_timeout,
            account: new.account,
            profile: new.profile,
            role: new.role,
            brief: new.brief,
            kernel_version: new.kernel_version,
            leased_at: new.now,
            cost: Money::ZERO,
            tokens_in: 0,
            tokens_out: 0,
            cost_known: true,
            billed: false,
            before_restart: false,
            inputs_opened: Vec::new(),
            inputs_offered: Vec::new(),
            handed_back: false,
            refused: Vec::new(),
            findings: Vec::new(),
            log: None,
            result: None,
            cancel: false,
        }
    }

    pub fn is_live(&self) -> bool {
        match self.state {
            AttemptState::Leased(_) | AttemptState::Running(_) => true,
            AttemptState::Finished(_) => false,
        }
    }

    /// What the heartbeats have shown of a running attempt; nothing for any other.
    pub(crate) fn seen(&self) -> Markers {
        match self.state {
            AttemptState::Running(r) => r.markers,
            AttemptState::Leased(_) | AttemptState::Finished(_) => Markers::default(),
        }
    }

    pub fn outcome(&self) -> Option<&Outcome> {
        match &self.state {
            AttemptState::Finished(done) => Some(&done.outcome),
            AttemptState::Leased(_) | AttemptState::Running(_) => None,
        }
    }

    pub fn lease_expires(&self) -> Option<Time> {
        match self.state {
            AttemptState::Leased(l) => Some(l.lease_expires),
            AttemptState::Running(r) => Some(r.lease_expires),
            AttemptState::Finished(_) => None,
        }
    }

    pub fn hard_deadline(&self) -> Option<Time> {
        match self.state {
            AttemptState::Leased(l) => Some(l.hard_deadline),
            AttemptState::Running(r) => Some(r.hard_deadline),
            AttemptState::Finished(_) => None,
        }
    }

    /// When the attempt counts as stuck: only a running attempt has made progress to measure.
    pub(crate) fn no_progress_deadline(&self) -> Option<Time> {
        match self.state {
            AttemptState::Running(r) => Some(r.last_progress.plus(self.no_progress_timeout)),
            AttemptState::Leased(_) | AttemptState::Finished(_) => None,
        }
    }

    /// A heartbeat renews the lease. It is not progress (L30).
    pub(crate) fn renew_lease(&mut self, until: Time) -> Result<(), AttemptError> {
        match &mut self.state {
            AttemptState::Leased(l) => l.renew(until),
            AttemptState::Running(r) => r.renew(until),
            AttemptState::Finished(_) => return Err(AttemptError::AlreadyFinished),
        }
        Ok(())
    }

    /// The runner reports the attempt running: `Leased` becomes `Running`.
    pub fn start(&mut self, now: Time) -> Result<(), AttemptError> {
        match self.state {
            AttemptState::Leased(l) => {
                self.state = AttemptState::Running(Running {
                    started: now,
                    lease_expires: l.lease_expires,
                    hard_deadline: l.hard_deadline,
                    last_progress: now,
                    markers: Markers::default(),
                });
                Ok(())
            }
            AttemptState::Running(_) => Ok(()),
            AttemptState::Finished(_) => Err(AttemptError::AlreadyFinished),
        }
    }

    /// New markers from a heartbeat. Returns whether it was progress: only changed
    /// markers move `last_progress`.
    pub(crate) fn observe(&mut self, markers: Markers, now: Time) -> Result<bool, AttemptError> {
        match &mut self.state {
            AttemptState::Running(r) => {
                let seen = r.markers;
                let markers = Markers {
                    tokens_in: markers.tokens_in.max(seen.tokens_in),
                    tokens_out: markers.tokens_out.max(seen.tokens_out),
                    cost: markers.cost.max(seen.cost),
                    cost_known: markers.cost_known || seen.cost_known,
                    ..markers
                };
                // Only output and workspace changes are progress; spend alone is not.
                let changed = (markers.log_bytes, markers.workspace_changed)
                    != (seen.log_bytes, seen.workspace_changed);
                r.markers = markers;
                if changed {
                    r.last_progress = now;
                }
                Ok(changed)
            }
            AttemptState::Leased(_) => Err(AttemptError::NotLeased),
            AttemptState::Finished(_) => Err(AttemptError::AlreadyFinished),
        }
    }

    /// A report is progress too: it moves `last_progress` before the attempt ends.
    pub fn finish(&mut self, now: Time, outcome: Outcome) -> Result<(), AttemptError> {
        match self.state {
            AttemptState::Leased(_) | AttemptState::Running(_) => {
                self.state = AttemptState::Finished(Finished { at: now, outcome });
                Ok(())
            }
            AttemptState::Finished(_) => Err(AttemptError::AlreadyFinished),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt() -> Attempt {
        Attempt::lease(NewAttempt {
            id: AttemptId::new(1),
            step: StepId::new(1),
            run: RunId::new(1),
            ticket: None,
            project: ProjectId::parse("app").unwrap(),
            runner: RunnerId::parse("builtin").unwrap(),
            account: None,
            profile: None,
            role: None,
            brief: String::new(),
            kernel_version: "0.4.0".into(),
            now: Time::from_millis(1_000),
            lease_ttl: Span::from_secs(60),
            hard_timeout: Span::from_minutes(30),
            no_progress_timeout: Span::from_minutes(10),
        })
    }

    #[test]
    // enforces: L6
    fn inv3_only_work_outcomes_are_work_failures() {
        let all = [
            Outcome::Ok,
            Outcome::Work(WorkDetail::NoResult),
            Outcome::Environment(EnvDetail::Flaky),
            Outcome::Budget,
            Outcome::Conflict,
            Outcome::Blocked(BlockedDetail::Question),
        ];
        let counted: Vec<bool> = all.iter().map(Outcome::counts_as_work_failure).collect();
        assert_eq!(counted, vec![false, true, false, false, false, false]);
        assert!(EnvDetail::CredentialRejected.skips_backoff());
        assert!(!EnvDetail::RunnerLost.skips_backoff());
    }

    #[test]
    fn l30_a_lease_renewal_is_not_progress() {
        let mut a = attempt();
        a.start(Time::from_millis(2_000)).unwrap();
        let before = a.no_progress_deadline().unwrap();
        a.renew_lease(Time::from_millis(100_000)).unwrap();
        assert_eq!(a.no_progress_deadline(), Some(before));
        // The same markers again: still no progress.
        assert_eq!(
            a.observe(Markers::default(), Time::from_millis(50_000)),
            Ok(false)
        );
        assert_eq!(a.no_progress_deadline(), Some(before));
        // New log output is progress.
        let moved = Markers {
            log_bytes: 10,
            ..Markers::default()
        };
        assert_eq!(a.observe(moved, Time::from_millis(60_000)), Ok(true));
        assert_eq!(
            a.no_progress_deadline(),
            Some(Time::from_millis(60_000).plus(Span::from_minutes(10)))
        );
    }

    #[test]
    fn a_workspace_change_is_progress() {
        let mut a = attempt();
        a.start(Time::from_millis(2_000)).unwrap();
        let m = Markers {
            workspace_changed: Some(Time::from_millis(3_000)),
            ..Markers::default()
        };
        assert_eq!(a.observe(m, Time::from_millis(3_500)), Ok(true));
    }

    #[test]
    fn l30_spend_alone_is_not_progress() {
        let mut a = attempt();
        a.start(Time::from_millis(2_000)).unwrap();
        let m = Markers {
            tokens_out: 9,
            cost: Money::from_micros(5),
            cost_known: true,
            ..Markers::default()
        };
        // The figures are kept, and the no-progress timer runs on.
        assert_eq!(a.observe(m, Time::from_millis(3_500)), Ok(false));
        assert_eq!(a.seen(), m);
        let AttemptState::Running(r) = a.state else {
            panic!("running");
        };
        assert_eq!(r.last_progress, Time::from_millis(2_000));
    }

    #[test]
    fn a_leased_attempt_has_no_progress_to_measure() {
        let mut a = attempt();
        assert_eq!(a.no_progress_deadline(), None);
        assert_eq!(
            a.observe(Markers::default(), Time::EPOCH),
            Err(AttemptError::NotLeased)
        );
        assert_eq!(a.lease_expires(), Some(Time::from_millis(61_000)));
    }

    #[test]
    fn a_finished_attempt_cannot_be_touched() {
        let mut a = attempt();
        a.finish(Time::from_millis(5_000), Outcome::Ok).unwrap();
        assert!(!a.is_live());
        assert_eq!(a.lease_expires(), None);
        assert_eq!(
            a.renew_lease(Time::EPOCH),
            Err(AttemptError::AlreadyFinished)
        );
        assert_eq!(
            a.finish(Time::EPOCH, Outcome::Budget),
            Err(AttemptError::AlreadyFinished)
        );
        assert_eq!(a.start(Time::EPOCH), Err(AttemptError::AlreadyFinished));
        assert_eq!(a.outcome(), Some(&Outcome::Ok));
    }

    #[test]
    fn an_attempt_round_trips() {
        let mut a = attempt();
        a.start(Time::from_millis(2_000)).unwrap();
        a.finish(
            Time::from_millis(9_000),
            Outcome::Work(WorkDetail::GateFailed),
        )
        .unwrap();
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Attempt>(&json).unwrap(), a);
        assert_eq!(serde_json::to_string(&Outcome::Ok).unwrap(), "\"ok\"");
        assert_eq!(
            serde_json::to_string(&Outcome::Environment(EnvDetail::RunnerLost)).unwrap(),
            "{\"environment\":\"runner_lost\"}"
        );
    }
}
