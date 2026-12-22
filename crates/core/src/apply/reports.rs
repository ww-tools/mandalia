//! A runner's report: checked against what was assigned, sorted into one outcome class, and
//! handed to `finish_attempt`. A duplicate, late or wrong-runner report is refused with a
//! code and changes nothing (L5).
//!
//! Modelled, for the merge queue, in `models/merge_queue.rs` (ADR 0004).

use super::attempts::{finish_attempt, late_spend};
use super::drafts::commands_of;
use super::{Handled, refuse};
use crate::command::{
    AgentEnd, AgentReport, MergeReport, PROBE_COMMANDS, PROBE_LINES, ProbeAnswer, ProbeRow,
    Refusal, RefusalCode, Reply, Report,
};
use crate::model::attempt::{BlockedDetail, Outcome, WorkDetail};
use crate::model::run::{Step, StepSpec};
use crate::model::ticket::TicketKind;
use crate::output::{AgentClaim, AgentOutput, Criterion, DiagnoseOutput, IntakeOutput};
use crate::state::State;
use crate::time::Time;
use crate::types::{AttemptId, CommitSha, GateId, RunId, RunnerId, TestName};
use crate::verify_plan::{BaseUpdate, VerifyClass, VerifyFacts, classify};

/// The most different commands one draft may ask to be tried.
const DRAFT_COMMANDS: usize = 40;
/// The most commands that make a proposed project ready.
const SETUP_COMMANDS: usize = 10;

pub(super) fn handle(
    state: &mut State,
    runner: &RunnerId,
    attempt_id: &AttemptId,
    report: Report,
    now: Time,
) -> Handled {
    let Some(attempt) = state.attempt(attempt_id) else {
        return refuse(
            RefusalCode::UnknownAttempt,
            format!("no attempt {attempt_id}"),
        );
    };
    if &attempt.runner != runner {
        return refuse(
            RefusalCode::WrongRunner,
            format!("{attempt_id} is not held by {runner}"),
        );
    }
    if !attempt.is_live() {
        let why = format!("{attempt_id} already ended; this report is late or a repeat");
        if let Report::Agent(agent) = &report
            && late_spend(state, attempt_id, agent, now)
        {
            return Ok(Reply::Late(Refusal::new(RefusalCode::AttemptFinished, why)));
        }
        return refuse(RefusalCode::AttemptFinished, why);
    }
    let Some(step) = state.step(&attempt.step) else {
        return refuse(
            RefusalCode::Inconsistent,
            format!("the step of {attempt_id} is gone"),
        );
    };
    if !matches_assignment(step, &report) {
        return refuse(
            RefusalCode::ReportMismatch,
            format!("{attempt_id} was assigned other work than this report is about"),
        );
    }
    let step = step.clone();
    let report = own_failures_only(state, &step, without_quarantined(state, &step, report));
    let report = only_an_asked_update(state, &step, report);
    take_update(state, &step, &report);
    let outcome = outcome_of(state, &step, &report);
    if let Report::Probe(rows) = &report
        && let Some(s) = state.step_mut(&step.id)
        && let StepSpec::Probe { env, checks, .. } = &s.spec
    {
        // The commands are the step's own words, not the worker's copy of them.
        let asked = env.setup.iter().chain(checks);
        s.probed = asked
            .zip(rows)
            .map(|(run, row)| bounded(run, row))
            .collect();
    }
    if let Some(r) = state.runner_mut(runner) {
        r.last_seen = now;
    }
    finish_attempt(state, attempt_id, outcome, Some(report), now);
    Ok(Reply::Done)
}

/// A row as it is kept: a worker's text is not trusted to be short.
fn bounded(run: &str, row: &ProbeRow) -> ProbeRow {
    let short = |text: &str| {
        let mut from = text.len().saturating_sub(PROBE_LINES);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        text.get(from..).unwrap_or_default().to_string()
    };
    let answer = match &row.answer {
        ProbeAnswer::Passed => ProbeAnswer::Passed,
        ProbeAnswer::Failed { last_lines } => ProbeAnswer::Failed {
            last_lines: short(last_lines),
        },
        ProbeAnswer::CouldNotRun { reason } => ProbeAnswer::CouldNotRun {
            reason: short(reason),
        },
    };
    ProbeRow {
        run: run.to_string(),
        setup: row.setup,
        answer,
    }
}

/// A runner is not trusted to move the branch of its own accord (G3): only a change that is
/// behind was asked to be brought up to date.
fn only_an_asked_update(state: &State, step: &Step, mut report: Report) -> Report {
    let behind = state
        .run_ticket(&step.run)
        .and_then(|t| state.change(&t))
        .is_some_and(|c| c.behind);
    if let Report::Verify(facts) = &mut report
        && !behind
    {
        facts.update = None;
    }
    report
}

/// A branch the runner brought up to date is the ticket's head from here on: the facts in
/// the same report are about it.
fn take_update(state: &mut State, step: &Step, report: &Report) {
    let Report::Verify(facts) = report else {
        return;
    };
    let Some(BaseUpdate::Merged(head)) = &facts.update else {
        return;
    };
    let Some(ticket) = state.run_ticket(&step.run) else {
        return;
    };
    if let Some(change) = state.change_mut(&ticket) {
        change.head = head.sha.clone();
        change.tree = head.tree.clone();
        change.patch_id = head.patch_id.clone();
        change.base = head.base.clone();
        change.candidate = None;
        change.behind = false;
    }
}

/// What a repair of a broken base fails is its own, whatever the base does.
fn own_failures_only(state: &State, step: &Step, mut report: Report) -> Report {
    let repair = state
        .run_ticket(&step.run)
        .and_then(|t| state.ticket(&t))
        .is_some_and(|t| t.repair);
    let facts = match &mut report {
        Report::Verify(facts) => Some(facts),
        Report::MergeCandidate(MergeReport::Candidate { facts, .. }) => Some(&mut **facts),
        Report::MergeCandidate(MergeReport::Conflict)
        | Report::Agent(_)
        | Report::Command { .. }
        | Report::Probe(_)
        | Report::Infra(_) => None,
    };
    if repair && let Some(facts) = facts {
        for gate in &mut facts.gates {
            gate.base = None;
        }
    }
    report
}

/// A gate that failed only on tests quarantined for this project passes (spec 04 section 4).
fn without_quarantined(state: &State, step: &Step, mut report: Report) -> Report {
    let Some(run) = state.run(&step.run) else {
        return report;
    };
    let quarantined: Vec<TestName> = state
        .flakes()
        .iter()
        .filter(|f| f.project == run.project && f.quarantined)
        .map(|f| f.test.clone())
        .collect();
    if quarantined.is_empty() {
        return report;
    }
    match &mut report {
        Report::Verify(facts) => facts.excuse(&quarantined),
        Report::MergeCandidate(MergeReport::Candidate { facts, .. }) => facts.excuse(&quarantined),
        Report::MergeCandidate(MergeReport::Conflict)
        | Report::Agent(_)
        | Report::Command { .. }
        | Report::Infra(_)
        | Report::Probe(_) => {}
    }
    report
}

/// A runner may report an infrastructure failure for any work it was given; every other
/// report must be of the kind of the step.
fn matches_assignment(step: &Step, report: &Report) -> bool {
    match (&step.spec, report) {
        (_, Report::Infra(_)) => !matches!(
            step.spec,
            StepSpec::Approval { .. } | StepSpec::Publish { .. }
        ),
        (StepSpec::Agent { .. } | StepSpec::Review, Report::Agent(_)) => true,
        (StepSpec::Command { .. }, Report::Command { .. }) => true,
        (StepSpec::Gates { .. }, Report::Verify(_)) => true,
        (StepSpec::Merge, Report::MergeCandidate(_)) => true,
        // One row for each command, `setup` first: fewer or more is not this probe.
        (StepSpec::Probe { env, checks, .. }, Report::Probe(rows)) => {
            let setup = env.setup.iter().map(|_| true);
            let asked = setup.chain(checks.iter().map(|_| false));
            rows.iter().map(|row| row.setup).eq(asked)
        }
        (
            StepSpec::Agent { .. }
            | StepSpec::Review
            | StepSpec::Command { .. }
            | StepSpec::Gates { .. }
            | StepSpec::Merge
            | StepSpec::Approval { .. }
            | StepSpec::Publish { .. }
            | StepSpec::Probe { .. },
            Report::Agent(_)
            | Report::Command { .. }
            | Report::Verify(_)
            | Report::MergeCandidate(_)
            | Report::Probe(_),
        ) => false,
    }
}

/// Sorts raw facts into the one outcome class an attempt ends with (spec 04 section 3).
pub(crate) fn outcome_of(state: &State, step: &Step, report: &Report) -> Outcome {
    match report {
        Report::Infra(detail) => Outcome::Environment(*detail),
        // A command that fails or cannot run is an answer, not a failed step.
        Report::Probe(_) => Outcome::Ok,
        Report::Command { exit_code, .. } => {
            if *exit_code == 0 {
                Outcome::Ok
            } else {
                Outcome::Work(WorkDetail::GateFailed)
            }
        }
        Report::Verify(facts) => match facts.update {
            Some(BaseUpdate::Conflict) => Outcome::Conflict,
            Some(BaseUpdate::Merged(_)) | None => {
                let main = state
                    .run_ticket(&step.run)
                    .and_then(|t| state.change(&t).map(|c| c.base.clone()));
                of_verification(state, step, main.as_ref(), facts)
            }
        },
        Report::MergeCandidate(MergeReport::Conflict) => Outcome::Conflict,
        Report::MergeCandidate(MergeReport::Candidate { facts, base, .. }) => {
            of_verification(state, step, Some(base), facts)
        }
        Report::Agent(agent) => of_agent(state, step, agent),
    }
}

/// True when `base` is what the project's main is now.
pub(crate) fn base_is_main(state: &State, run: &RunId, base: Option<&CommitSha>) -> bool {
    let main = state
        .run(run)
        .and_then(|r| state.project(&r.project))
        .and_then(|p| p.main.clone())
        .unwrap_or_else(CommitSha::zero);
    base == Some(&main)
}

/// A base that fails too is broken only while it is still main.
fn of_verification(
    state: &State,
    step: &Step,
    base: Option<&CommitSha>,
    facts: &VerifyFacts,
) -> Outcome {
    match classify(facts) {
        VerifyClass::Pass => Outcome::Ok,
        VerifyClass::Flaky { .. } => Outcome::Environment(crate::model::attempt::EnvDetail::Flaky),
        VerifyClass::BaseBroken { .. } => {
            Outcome::Environment(if base_is_main(state, &step.run, base) {
                crate::model::attempt::EnvDetail::BaseBroken
            } else {
                crate::model::attempt::EnvDetail::BaseMoved
            })
        }
        VerifyClass::Work { detail, .. } => Outcome::Work(detail),
    }
}

fn of_agent(state: &State, step: &Step, agent: &AgentReport) -> Outcome {
    match agent.end {
        AgentEnd::UsageLimited { .. } => Outcome::Budget,
        // A run with no progress is the environment's fault; one that used its whole time
        // while making progress did not produce a result.
        AgentEnd::TimedOut { no_progress: true } => {
            Outcome::Environment(crate::model::attempt::EnvDetail::TimeoutInfra)
        }
        AgentEnd::TimedOut { no_progress: false } => Outcome::Work(WorkDetail::NoResult),
        AgentEnd::Crashed | AgentEnd::LeakedSecret => Outcome::Work(WorkDetail::AgentFailed),
        AgentEnd::CredentialRejected => {
            Outcome::Environment(crate::model::attempt::EnvDetail::CredentialRejected)
        }
        // No result was produced; only a finished run is handed back.
        AgentEnd::OutOfRoom => Outcome::Work(WorkDetail::NoResult),
        AgentEnd::ProviderFailed => {
            Outcome::Environment(crate::model::attempt::EnvDetail::ProviderError)
        }
        AgentEnd::CutOff(detail) => Outcome::Environment(detail),
        AgentEnd::Finished => of_result(state, step, agent),
    }
}

/// Why a finished agent run has no usable result (spec 12 section 4): nothing written, a
/// result the parser refused, one for another role, one that breaks a rule of its type (run
/// here again: a runner is not trusted to have checked), or one that the step's own facts
/// deny. Empty when the result is usable.
pub(crate) fn refusal_reasons(state: &State, step: &Step, agent: &AgentReport) -> Vec<String> {
    let Some(result) = &agent.result else {
        let mut reasons = agent.invalid.clone();
        if reasons.is_empty() {
            reasons.push("no result was written".to_string());
        }
        return reasons;
    };
    let mut reasons = agent.invalid.clone();
    if Some(result.role()) != step.agent_role() {
        reasons.push("the result is for another role than this step's".to_string());
    }
    reasons.extend(result.problems());
    match result {
        AgentOutput::Implement(o) => {
            if o.claim == AgentClaim::Done && agent.head.is_none() {
                reasons.push("the result says done but the branch has no new commit".to_string());
            }
        }
        AgentOutput::Perform(o) => {
            for name in &o.artifacts {
                if !agent.files.iter().any(|f| &f.name == name) {
                    reasons.push(format!("the file {name} was named but is not in /out"));
                }
            }
            // The ticket named the file it wants; a result that publishes other files only
            // is not what was asked for (invariant 5).
            if o.claim == AgentClaim::Done
                && let Some(wanted) = declared_artifact(state, step)
                && !o.artifacts.contains(&wanted)
            {
                reasons.push(format!(
                    "the task asked for the file {wanted}, but the result does not name it"
                ));
            }
        }
        AgentOutput::Diagnose(o) => {
            if chooses_a_commit(state, step, o) {
                reasons.push(
                    "leave out fails_on: the factory sets it, and only one the ticket has may stay"
                        .to_string(),
                );
            }
        }
        AgentOutput::Intake(IntakeOutput::Draft { requests }) => {
            if commands_of(requests.iter()).len() > DRAFT_COMMANDS {
                reasons.push(format!("name at most {DRAFT_COMMANDS} different commands"));
            }
        }
        AgentOutput::Onboard(o) => {
            if o.setup.len() > SETUP_COMMANDS || o.checks.len() > PROBE_COMMANDS {
                reasons.push(format!(
                    "propose at most {SETUP_COMMANDS} setup commands and {PROBE_COMMANDS} checks"
                ));
            }
            if o.checks.iter().any(|c| GateId::parse(&c.id).is_err()) {
                reasons.push("checks: an id starts and ends with a letter or digit".to_string());
            }
        }
        AgentOutput::Review(_) | AgentOutput::Intake(IntakeOutput::Ask { .. }) => {}
    }
    crate::output::shorten(&mut reasons);
    reasons
}

/// True when a diagnosis names a commit for a test to fail on that its ticket does not have:
/// that would let an agent choose what counts as proof.
fn chooses_a_commit(state: &State, step: &Step, diagnosis: &DiagnoseOutput) -> bool {
    let ticket = state.run_ticket(&step.run);
    let has: Vec<_> = ticket
        .and_then(|id| state.ticket(&id))
        .map(|t| t.criteria.iter().filter_map(Criterion::fails_on).collect())
        .unwrap_or_default();
    let named: Vec<&Criterion> = match diagnosis {
        DiagnoseOutput::Rewrite { criteria, .. } => criteria.iter().collect(),
        DiagnoseOutput::Split { children, .. } => {
            children.iter().flat_map(|c| &c.criteria).collect()
        }
        DiagnoseOutput::Environment { .. }
        | DiagnoseOutput::Cancel { .. }
        | DiagnoseOutput::Park { .. } => Vec::new(),
    };
    named
        .iter()
        .filter_map(|c| c.fails_on())
        .any(|commit| !has.contains(&commit))
}

/// The file name the step's ticket asked for, when the step works for a task ticket.
fn declared_artifact(state: &State, step: &Step) -> Option<String> {
    let ticket = state.run_ticket(&step.run)?;
    match &state.ticket(&ticket)?.kind {
        TicketKind::Task { artifact, .. } => Some(artifact.clone()),
        TicketKind::Change | TicketKind::Question(_) | TicketKind::Todo => None,
    }
}

fn of_result(state: &State, step: &Step, agent: &AgentReport) -> Outcome {
    if !refusal_reasons(state, step, agent).is_empty() {
        return Outcome::Work(WorkDetail::NoResult);
    }
    let Some(result) = &agent.result else {
        return Outcome::Work(WorkDetail::NoResult);
    };
    let by_claim = |claim: AgentClaim| match claim {
        AgentClaim::Done => Outcome::Ok,
        AgentClaim::Failed => Outcome::Work(WorkDetail::AgentFailed),
        AgentClaim::Blocked => Outcome::Blocked(BlockedDetail::Question),
    };
    match result {
        AgentOutput::Implement(o) => by_claim(o.claim),
        AgentOutput::Perform(o) => by_claim(o.claim),
        AgentOutput::Review(o) if o.findings.iter().any(|f| f.blocks()) => {
            Outcome::Work(WorkDetail::ReviewFailed)
        }
        AgentOutput::Review(_)
        | AgentOutput::Diagnose(_)
        | AgentOutput::Intake(_)
        | AgentOutput::Onboard(_) => Outcome::Ok,
    }
}
