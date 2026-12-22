//! The whole state of the work engine: one value, changed only by `apply` (ADR 0001).
//! Fields are private so that every change goes through a method that records which
//! entity it touched; the store persists exactly that set (`take_changes`).

use crate::command::ProbeSubject;
use crate::model::account::{Account, SpendRow, Usage};
use crate::model::attempt::{Attempt, Outcome, OutcomeClass};
use crate::model::credential::{Credential, CredentialCheck, TermsAccepted};
use crate::model::draft::{Draft, Onboarding};
use crate::model::effect::{Effect, EffectKind};
use crate::model::event::{Actor, Event, EventKind};
use crate::model::gate::{Change, GateKey, GateResult, Verdict};
use crate::model::infra::{Artifact, Incident, IncidentKind, Project, Runner};
use crate::model::registry::{EvalCase, FindingClass, Flake};
use crate::model::run::{Run, Step};
use crate::model::service::{Schedule, Service};
use crate::model::ticket::{Ticket, TicketKind, TicketState};
use crate::model::wait::{OnTimeout, Wait, WaitSubject};
use crate::policy::Policy;
use crate::time::Time;
use crate::types::{
    AccountId, ArtifactId, AttemptId, DraftId, EffectId, Fingerprint, IncidentId, PatchId,
    ProjectId, RunId, RunnerId, ScheduleId, ServiceId, StepId, TestName, TicketId, TreeHash,
    WaitId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod entity;
mod signin;
pub use entity::{Entity, MetaBody};

/// One stored thing, named, so the store can upsert it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EntityRef {
    /// The engine's own small facts: counters, pause flag, tick, holds.
    Meta,
    Project(ProjectId),
    Ticket(TicketId),
    Run(RunId),
    Step(StepId),
    Attempt(AttemptId),
    Runner(RunnerId),
    Account(AccountId),
    Credential(String),
    /// `option@digest`.
    Terms(String),
    Check(ProbeSubject),
    Wait(WaitId),
    Incident(IncidentId),
    Effect(EffectId),
    Service(ServiceId),
    Schedule(ScheduleId),
    Artifact(ArtifactId),
    GateResult(GateKey),
    Verdict(TreeHash, PatchId, TicketId),
    Flake(ProjectId, TestName),
    FindingClass(ProjectId, Fingerprint),
    EvalCase(TicketId, Time),
    Spend(AttemptId),
    Change(TicketId),
    Draft(DraftId),
    Onboarding(ProjectId),
}

/// What one or more commands changed, for the store.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub touched: Vec<EntityRef>,
    pub events: Vec<Event>,
    pub removed: Vec<EntityRef>,
}

/// Bookkeeping that is not part of the state's meaning: two states are equal whatever
/// this holds, and it is never serialised.
#[derive(Clone, Debug, Default)]
struct Ignored<T>(T);

impl<T> PartialEq for Ignored<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, Default)]
struct Tracker {
    touched: BTreeSet<EntityRef>,
    removed: BTreeSet<EntityRef>,
    events: Vec<Event>,
}

impl Tracker {
    fn touch(&mut self, entity: EntityRef) {
        self.removed.remove(&entity);
        self.touched.insert(entity);
    }
    fn remove(&mut self, entity: EntityRef) {
        self.touched.remove(&entity);
        self.removed.insert(entity);
    }
}

/// A change of a ticket's `work_failures`, kept so invariant 3 can be checked on a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkFailureChange {
    pub ticket: TicketId,
    pub from: u32,
    pub to: u32,
    /// The outcome class that caused it; `None` for a reset by a diagnosis or a person.
    pub because: Option<OutcomeClass>,
}

const LEDGER_LIMIT: usize = 4096;

/// Why a ready step was not dispatched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldReason {
    Paused,
    /// The runtime account is at its reserve, rejected our credential, or hit its limit.
    Budget(AccountId),
    /// A sign-in that is refused, or not yet looked at today.
    SignIn(ProbeSubject),
    SelfWorkShare,
    GlobalLimit,
    ProjectLimit,
    /// The account's sign-in takes only so many steps at a time.
    AccountBusy(AccountId),
    BaseBroken,
    NoRunner,
    /// The step's account needs a credential and no connected runner with the labels holds any.
    NoRunnerWithCredential,
    /// A matching runner exists and has no free capacity.
    NoCapacity,
    /// Path hints overlap running work in the same project; held once.
    PathOverlap,
    /// A backoff or incident wait set `not_before`.
    NotBefore,
    /// Test hook: a hold with no reason that ends.
    Injected,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub reason: HoldReason,
    /// When it ends, or the deadline of the event it waits on.
    pub until: Option<Time>,
}

impl Hold {
    /// A hold is bounded when it names an end in the future, or is the person's own pause.
    pub(crate) fn is_bounded(&self, now: Time) -> bool {
        match (&self.reason, self.until) {
            (HoldReason::Paused, _) => true,
            (HoldReason::Injected, _) => false,
            (_, Some(until)) => until > now,
            (_, None) => false,
        }
    }
}

/// Counters for the ids the kernel makes, so a replay makes the same ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    run: u64,
    step: u64,
    attempt: u64,
    effect: u64,
    wait: u64,
    incident: u64,
    artifact: u64,
    check: u64,
    draft: u64,
}

macro_rules! take_id {
    ($name:ident, $field:ident, $id:ty) => {
        pub fn $name(&mut self) -> $id {
            self.$field = self.$field.saturating_add(1);
            <$id>::new(self.$field)
        }
    };
}

impl Counters {
    take_id!(take_run, run, RunId);
    take_id!(take_step, step, StepId);
    take_id!(take_attempt, attempt, AttemptId);
    take_id!(take_effect, effect, EffectId);
    take_id!(take_wait, wait, WaitId);
    take_id!(take_incident, incident, IncidentId);
    take_id!(take_artifact, artifact, ArtifactId);

    pub(crate) fn take_check(&mut self) -> u64 {
        self.check = self.check.saturating_add(1);
        self.check
    }
    take_id!(take_draft, draft, DraftId);
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub paused: bool,
    /// Ticks run so far.
    pub tick: u64,
    /// The latest time any command carried.
    pub clock: Time,
    /// Consecutive ticks in which a dispatchable item stayed undispatched and nothing else was
    /// dispatched either.
    pub stall_streak: u32,
    pub holds: BTreeMap<StepId, Hold>,
    pub counters: Counters,
    /// The tick at which each cancelled ticket was cancelled (invariant 9).
    pub cancelled_at: BTreeMap<TicketId, u64>,
    /// The workspaces a runner was asked to make, until one is removed (spec 03 section 6).
    pub workspaces: BTreeMap<TicketId, Workspace>,
    /// Why the last install of a program failed, by program name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub program_failures: BTreeMap<String, String>,
}

/// What the kernel knows of a ticket's workspace on a runner.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    /// When nothing wanted it any more; the grace period counts from here.
    pub unwanted_since: Option<Time>,
    /// A removal effect is out and has not answered.
    pub removal_queued: bool,
    /// A removal failed: do not ask again before this.
    pub retry_at: Option<Time>,
}

/// Everything the work engine knows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    policy: Policy,
    meta: Meta,
    projects: BTreeMap<ProjectId, Project>,
    tickets: BTreeMap<TicketId, Ticket>,
    runs: BTreeMap<RunId, Run>,
    steps: BTreeMap<StepId, Step>,
    attempts: BTreeMap<AttemptId, Attempt>,
    runners: BTreeMap<RunnerId, Runner>,
    accounts: BTreeMap<AccountId, Account>,
    credentials: BTreeMap<String, Credential>,
    terms: BTreeMap<String, TermsAccepted>,
    checks: BTreeMap<ProbeSubject, CredentialCheck>,
    waits: BTreeMap<WaitId, Wait>,
    incidents: BTreeMap<IncidentId, Incident>,
    effects: BTreeMap<EffectId, Effect>,
    services: BTreeMap<ServiceId, Service>,
    schedules: BTreeMap<ScheduleId, Schedule>,
    artifacts: BTreeMap<ArtifactId, Artifact>,
    changes: BTreeMap<TicketId, Change>,
    drafts: BTreeMap<DraftId, Draft>,
    onboardings: BTreeMap<ProjectId, Onboarding>,
    gate_results: Vec<GateResult>,
    verdicts: Vec<Verdict>,
    flakes: Vec<Flake>,
    finding_classes: Vec<FindingClass>,
    eval_cases: Vec<EvalCase>,
    spend: Vec<SpendRow>,
    #[serde(skip)]
    tracker: Ignored<Tracker>,
    #[serde(skip)]
    ledger: Ignored<Vec<WorkFailureChange>>,
    /// True while the ledger holds every change since the state was made (not after a load
    /// from the store, and not once the oldest entries were dropped).
    #[serde(skip)]
    ledger_complete: Ignored<bool>,
}

macro_rules! collection {
    ($field:ident, $get:ident, $all:ident, $get_mut:ident, $put:ident, $remove:ident,
     $key:ty, $val:ty, $entity:ident) => {
        pub fn $all(&self) -> &BTreeMap<$key, $val> {
            &self.$field
        }
        pub fn $get(&self, id: &$key) -> Option<&$val> {
            self.$field.get(id)
        }
        #[allow(dead_code)]
        pub(crate) fn $get_mut(&mut self, id: &$key) -> Option<&mut $val> {
            if self.$field.contains_key(id) {
                self.tracker.0.touch(EntityRef::$entity(id.clone()));
            }
            self.$field.get_mut(id)
        }
        #[allow(dead_code)]
        pub(crate) fn $put(&mut self, id: $key, value: $val) {
            self.tracker.0.touch(EntityRef::$entity(id.clone()));
            self.$field.insert(id, value);
        }
        #[allow(dead_code)]
        pub(crate) fn $remove(&mut self, id: &$key) -> Option<$val> {
            let gone = self.$field.remove(id);
            if gone.is_some() {
                self.tracker.0.remove(EntityRef::$entity(id.clone()));
            }
            gone
        }
    };
}

impl State {
    /// A new state. Its policy and counters are a row the store has never seen, so the first
    /// `take_changes` names them.
    pub fn new(policy: Policy) -> State {
        let mut state = State {
            policy,
            ledger_complete: Ignored(true),
            ..State::default()
        };
        state.tracker.0.touch(EntityRef::Meta);
        state
    }

    collection!(
        projects,
        project,
        projects,
        project_mut,
        put_project,
        remove_project,
        ProjectId,
        Project,
        Project
    );
    collection!(
        tickets,
        ticket,
        tickets,
        ticket_mut,
        put_ticket,
        remove_ticket,
        TicketId,
        Ticket,
        Ticket
    );
    collection!(
        runs, run, runs, run_mut, put_run, remove_run, RunId, Run, Run
    );
    collection!(
        steps,
        step,
        steps,
        step_mut,
        put_step,
        remove_step,
        StepId,
        Step,
        Step
    );
    collection!(
        attempts,
        attempt,
        attempts,
        attempt_mut,
        put_attempt,
        remove_attempt,
        AttemptId,
        Attempt,
        Attempt
    );
    collection!(
        runners,
        runner,
        runners,
        runner_mut,
        put_runner,
        remove_runner,
        RunnerId,
        Runner,
        Runner
    );
    collection!(
        accounts,
        account,
        accounts,
        account_mut,
        put_account,
        remove_account,
        AccountId,
        Account,
        Account
    );
    collection!(
        credentials,
        credential,
        credentials,
        credential_mut,
        put_credential,
        remove_credential,
        String,
        Credential,
        Credential
    );
    collection!(
        checks,
        check,
        checks,
        check_mut,
        put_check,
        remove_check,
        ProbeSubject,
        CredentialCheck,
        Check
    );
    /// Accepted terms, by `option@digest`.
    pub fn terms(&self) -> &BTreeMap<String, TermsAccepted> {
        &self.terms
    }
    pub(crate) fn put_terms(&mut self, key: String, value: TermsAccepted) {
        self.tracker.0.touch(EntityRef::Terms(key.clone()));
        self.terms.insert(key, value);
    }
    collection!(
        waits,
        wait,
        waits,
        wait_mut,
        put_wait,
        remove_wait,
        WaitId,
        Wait,
        Wait
    );
    collection!(
        incidents,
        incident,
        incidents,
        incident_mut,
        put_incident,
        remove_incident,
        IncidentId,
        Incident,
        Incident
    );
    collection!(
        effects,
        effect,
        effects,
        effect_mut,
        put_effect,
        remove_effect,
        EffectId,
        Effect,
        Effect
    );
    collection!(
        services,
        service,
        services,
        service_mut,
        put_service,
        remove_service,
        ServiceId,
        Service,
        Service
    );
    collection!(
        schedules,
        schedule,
        schedules,
        schedule_mut,
        put_schedule,
        remove_schedule,
        ScheduleId,
        Schedule,
        Schedule
    );
    collection!(
        artifacts,
        artifact,
        artifacts,
        artifact_mut,
        put_artifact,
        remove_artifact,
        ArtifactId,
        Artifact,
        Artifact
    );
    collection!(
        changes,
        change,
        change_all,
        change_mut,
        put_change,
        remove_change,
        TicketId,
        Change,
        Change
    );
    collection!(
        drafts,
        draft,
        drafts,
        draft_mut,
        put_draft,
        remove_draft,
        DraftId,
        Draft,
        Draft
    );
    collection!(
        onboardings,
        onboarding,
        onboardings,
        onboarding_mut,
        put_onboarding,
        remove_onboarding,
        ProjectId,
        Onboarding,
        Onboarding
    );

    pub fn policy(&self) -> &Policy {
        &self.policy
    }
    pub(crate) fn set_policy(&mut self, policy: Policy) {
        self.tracker.0.touch(EntityRef::Meta);
        self.policy = policy;
    }

    pub fn meta(&self) -> &Meta {
        &self.meta
    }
    pub(crate) fn meta_mut(&mut self) -> &mut Meta {
        self.tracker.0.touch(EntityRef::Meta);
        &mut self.meta
    }

    pub fn is_paused(&self) -> bool {
        self.meta.paused
    }
    pub fn clock(&self) -> Time {
        self.meta.clock
    }
    pub fn tick_number(&self) -> u64 {
        self.meta.tick
    }
    pub fn holds(&self) -> &BTreeMap<StepId, Hold> {
        &self.meta.holds
    }

    pub fn gate_results(&self) -> &[GateResult] {
        &self.gate_results
    }
    pub fn verdicts(&self) -> &[Verdict] {
        &self.verdicts
    }
    pub fn flakes(&self) -> &[Flake] {
        &self.flakes
    }
    pub(crate) fn finding_classes(&self) -> &[FindingClass] {
        &self.finding_classes
    }
    pub fn eval_cases(&self) -> &[EvalCase] {
        &self.eval_cases
    }
    pub fn spend(&self) -> &[SpendRow] {
        &self.spend
    }
    pub(crate) fn ledger(&self) -> &[WorkFailureChange] {
        &self.ledger.0
    }
    /// True when a ticket with no ledger entry is known never to have had a work failure.
    pub(crate) fn ledger_complete(&self) -> bool {
        self.ledger_complete.0
    }

    /// Stores a gate result, replacing one with the same key (L17).
    pub(crate) fn put_gate_result(&mut self, result: GateResult) {
        self.tracker
            .0
            .touch(EntityRef::GateResult(result.key.clone()));
        match self.gate_results.iter_mut().find(|r| r.key == result.key) {
            Some(slot) => *slot = result,
            None => self.gate_results.push(result),
        }
    }

    /// Stores a verdict, replacing one for the same tree and patch id.
    pub(crate) fn put_verdict(&mut self, verdict: Verdict) {
        self.tracker.0.touch(EntityRef::Verdict(
            verdict.tree.clone(),
            verdict.patch_id.clone(),
            verdict.ticket.clone(),
        ));
        let same = |v: &Verdict| {
            v.ticket == verdict.ticket && v.tree == verdict.tree && v.patch_id == verdict.patch_id
        };
        match self.verdicts.iter_mut().find(|v| same(v)) {
            Some(slot) => *slot = verdict,
            None => self.verdicts.push(verdict),
        }
    }

    /// The flake entry for a test, made when absent.
    pub(crate) fn flake_entry(&mut self, project: &ProjectId, test: &TestName) -> &mut Flake {
        self.tracker
            .0
            .touch(EntityRef::Flake(project.clone(), test.clone()));
        let at = self
            .flakes
            .iter()
            .position(|f| &f.project == project && &f.test == test);
        let index = match at {
            Some(index) => index,
            None => {
                self.flakes.push(Flake::new(project.clone(), test.clone()));
                self.flakes.len() - 1
            }
        };
        &mut self.flakes[index]
    }

    pub(crate) fn put_finding_class(&mut self, class: FindingClass) {
        self.tracker.0.touch(EntityRef::FindingClass(
            class.project.clone(),
            class.class.clone(),
        ));
        let same = |c: &FindingClass| c.project == class.project && c.class == class.class;
        match self.finding_classes.iter_mut().find(|c| same(c)) {
            Some(slot) => *slot = class,
            None => self.finding_classes.push(class),
        }
    }

    pub(crate) fn push_eval_case(&mut self, case: EvalCase) {
        self.tracker
            .0
            .touch(EntityRef::EvalCase(case.ticket.clone(), case.at));
        self.eval_cases.push(case);
    }

    pub(crate) fn push_spend(&mut self, row: SpendRow) {
        self.tracker.0.touch(EntityRef::Spend(row.attempt));
        self.spend.push(row);
    }

    /// The row of an attempt, to be written again with what is now known. None once pruned.
    pub(crate) fn spend_mut(&mut self, attempt: &AttemptId) -> Option<&mut SpendRow> {
        let row = self
            .spend
            .iter_mut()
            .rev()
            .find(|r| r.attempt == *attempt)?;
        self.tracker.0.touch(EntityRef::Spend(*attempt));
        Some(row)
    }

    /// Removes rows of the kept-in-order collections and records each as removed, for the
    /// store to delete.
    pub(crate) fn prune_rows(&mut self, rows: &[EntityRef]) {
        for row in rows {
            self.forget(row);
            self.tracker.0.remove(row.clone());
        }
    }

    // ------------------------------------------------------------ audit events

    /// Appends one audit event to this command's changes.
    pub(crate) fn emit(
        &mut self,
        stream: &str,
        kind: EventKind,
        payload: serde_json::Value,
        actor: Actor,
        at: Time,
    ) {
        self.tracker
            .0
            .events
            .push(Event::new(stream, kind, payload, actor, at));
    }

    /// What changed since the last call: for the store to persist in one transaction.
    pub fn take_changes(&mut self) -> Changes {
        let tracker = std::mem::take(&mut self.tracker.0);
        Changes {
            touched: tracker.touched.into_iter().collect(),
            events: tracker.events,
            removed: tracker.removed.into_iter().collect(),
        }
    }

    // ------------------------------------------------------ ids and bookkeeping

    /// Moves the clock forward to the time of the command being applied. The clock is
    /// not persisted on its own (it is only ever the latest command time), so this does not
    /// mark anything touched: a refused command must change nothing.
    pub(crate) fn set_clock(&mut self, now: Time) -> Time {
        let before = self.meta.clock;
        if now > before {
            self.meta.clock = now;
        }
        before
    }

    /// Puts the clock back where it was: the command that moved it was refused.
    pub(crate) fn set_clock_back(&mut self, before: Time) {
        self.meta.clock = before;
    }

    /// The usage record of an account, made on first use.
    pub(crate) fn usage_mut(&mut self, id: &AccountId) -> &mut Usage {
        self.tracker.0.touch(EntityRef::Account(id.clone()));
        let account = self.accounts.entry(id.clone()).or_insert_with(|| Account {
            id: id.clone(),
            usage: Usage::unknown(),
        });
        &mut account.usage
    }

    /// Records a wait. The only way to make one is with a deadline and a timeout action.
    pub(crate) fn add_wait(
        &mut self,
        subject: WaitSubject,
        reason: &str,
        deadline: Time,
        on_timeout: OnTimeout,
    ) -> WaitId {
        let id = self.meta_mut().counters.take_wait();
        self.put_wait(
            id,
            Wait::new(id, subject, reason.to_string(), deadline, on_timeout),
        );
        id
    }

    /// Removes every wait about `subject`.
    pub(crate) fn clear_waits(&mut self, subject: &WaitSubject) {
        let ids: Vec<WaitId> = self
            .waits
            .values()
            .filter(|w| w.subject() == subject)
            .map(Wait::id)
            .collect();
        for id in ids {
            self.remove_wait(&id);
        }
    }

    pub(crate) fn wait_for(&self, subject: &WaitSubject) -> Option<&Wait> {
        self.waits.values().find(|w| w.subject() == subject)
    }

    /// Queues an effect in the outbox; it is executed at least once by the engine.
    pub(crate) fn queue_effect(&mut self, kind: EffectKind, now: Time) -> EffectId {
        let id = self.meta_mut().counters.take_effect();
        self.emit(
            &format!("effect/{id}"),
            EventKind::EffectQueued,
            serde_json::json!({}),
            Actor::Kernel,
            now,
        );
        self.put_effect(id, Effect::pending(id, kind, now));
        id
    }

    /// Opens an incident, or bumps the one with the same fingerprint.
    pub(crate) fn open_incident(
        &mut self,
        kind: IncidentKind,
        fingerprint: &str,
        summary: &str,
        subjects: Vec<String>,
        now: Time,
    ) -> IncidentId {
        let existing = self
            .incidents
            .values()
            .find(|i| i.fingerprint == fingerprint)
            .map(|i| i.id);
        if let Some(id) = existing {
            if let Some(incident) = self.incident_mut(&id) {
                incident.seen_again(now);
                incident.subjects = subjects;
            }
            return id;
        }
        let id = self.meta_mut().counters.take_incident();
        self.emit(
            &format!("incident/{id}"),
            EventKind::IncidentOpened,
            serde_json::json!({ "summary": summary }),
            Actor::Kernel,
            now,
        );
        self.put_incident(
            id,
            Incident::open(id, kind, fingerprint, summary, subjects, now),
        );
        id
    }

    // ------------------------------------------------------------ work failures

    /// Counts an outcome against a ticket. The only caller of `Ticket::record_outcome`:
    /// every change is written to the ledger invariant 3 reads.
    pub(crate) fn count_outcome(&mut self, ticket: &TicketId, outcome: &Outcome) {
        let Some(t) = self.ticket_mut(ticket) else {
            return;
        };
        let from = t.work_failures();
        if t.record_outcome(outcome) {
            let to = t.work_failures();
            self.log_failure_change(ticket, from, to, Some(outcome.class()));
        }
    }

    /// A diagnosis found the environment at fault, or a person restarted the ticket.
    pub(crate) fn reset_failures(&mut self, ticket: &TicketId) {
        let Some(t) = self.ticket_mut(ticket) else {
            return;
        };
        let from = t.work_failures();
        t.reset_work_failures();
        if from != 0 {
            self.log_failure_change(ticket, from, 0, None);
        }
    }

    fn log_failure_change(
        &mut self,
        ticket: &TicketId,
        from: u32,
        to: u32,
        because: Option<OutcomeClass>,
    ) {
        let ledger = &mut self.ledger.0;
        if ledger.len() >= LEDGER_LIMIT {
            ledger.remove(0);
            self.ledger_complete.0 = false;
        }
        ledger.push(WorkFailureChange {
            ticket: ticket.clone(),
            from,
            to,
            because,
        });
    }

    // -------------------------------------------------------- derived views

    /// Derived, never stored: a dependency is not done (a missing one counts as not done).
    pub(crate) fn is_blocked(&self, ticket: &Ticket) -> bool {
        ticket
            .deps
            .iter()
            .any(|dep| self.tickets.get(dep).map(|t| t.state) != Some(TicketState::Done))
    }

    /// Derived: open, not blocked, assigned to an agent.
    pub fn is_ready(&self, ticket: &Ticket) -> bool {
        ticket.state == TicketState::Open
            && !self.is_blocked(ticket)
            && ticket.assignee == crate::model::ticket::Assignee::Agent
            && matches!(ticket.kind, TicketKind::Change | TicketKind::Task { .. })
    }

    /// Derived: a question or todo, or a parked ticket.
    pub fn needs_human(&self, ticket: &TicketId) -> bool {
        self.tickets.get(ticket).is_some_and(Ticket::needs_human)
    }

    /// The live attempt of a step, if any (there is at most one: invariant 1).
    /// The ticket a run works for, when it works for one.
    pub(crate) fn run_ticket(&self, run: &RunId) -> Option<TicketId> {
        self.run(run).and_then(|r| r.ticket.clone())
    }

    /// The artifact a run's step produced under `name` (the latest one if it was made again).
    pub(crate) fn run_artifact(&self, run: &RunId, name: &str) -> Option<&Artifact> {
        self.artifacts
            .values()
            .filter(|a| a.run.as_ref() == Some(run) && a.name == name)
            .max_by_key(|a| a.id)
    }

    /// The project, unless the person stopped using it.
    pub fn active_project(&self, id: &ProjectId) -> Option<&Project> {
        self.project(id).filter(|p| !p.removed)
    }

    /// The artifacts of a run, one per name.
    pub(crate) fn run_artifacts(&self, run: &RunId) -> Vec<&Artifact> {
        let names: std::collections::BTreeSet<&str> = self
            .artifacts
            .values()
            .filter(|a| a.run.as_ref() == Some(run))
            .map(|a| a.name.as_str())
            .collect();
        names
            .into_iter()
            .filter_map(|name| self.run_artifact(run, name))
            .collect()
    }

    pub(crate) fn live_attempt_of(&self, step: &StepId) -> Option<&Attempt> {
        self.attempts
            .values()
            .find(|a| &a.step == step && a.is_live())
    }

    /// Capacity units in use on a runner: the weights of its live attempts.
    pub fn runner_load(&self, runner: &RunnerId) -> u32 {
        self.attempts
            .values()
            .filter(|a| &a.runner == runner && a.is_live())
            .filter_map(|a| self.steps.get(&a.step))
            .fold(0_u32, |sum, step| sum.saturating_add(step.weight))
    }
}
