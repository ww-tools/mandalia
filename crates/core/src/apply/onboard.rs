//! Setting a project up (spec 11 section 4.2): the `onboard` role reads the repository, the
//! factory tries every command it proposes, and the person saves the result as the project's
//! first request.

use super::drafts::{self, ONBOARD};
use super::tickets::{Created, create_ticket};
use super::{Handled, refuse};
use crate::command::{NewTicket, ProbeAnswer, ProbeRow, RefusalCode, Reply};
use crate::manifest::Manifest;
use crate::model::draft::{OnboardState, Onboarding, Proposal};
use crate::model::event::{Actor, EventKind};
use crate::model::run::Step;
use crate::output::OnboardOutput;
use crate::state::State;
use crate::time::Time;
use crate::types::{ProjectId, Role, RunId};
use serde_json::json;

fn say(state: &mut State, project: &ProjectId, kind: EventKind, actor: Actor, now: Time) {
    state.emit(&format!("project/{project}"), kind, json!({}), actor, now);
}

/// Starts reading a project, again if it was read before.
pub(super) fn start(state: &mut State, project: &ProjectId, now: Time) -> Handled {
    if state.active_project(project).is_none() {
        return refuse(RefusalCode::UnknownProject, format!("no project {project}"));
    }
    if state
        .onboarding(project)
        .is_some_and(Onboarding::is_reading)
    {
        return Ok(Reply::Done);
    }
    let Some(run) = drafts::start_run(state, project, ONBOARD, Role::Onboard, now) else {
        return refuse(RefusalCode::Inconsistent, "the run could not be made");
    };
    state.put_onboarding(
        project.clone(),
        Onboarding {
            project: project.clone(),
            state: OnboardState::Reading { proposed: None },
            run,
        },
    );
    say(
        state,
        project,
        EventKind::ProjectOnboardStarted,
        Actor::Person,
        now,
    );
    Ok(Reply::Done)
}

/// Files the change that writes the project setup file: `text`, or the proposal as it is.
pub(super) fn accept(
    state: &mut State,
    project: &ProjectId,
    text: Option<String>,
    now: Time,
) -> Handled {
    let Some(p) = state.active_project(project) else {
        return refuse(RefusalCode::UnknownProject, format!("no project {project}"));
    };
    let Some(OnboardState::Ready { proposal }) = state.onboarding(project).map(|o| &o.state) else {
        return refuse(RefusalCode::WrongState, "there is no proposal to use");
    };
    let text = text.unwrap_or_else(|| proposal.manifest(&p.key, &p.default_branch));
    let readable = text.len() as u64 <= crate::manifest::MANIFEST_MAX;
    if !readable || !Manifest::parse(&text).is_ok_and(|m| m.key == p.key) {
        return refuse(
            RefusalCode::InvalidManifest,
            "that text cannot be used as this project's setup",
        );
    }
    let new = NewTicket::save_manifest(project.clone(), &text);
    let (ticket, reply) = match create_ticket(state, new, now)? {
        Created::New(id) => (id.clone(), Reply::Created(id)),
        Created::Duplicate(id) => (id.clone(), Reply::Duplicate(id)),
    };
    if let Some(o) = state.onboarding_mut(project) {
        o.state = OnboardState::Accepted { ticket };
    }
    say(
        state,
        project,
        EventKind::ProjectOnboardAccepted,
        Actor::Person,
        now,
    );
    Ok(reply)
}

/// The project whose reading a run is doing now.
fn reading(state: &State, run: &RunId) -> Option<ProjectId> {
    state
        .onboardings()
        .values()
        .find(|o| &o.run == run && o.is_reading())
        .map(|o| o.project.clone())
}

pub(super) fn fail(state: &mut State, run: &RunId, reason: &str, now: Time) {
    let Some(project) = reading(state, run) else {
        return;
    };
    if let Some(o) = state.onboarding_mut(&project) {
        o.state = OnboardState::Failed {
            reason: reason.to_string(),
        };
    }
    say(
        state,
        &project,
        EventKind::ProjectOnboardFailed,
        Actor::Kernel,
        now,
    );
}

/// The agent's proposal is kept and its commands are tried.
pub(super) fn proposed(state: &mut State, step: &Step, output: OnboardOutput, now: Time) {
    let Some(project) = reading(state, &step.run) else {
        return;
    };
    if let Some(o) = state.onboarding_mut(&project) {
        o.state = OnboardState::Reading {
            proposed: Some(Box::new(output)),
        };
    }
    probed(state, step, now);
}

/// True when nothing ran because of the container image itself. The runner's words for that
/// all name it; its words about a single command never do.
pub(super) fn image_missing(rows: &[ProbeRow]) -> bool {
    !rows.is_empty()
        && rows.iter().all(|row| match &row.answer {
            ProbeAnswer::CouldNotRun { reason } => reason.contains("container image"),
            ProbeAnswer::Passed | ProbeAnswer::Failed { .. } => false,
        })
}

/// Tries what is left of the proposal's commands; with none left it is ready.
pub(super) fn probed(state: &mut State, step: &Step, now: Time) {
    let Some(project) = reading(state, &step.run) else {
        return;
    };
    let Some(OnboardState::Reading {
        proposed: Some(output),
    }) = state.onboarding(&project).map(|o| o.state.clone())
    else {
        return;
    };
    let env = Proposal::env(&output.image, &output.setup);
    let mut seen = std::collections::BTreeSet::new();
    let mut commands: Vec<String> = output
        .checks
        .iter()
        .map(|c| c.run.clone())
        .filter(|run| seen.insert(run.clone()))
        .collect();
    // With nothing to run, the image is still tried: one that is not here must not be saved.
    if commands.is_empty() && env.setup.is_empty() {
        commands.push("true".to_string());
    }
    let rows = drafts::rows_of(state, &step.run);
    let missing = image_missing(&rows);
    if !missing && drafts::probe_rest(state, step, env, &commands, now) {
        return;
    }
    let answer = |run: &str, setup: bool| {
        let found = rows.iter().find(|r| r.setup == setup && r.run == run);
        // Only an image that is not there leaves a command without its own answer.
        found.or_else(|| rows.first()).map(|r| r.answer.clone())
    };
    let setup_answers = output
        .setup
        .iter()
        .filter_map(|s| answer(s, true))
        .collect();
    let answers = output
        .checks
        .iter()
        .filter_map(|c| answer(&c.run, false))
        .collect();
    let OnboardOutput {
        image,
        setup,
        checks,
        notes,
    } = *output;
    let proposal = Proposal {
        image,
        setup,
        checks,
        notes,
        setup_answers,
        answers,
        image_missing: missing,
    };
    if let Some(o) = state.onboarding_mut(&project) {
        o.state = OnboardState::Ready {
            proposal: Box::new(proposal),
        };
    }
    say(
        state,
        &project,
        EventKind::ProjectOnboardReady,
        Actor::Kernel,
        now,
    );
}
