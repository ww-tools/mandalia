//! A runner's report: checked against what was assigned, sorted into one outcome class, and
//! handed to `finish_attempt`. A duplicate, late or wrong-runner report is refused with a
//! code and changes nothing (L5).

use super::{Handled, attempts::finish_attempt, refuse};
use crate::command::{AgentEnd, AgentReport, MergeReport, RefusalCode, Reply, Report};
use crate::model::attempt::{BlockedDetail, Outcome, WorkDetail};
use crate::model::run::{Step, StepSpec};
use crate::model::ticket::TicketKind;
use crate::output::{AgentClaim, AgentOutput};
use crate::state::State;
use crate::time::Time;
use crate::types::{AttemptId, RunnerId, TestName};
use crate::verify_plan::{VerifyClass, VerifyFacts, classify};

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
        return refuse(
            RefusalCode::AttemptFinished,
            format!("{attempt_id} already ended; this report is late or a repeat"),
        );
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
    let report = without_quarantined(state, step, report);
    let outcome = outcome_of(state, step, &report);
    if let Some(r) = state.runner_mut(runner) {
        r.last_seen = now;
    }
    finish_attempt(state, attempt_id, outcome, Some(report), now);
    Ok(Reply::Done)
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
        | Report::Infra(_) => {}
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
        (
            StepSpec::Agent { .. }
            | StepSpec::Review
            | StepSpec::Command { .. }
            | StepSpec::Gates { .. }
            | StepSpec::Merge
            | StepSpec::Approval { .. }
            | StepSpec::Publish { .. },
            Report::Agent(_)
            | Report::Command { .. }
            | Report::Verify(_)
            | Report::MergeCandidate(_),
        ) => false,
    }
}

/// Sorts raw facts into the one outcome class an attempt ends with (spec 04 section 3).
pub(crate) fn outcome_of(state: &State, step: &Step, report: &Report) -> Outcome {
    match report {
        Report::Infra(detail) => Outcome::Environment(*detail),
        Report::Command { exit_code, .. } => {
            if *exit_code == 0 {
                Outcome::Ok
            } else {
                Outcome::Work(WorkDetail::GateFailed)
            }
        }
        Report::Verify(facts) => of_verification(facts),
        Report::MergeCandidate(MergeReport::Conflict) => Outcome::Conflict,
        Report::MergeCandidate(MergeReport::Candidate { facts, .. }) => of_verification(facts),
        Report::Agent(agent) => of_agent(state, step, agent),
    }
}

fn of_verification(facts: &VerifyFacts) -> Outcome {
    match classify(facts) {
        VerifyClass::Pass => Outcome::Ok,
        VerifyClass::Flaky { .. } => Outcome::Environment(crate::model::attempt::EnvDetail::Flaky),
        VerifyClass::BaseBroken { .. } => {
            Outcome::Environment(crate::model::attempt::EnvDetail::BaseBroken)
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
        AgentEnd::Crashed => Outcome::Work(WorkDetail::AgentFailed),
        AgentEnd::CredentialRejected => {
            Outcome::Environment(crate::model::attempt::EnvDetail::CredentialRejected)
        }
        AgentEnd::Finished => of_result(state, step, agent),
    }
}

/// Why a finished agent run has no usable result (spec 12 section 4): nothing written, a
/// result the parser refused, one for another role, a builder that says done and left no
/// commit, or a blocked result that asks no question. Empty when the result is usable.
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
    let asks = |questions: &[crate::output::Question]| questions.iter().any(|q| q.is_well_formed());
    match result {
        AgentOutput::Implement(o) => {
            if o.claim == AgentClaim::Done && agent.head.is_none() {
                reasons.push("the result says done but the branch has no new commit".to_string());
            }
            if o.claim == AgentClaim::Blocked && !asks(&o.questions) {
                reasons.push("a blocked result must ask a question".to_string());
            }
        }
        AgentOutput::Perform(o) => {
            if o.claim == AgentClaim::Blocked && !asks(&o.questions) {
                reasons.push("a blocked result must ask a question".to_string());
            }
            if o.claim == AgentClaim::Done && o.artifacts.is_empty() {
                reasons.push("a finished task must name a file it wrote".to_string());
            }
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
        AgentOutput::Review(_)
        | AgentOutput::Diagnose(_)
        | AgentOutput::Intake(_)
        | AgentOutput::Onboard(_) => {}
    }
    reasons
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
