//! What every executor does the same way with an outcome that is not about the work itself:
//! an environment failure retries with backoff, a usage limit waits for its reset, a
//! question waits for its answer (spec 04 section 3).

use super::tickets::{file_questions, park_ticket};
use super::{budget, runs};
use crate::command::Report;
use crate::escalation::{backoff, backoff_exhausted};
use crate::model::attempt::{BlockedDetail, EnvDetail};
use crate::model::infra::IncidentKind;
use crate::model::run::StepState;
use crate::model::wait::{OnTimeout, WaitSubject};
use crate::output::AgentOutput;
use crate::pipeline::Facts;
use crate::state::State;
use crate::time::Time;
use crate::types::{AccountId, StepId};

/// The account the failed attempt used, or the one its step's role maps to.
fn account_of(state: &State, step: &StepId, facts: &Facts) -> Option<AccountId> {
    let from_attempt = facts
        .attempt
        .and_then(|a| state.attempt(&a))
        .and_then(|a| a.account.clone());
    from_attempt.or_else(|| {
        let s = state.step(step)?;
        let role = s.agent_role()?;
        Some(state.policy().settings_for(role, s.profile).account.clone())
    })
}

/// Retry with backoff: 30 s doubling to 30 min. After `incident_after` in a row, one incident
/// and a wait bounded by a deadline. `credential_rejected` skips the backoff: the account is
/// held at once and a passing probe releases it.
pub(crate) fn environment(
    state: &mut State,
    step_id: &StepId,
    detail: EnvDetail,
    facts: &Facts,
    now: Time,
) {
    let in_a_row = match state.step_mut(step_id) {
        Some(step) => {
            step.env_failures_in_row = step.env_failures_in_row.saturating_add(1);
            step.env_failures_in_row
        }
        None => return,
    };
    let policy = state.policy().clone();
    if detail.skips_backoff()
        && let Some(account) = account_of(state, step_id, facts)
    {
        state.usage_mut(&account).credential_ok = false;
        let subject = WaitSubject::Account(account.clone());
        state.clear_waits(&subject);
        state.add_wait(
            subject,
            "the credential was rejected: waiting for a passing probe",
            now.plus(policy.timeouts.incident_wait),
            OnTimeout::Reprobe,
        );
        state.open_incident(
            IncidentKind::Credential,
            &format!("credential:{account}"),
            &format!("the credential of account {account} was rejected"),
            vec![format!("account/{account}")],
            now,
        );
        return;
    }
    // No account to hold (a gate or command step): nothing to wait a probe on, so it
    // takes the ordinary backoff below instead of retrying at once for ever.
    if backoff_exhausted(in_a_row, &policy.backoff) {
        let ticket = state.step(step_id).and_then(|s| state.run_ticket(&s.run));
        let mut subjects = vec![format!("step/{step_id}")];
        subjects.extend(ticket.map(|t| format!("ticket/{t}")));
        let incident = state.open_incident(
            IncidentKind::Environment,
            &format!("environment:{step_id}"),
            &format!(
                "step {step_id} failed {in_a_row} times in a row for reasons outside the work"
            ),
            subjects,
            now,
        );
        let deadline = now.plus(policy.timeouts.incident_wait);
        state.add_wait(
            WaitSubject::Step(*step_id),
            &format!("incident {incident}: waiting for it to clear"),
            deadline,
            OnTimeout::Requeue,
        );
        if let Some(step) = state.step_mut(step_id) {
            step.not_before = Some(deadline);
            step.env_failures_in_row = 0;
        }
        return;
    }
    if let Some(step) = state.step_mut(step_id) {
        step.not_before = Some(now.plus(backoff(in_a_row, &policy.backoff)));
    }
}

/// A usage limit was hit mid-attempt: not the work's fault. Nothing starts on the account
/// until its reset time, and then everything resumes without a command from a person.
pub(crate) fn budget_limit(state: &mut State, step_id: &StepId, facts: &Facts, now: Time) {
    let resets = match &facts.report {
        Some(Report::Agent(agent)) => match agent.end {
            crate::command::AgentEnd::UsageLimited { resets } => resets,
            crate::command::AgentEnd::Finished
            | crate::command::AgentEnd::TimedOut { .. }
            | crate::command::AgentEnd::Crashed
            | crate::command::AgentEnd::CredentialRejected => None,
        },
        Some(_) | None => None,
    };
    if let Some(account) = account_of(state, step_id, facts) {
        budget::hold_until_reset(state, &account, resets, now);
    }
}

/// The agent could not go on. Its questions become tickets that block only this ticket; with
/// none, a person is needed and the ticket parks.
pub(crate) fn blocked(
    state: &mut State,
    step_id: &StepId,
    detail: BlockedDetail,
    facts: &Facts,
    now: Time,
) {
    let Some(step) = state.step(step_id) else {
        return;
    };
    let run = step.run;
    let Some(ticket) = state.run_ticket(&run) else {
        if let Some(step) = state.step_mut(step_id) {
            step.state = StepState::Failed;
        }
        runs::settle_run(state, &run, now);
        return;
    };
    if detail == BlockedDetail::Question
        && let Some(Report::Agent(agent)) = &facts.report
    {
        let questions = match &agent.result {
            Some(AgentOutput::Implement(o)) => o.questions.clone(),
            Some(AgentOutput::Perform(o)) => o.questions.clone(),
            Some(_) | None => Vec::new(),
        };
        file_questions(state, &ticket, &questions, now);
    }
    let waiting = state.ticket(&ticket).is_some_and(|t| state.is_blocked(t));
    if !waiting {
        park_ticket(
            state,
            &ticket,
            "the agent needs a person and asked no usable question",
            Vec::new(),
            now,
        );
    }
}
