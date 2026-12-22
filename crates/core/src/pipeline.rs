//! What follows a finished step: the decisions of the built-in `change` and `task` pipelines
//! (spec 04 sections 2 to 7 and 10). `advance` is the one function that decides, and it is
//! the same function for every executor: environment, budget and blocked outcomes are
//! handled by `apply::retry`; `ok`, `work` and `conflict` go to the pipeline's own decision.
//!
//! ```text
//! implement -> verify -> review -> merge queue -> merge   (rework loops back to implement)
//! ```
//!
//! The sub-modules each own one stage: `verify` (sorting a failed gate), `review` (the verdict
//! and the finding registry), `escalate` (the stop-loss ladder and the diagnosis), and `merge`
//! (the serial queue per project).

pub(crate) mod escalate;
pub(crate) mod merge;
mod review;
mod verify;

use crate::apply::retry;
use crate::apply::runs::{self, NewStep};
use crate::apply::tickets::{file_discovered, park_ticket};
use crate::command::{AgentEnd, AgentReport, MergeReport, Report};
use crate::model::attempt::{Outcome, WorkDetail};
use crate::model::event::{Actor, EventKind};
use crate::model::gate::Change;
use crate::model::run::{RunState, Step, StepSpec, StepState};
use crate::model::ticket::{TicketKind, TicketState};
use crate::model::wait::WaitSubject;
use crate::output::{AgentOutput, Finding, FindingKind};
use crate::state::State;
use crate::time::Time;
use crate::types::{
    AttemptId, BlobHash, CommitSha, GateStage, Profile, Role, RunId, StepId, TicketId,
};
use crate::verify_plan::VerifyFacts;
use serde_json::json;

/// What a finished step brought with it: the attempt that ended it and the runner's report.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub attempt: Option<AttemptId>,
    pub report: Option<Report>,
}

impl Facts {
    /// A step that ended with no attempt behind it (an approval, a publish).
    pub fn none() -> Facts {
        Facts::default()
    }
    pub fn of(attempt: AttemptId, report: Option<Report>) -> Facts {
        Facts {
            attempt: Some(attempt),
            report,
        }
    }
    pub fn agent(&self) -> Option<&AgentReport> {
        match &self.report {
            Some(Report::Agent(agent)) => Some(agent),
            Some(_) | None => None,
        }
    }
    /// What a `verify` step or a merge candidate saw.
    pub(crate) fn verification(&self) -> Option<&VerifyFacts> {
        match &self.report {
            Some(Report::Verify(facts)) => Some(facts),
            Some(Report::MergeCandidate(MergeReport::Candidate { facts, .. })) => Some(facts),
            Some(Report::MergeCandidate(MergeReport::Conflict))
            | Some(Report::Agent(_))
            | Some(Report::Command { .. })
            | Some(Report::Infra(_))
            | Some(Report::Probe(_))
            | None => None,
        }
    }
}

pub(crate) use escalate::still_split;

/// The stages a change's `verify` step runs.
pub(crate) const VERIFY_STAGES: [GateStage; 2] = [GateStage::Fast, GateStage::Full];

/// Decides what follows a step that ended with `outcome`.
pub fn advance(state: &mut State, step: &StepId, outcome: &Outcome, facts: &Facts, now: Time) {
    file_discovered_work(state, step, facts, now);
    keep_summary(state, step, facts);
    match outcome {
        Outcome::Environment(detail) => {
            verify::sort_environment(state, step, *detail, facts, now);
            retry::environment(state, step, *detail, facts, now);
            // A base just found broken makes the head of a queue step aside.
            merge::pump_all(state, now);
        }
        Outcome::Budget => retry::budget_limit(state, step, facts, now),
        Outcome::Blocked(detail) => retry::blocked(state, step, *detail, facts, now),
        Outcome::Ok | Outcome::Work(_) | Outcome::Conflict => {
            decide(state, step, outcome, facts, now)
        }
    }
}

/// The step keeps what its agent said it did.
fn keep_summary(state: &mut State, step: &StepId, facts: &Facts) {
    let said = match facts.agent().and_then(|a| a.result.as_ref()) {
        Some(AgentOutput::Implement(o)) => &o.summary,
        Some(AgentOutput::Perform(o)) => &o.summary,
        Some(_) | None => return,
    };
    let said: String = said.chars().take(SUMMARY_KEPT).collect();
    if let Some(step) = state.step_mut(step) {
        step.summary = said;
    }
}

const SUMMARY_KEPT: usize = 2000;

/// The tick's share of the pipeline: split parents settle, and every merge queue has a
/// candidate being built for its head. Both are safe to repeat.
pub fn tick(state: &mut State, now: Time) {
    escalate::settle_parents(state, now);
    clear_stale_base_broken(state, now);
    merge::pump_all(state, now);
}

/// A project is marked `base_broken` for as long as its repair ticket is open. A repair that
/// is gone or closed without clearing the mark (it was cancelled, or the mark was set for a
/// ticket that closed meanwhile) must not hold the project's change work for ever (L3).
fn clear_stale_base_broken(state: &mut State, now: Time) {
    let stale: Vec<_> = state
        .projects()
        .values()
        .filter_map(|p| p.base_broken.as_ref().map(|t| (p.id.clone(), t.clone())))
        .filter(|(_, fix)| state.ticket(fix).is_none_or(|t| t.state.is_closed()))
        .collect();
    for (project, fix) in stale {
        if let Some(p) = state.project_mut(&project) {
            p.base_broken = None;
        }
        state.emit(
            &format!("project/{project}"),
            EventKind::ProjectBaseRestored,
            json!({ "by": fix.to_string() }),
            Actor::Kernel,
            now,
        );
    }
}

/// Work an agent found is filed whatever happened to its step (spec 04 section 10).
fn file_discovered_work(state: &mut State, step: &StepId, facts: &Facts, now: Time) {
    let ticket = ticket_of(state, step);
    let found = match facts.agent().and_then(|a| a.result.as_ref()) {
        Some(AgentOutput::Implement(o)) => o.discovered.clone(),
        Some(AgentOutput::Perform(o)) => o.discovered.clone(),
        Some(_) | None => Vec::new(),
    };
    if let Some(ticket) = ticket {
        file_discovered(state, &ticket, &found, now);
    }
}

fn ticket_of(state: &State, step: &StepId) -> Option<TicketId> {
    state.step(step).and_then(|s| state.run_ticket(&s.run))
}

/// The first step of a built-in pipeline: `implement` for a change, `perform` for a task.
pub(crate) fn first_step(task: bool, profile: Profile) -> Option<NewStep> {
    let role = if task { Role::Perform } else { Role::Implement };
    NewStep::new(
        if task { "perform" } else { "implement" },
        agent_spec(role, None, false),
        profile,
    )
}

fn agent_spec(role: Role, rework: Option<BlobHash>, conflict_resolution: bool) -> StepSpec {
    StepSpec::Agent {
        role,
        rework,
        conflict_resolution,
        brief: None,
    }
}

/// The step's name in a run's history.
fn name_of(spec: &StepSpec) -> &'static str {
    match spec {
        StepSpec::Agent { role, .. } => match role {
            Role::Implement => "implement",
            Role::Diagnose => "diagnose",
            Role::Perform => "perform",
            Role::Review => "review",
            Role::Intake | Role::Onboard => "agent",
        },
        StepSpec::Command { .. } => "command",
        StepSpec::Gates { .. } => "verify",
        StepSpec::Review => "review",
        StepSpec::Merge => "merge",
        StepSpec::Approval { .. } => "approve",
        StepSpec::Publish { .. } => "publish",
        StepSpec::Probe { .. } => "probe",
    }
}

/// Adds a step to a ticket's run. `needs` is the step it follows; a retry of a failed step
/// needs nothing.
fn append(
    state: &mut State,
    run: &RunId,
    spec: StepSpec,
    profile: Profile,
    needs: Vec<StepId>,
    now: Time,
) -> Option<StepId> {
    let mut new = NewStep::new(name_of(&spec), spec, profile)?;
    new.needs = needs;
    runs::append_step(state, run, new, now)
}

/// The profile the ticket's work runs at now: the plan's, or the one it was filed with.
fn current_profile(state: &State, ticket: &TicketId) -> Profile {
    state
        .ticket(ticket)
        .map_or(Profile::Standard, |t| t.plan_profile.unwrap_or(t.profile))
}

fn succeed_step(state: &mut State, step: &StepId) {
    if let Some(s) = state.step_mut(step) {
        s.state = StepState::Succeeded;
        s.env_failures_in_row = 0;
    }
}

fn fail_step(state: &mut State, step: &StepId) {
    if let Some(s) = state.step_mut(step) {
        s.state = StepState::Failed;
    }
}

fn decide(state: &mut State, step_id: &StepId, outcome: &Outcome, facts: &Facts, now: Time) {
    let Some(step) = state.step(step_id).cloned() else {
        return;
    };
    let Some(ticket) = ticket_of(state, step_id) else {
        if !crate::apply::decide_without_ticket(state, &step, outcome, facts, now) {
            generic(state, &step, outcome, facts, now);
        }
        return;
    };
    match outcome {
        Outcome::Ok => succeeded(state, &step, &ticket, facts, now),
        Outcome::Work(detail) => failed(state, &step, &ticket, *detail, facts, now),
        Outcome::Conflict => merge::conflict(state, &step, &ticket, now),
        // Handled before the decision: `advance` sends these to `apply::retry`.
        Outcome::Environment(_) | Outcome::Budget | Outcome::Blocked(_) => {}
    }
}

/// A step of a project pipeline, which has no ticket: it succeeds to the next, and a work
/// failure retries until the cap, then fails the step and ends the run.
fn generic(state: &mut State, step: &Step, outcome: &Outcome, facts: &Facts, now: Time) {
    match outcome {
        Outcome::Ok => {
            if let Some(Report::Command { outputs, .. }) = &facts.report {
                for file in outputs {
                    runs::record_artifact(state, step, &file.name, &file.blob, now);
                }
            }
            succeed_step(state, &step.id);
            runs::refresh_ready(state, &step.run);
            runs::settle_run(state, &step.run, now);
        }
        Outcome::Work(_) => {
            let failures = step
                .attempts
                .iter()
                .filter_map(|a| state.attempt(a))
                .filter(|a| a.outcome().is_some_and(Outcome::counts_as_work_failure))
                .count();
            if failures >= state.policy().escalation.park_at as usize {
                fail_step(state, &step.id);
                runs::skip_dependents(state, &step.run);
                runs::settle_run(state, &step.run, now);
            }
        }
        Outcome::Conflict | Outcome::Environment(_) | Outcome::Budget | Outcome::Blocked(_) => {}
    }
}

fn succeeded(state: &mut State, step: &Step, ticket: &TicketId, facts: &Facts, now: Time) {
    match &step.spec {
        StepSpec::Agent {
            role: Role::Implement,
            ..
        } => implement_done(state, step, ticket, facts, now),
        StepSpec::Agent {
            role: Role::Diagnose,
            ..
        } => escalate::diagnosis_done(state, step, ticket, facts, now),
        StepSpec::Agent {
            role: Role::Perform,
            ..
        } => perform_done(state, step, ticket, facts, now),
        StepSpec::Gates { .. } => verify::passed(state, step, ticket, facts, now),
        StepSpec::Review if is_task(state, ticket) => {
            review::task_passed(state, step, ticket, facts, now)
        }
        StepSpec::Review => review::passed(state, step, ticket, facts, now),
        StepSpec::Merge => merge::candidate_ok(state, step, ticket, facts, now),
        StepSpec::Approval { .. } => merge::approved(state, step, ticket, now),
        StepSpec::Publish { .. } => {
            succeed_step(state, &step.id);
            close_done(state, ticket, None, now);
        }
        StepSpec::Agent {
            role: Role::Intake | Role::Onboard | Role::Review,
            ..
        }
        | StepSpec::Command { .. }
        | StepSpec::Probe { .. } => succeed_step(state, &step.id),
    }
}

fn failed(
    state: &mut State,
    step: &Step,
    ticket: &TicketId,
    _detail: WorkDetail,
    facts: &Facts,
    now: Time,
) {
    if let Some(agent) = facts.agent().filter(|a| a.end == AgentEnd::LeakedSecret) {
        // The work is gone with the workspace: it is built again, told what to leave out.
        let findings = agent.invalid.iter().map(|said| leaked(said)).collect();
        escalate::work_failed(
            state,
            step,
            ticket,
            Some(findings),
            escalate::Redo::Same,
            now,
        );
        return;
    }
    match &step.spec {
        StepSpec::Agent {
            role: Role::Diagnose,
            ..
        } => escalate::diagnosis_failed(
            state,
            step,
            ticket,
            vec!["the troubleshooter returned no usable result".to_string()],
            now,
        ),
        StepSpec::Gates { .. } | StepSpec::Merge => verify::failed(state, step, ticket, facts, now),
        StepSpec::Review if is_task(state, ticket) => {
            review::task_failed(state, step, ticket, facts, now)
        }
        StepSpec::Review => review::failed(state, step, ticket, facts, now),
        StepSpec::Agent { .. }
        | StepSpec::Command { .. }
        | StepSpec::Approval { .. }
        | StepSpec::Publish { .. }
        | StepSpec::Probe { .. } => {
            escalate::work_failed(state, step, ticket, None, escalate::Redo::Same, now)
        }
    }
}

/// The finding for one place a credential was found in.
fn leaked(said: &str) -> Finding {
    Finding {
        kind: FindingKind::Defect,
        blocking: true,
        file: None,
        line: None,
        claim: said.to_string(),
        evidence: "Never write a key into a file, a file name or a commit message.".to_string(),
        class: None,
    }
}

/// The builder is done: its commit becomes the ticket's head, and `verify` decides.
fn implement_done(state: &mut State, step: &Step, ticket: &TicketId, facts: &Facts, now: Time) {
    succeed_step(state, &step.id);
    record_head(state, ticket, facts, now);
    if let Some(t) = state.ticket_mut(ticket) {
        t.rework.clear();
    }
    let profile = current_profile(state, ticket);
    append(
        state,
        &step.run,
        StepSpec::Gates {
            stages: VERIFY_STAGES.to_vec(),
            with_criteria: true,
        },
        profile,
        vec![step.id],
        now,
    );
}

/// A new head is not verified, and has had no candidate built. The first one opens the
/// change request.
fn record_head(state: &mut State, ticket: &TicketId, facts: &Facts, now: Time) {
    let Some(head) = facts.agent().and_then(|a| a.head.clone()) else {
        return;
    };
    let Some(project) = state.ticket(ticket).map(|t| t.project.clone()) else {
        return;
    };
    let first = state.change(ticket).is_none();
    let branch = format!("t/{ticket}");
    state.put_change(
        ticket.clone(),
        Change {
            ticket: ticket.clone(),
            branch: branch.clone(),
            head: head.sha.clone(),
            tree: head.tree,
            patch_id: head.patch_id,
            base: head.base,
            verified: false,
            candidate: None,
            behind: false,
        },
    );
    if first {
        let title = state.ticket(ticket).map(|t| t.title.clone());
        state.queue_effect(
            crate::model::effect::EffectKind::ForgeOpenChange {
                project,
                ticket: ticket.clone(),
                branch,
                head: head.sha,
                title: title.unwrap_or_default(),
            },
            now,
        );
    }
}

fn is_task(state: &State, ticket: &TicketId) -> bool {
    matches!(
        state.ticket(ticket).map(|t| &t.kind),
        Some(TicketKind::Task { .. })
    )
}

/// The worker finished: the files its result names are kept as the run's artifacts, then a
/// reviewer reads them when the task asked for one, and `publish` ends the run.
fn perform_done(state: &mut State, step: &Step, ticket: &TicketId, facts: &Facts, now: Time) {
    succeed_step(state, &step.id);
    let named: Vec<String> = match facts.agent().and_then(|a| a.result.as_ref()) {
        Some(AgentOutput::Perform(o)) => o.artifacts.clone(),
        Some(_) | None => Vec::new(),
    };
    for file in facts
        .agent()
        .map(|a| a.files.as_slice())
        .unwrap_or_default()
    {
        if named.contains(&file.name) {
            runs::record_artifact(state, step, &file.name, &file.blob, now);
        }
    }
    let review = matches!(
        state.ticket(ticket).map(|t| &t.kind),
        Some(TicketKind::Task { review: true, .. })
    );
    let profile = current_profile(state, ticket);
    let spec = if review {
        StepSpec::Review
    } else {
        StepSpec::Publish { outputs: named }
    };
    append(state, &step.run, spec, profile, vec![step.id], now);
}

/// Runs a kernel-side `publish` step: the named outputs must exist as artifacts of the run;
/// they are then the ticket's artifacts. A name nobody produced fails the step.
pub(crate) fn publish(state: &mut State, step_id: &StepId, now: Time) {
    let Some(step) = state.step(step_id).cloned() else {
        return;
    };
    let ticket = ticket_of(state, step_id);
    let StepSpec::Publish { outputs } = &step.spec else {
        return;
    };
    let missing: Vec<&String> = outputs
        .iter()
        .filter(|name| state.run_artifact(&step.run, name).is_none())
        .collect();
    if !missing.is_empty() || outputs.is_empty() {
        fail_step(state, step_id);
        match ticket {
            Some(ticket) => {
                let why = format!("nothing was produced under the name(s) {missing:?}");
                park_ticket(state, &ticket, &why, Vec::new(), now);
            }
            None => {
                runs::skip_dependents(state, &step.run);
                runs::settle_run(state, &step.run, now);
            }
        }
        return;
    }
    if let Some(t) = ticket.as_ref().and_then(|t| state.ticket_mut(t)) {
        t.artifacts.extend(outputs.iter().cloned());
    }
    state.emit(
        &format!("run/{}", step.run),
        EventKind::ArtifactPublished,
        json!({ "names": outputs }),
        Actor::Kernel,
        now,
    );
    match ticket {
        Some(ticket) => succeeded(state, &step, &ticket, &Facts::none(), now),
        None => generic(state, &step, &Outcome::Ok, &Facts::none(), now),
    }
}

/// A ticket is done: its commit is recorded, its run ends, and what waited for it is released.
pub(crate) fn close_done(
    state: &mut State,
    ticket: &TicketId,
    commit: Option<CommitSha>,
    now: Time,
) {
    let run = state.ticket(ticket).and_then(|t| t.run);
    if let Some(t) = state.ticket_mut(ticket) {
        t.state = TicketState::Done;
        t.closed = Some(now);
        t.merged_commit = commit.or_else(|| t.merged_commit.take());
        t.run = None;
    }
    state.clear_waits(&WaitSubject::Ticket(ticket.clone()));
    if let Some(run) = run.filter(|r| state.run(r).is_some_and(|r| !r.state.is_terminal())) {
        runs::set_run_terminal(state, &run, RunState::Succeeded, now);
    }
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::TicketDone,
        json!({}),
        Actor::Kernel,
        now,
    );
    ticket_closed(state, ticket, true, now);
}

/// What closing a ticket releases (spec 04 sections 4 and 7): a quarantined test is
/// released with the ticket that was to fix it, a finding class joins the project's
/// "decided by a tool" list when its check ticket is done, and a repaired base is restored.
pub(crate) fn ticket_closed(state: &mut State, id: &TicketId, done: bool, now: Time) {
    let flakes: Vec<_> = state
        .flakes()
        .iter()
        .filter(|f| f.ticket.as_ref() == Some(id))
        .map(|f| (f.project.clone(), f.test.clone()))
        .collect();
    for (project, test) in flakes {
        // A later return of the test is counted afresh and filed again.
        let entry = state.flake_entry(&project, &test);
        entry.quarantined = false;
        entry.ticket = None;
        entry.sightings.clear();
    }
    if done {
        let classes: Vec<_> = state
            .finding_classes()
            .iter()
            .filter(|c| c.ticket.as_ref() == Some(id) && !c.decided_by_tool)
            .cloned()
            .collect();
        for mut class in classes {
            class.decided_by_tool = true;
            state.put_finding_class(class);
        }
    }
    let project = state.ticket(id).map(|t| t.project.clone());
    if let Some(project) = project
        && state
            .project(&project)
            .is_some_and(|p| p.base_broken.as_ref() == Some(id))
    {
        if let Some(p) = state.project_mut(&project) {
            p.base_broken = None;
        }
        state.emit(
            &format!("project/{project}"),
            EventKind::ProjectBaseRestored,
            json!({ "by": id.to_string() }),
            Actor::Kernel,
            now,
        );
        merge::pump_all(state, now);
    }
}
