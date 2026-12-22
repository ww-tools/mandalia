//! How the records are shown: plain sentences, stages and the shapes of the interface.

use crate::dispatch::App;
use crate::error::ApiError;
use crate::types::*;
use domain::model::attempt::{Attempt, AttemptState, Outcome};
use domain::model::event::{Actor as By, EventKind};
use domain::model::run::{Executor, Run, RunState, Step, StepState};
use domain::model::ticket::{Ticket, TicketKind, TicketState};
use domain::names;
use domain::output::Criterion;
use domain::state::State;
use domain::time::{Money as Micros, Time};
use domain::types::{AttemptId, PipelineRef, Profile, ProjectId, Role, RunId, StepId, TicketId};
use serde_json::Value;
use std::sync::OnceLock;
use store::{EventQuery, Order, StoredEvent};

/// The most events of one ticket that are read for its history.
const HISTORY: usize = 1000;

/// A kind of event as a sentence a beginner can read.
pub fn sentence(kind: &str) -> String {
    let Some(kind) = EventKind::parse(kind) else {
        return "Something was recorded.".to_string();
    };
    use EventKind as K;
    let text = match kind {
        K::ProjectAdded => "A project was added.",
        K::ProjectRemoved => "A project is no longer used.",
        K::ProjectManifestSet => "The way a project is checked was changed.",
        K::ProjectBaseBroken => "The project stopped passing its own checks.",
        K::ProjectBaseRestored => "The project passes its own checks again.",
        K::ProjectMainStale => "The project's main copy was out of date.",
        K::TicketCreated => "A request was made.",
        K::TicketDuplicate => "A request that already exists was asked for again.",
        K::TicketStarted => "Work on a request started.",
        K::TicketDone => "A request was finished.",
        K::TicketCancelled => "A request was cancelled.",
        K::TicketParked => "A request got stuck.",
        K::TicketRestarted => "A request was started again.",
        K::TicketAnswered => "A question was answered.",
        K::TicketProfileRaised => "A request was given more effort.",
        K::TicketDiagnosed => "What was going wrong was looked into.",
        K::TicketSplit => "A request was split into smaller ones.",
        K::DiscoveredFiled => "A new request was noted along the way.",
        K::QuestionAsked => "A question was asked.",
        K::DraftCreated => "A new request is being written up.",
        K::DraftRevised => "A request is being written up again.",
        K::DraftReady => "A request is written up and ready to start.",
        K::DraftQuestion => "There is a question about a new request.",
        K::DraftFailed => "A new request could not be written up.",
        K::DraftStarted => "A written-up request was started.",
        K::DraftDropped => "A written-up request was thrown away.",
        K::ProjectOnboardStarted => "A project is being read.",
        K::ProjectOnboardReady => "A way to check the project is ready to look at.",
        K::ProjectOnboardFailed => "The project could not be read.",
        K::ProjectOnboardAccepted => "The way to check the project was chosen.",
        K::RunStarted => "A set of steps started.",
        K::RunFinished => "A set of steps ended.",
        K::StepAppended => "A step was added.",
        K::AttemptLeased => "A worker took on a step.",
        K::AttemptFinished => "A worker finished a step.",
        K::BriefNotesCut => "The project notes were too long, so only their start was used.",
        K::AttemptCancelRequested => "A worker was asked to stop.",
        K::WaitExpired => "Waiting took too long.",
        K::VerifyGateResult => "A check ran.",
        K::VerifyBaseBroken => "A check fails even without the new work.",
        K::ReviewVerdict => "The work was reviewed.",
        K::ReviewFindingDowngraded => "A review point was judged less serious.",
        K::FlakeSighting => "A check gave different results for the same work.",
        K::FlakeTicketFiled => "A request to fix an unsteady check was made.",
        K::FindingClassFiled => "A request to prevent a repeated mistake was made.",
        K::EvalCaseKept => "An example was kept for later testing.",
        K::MergeQueued => "Work is waiting to be published.",
        K::MergeCandidate => "Work was combined with the newest version.",
        K::MergeMerged => "Work was published.",
        K::MergeBaseMoved => "The project changed before work could be published.",
        K::MergeConflict => "Work clashed with another change.",
        K::EffectQueued => "An outside action was planned.",
        K::EffectDone => "An outside action was done.",
        K::EffectApplied => "An outside action took effect.",
        K::IncidentOpened => "A problem was noticed.",
        K::IncidentCleared => "A problem was marked as dealt with.",
        K::RunnerRegistered => "A worker joined.",
        K::UsageReading => "Usage was checked.",
        K::UsageHold => "Work is waiting because an account is nearly used up.",
        K::UsageReleased => "An account can be used again.",
        K::CredentialProbe => "A sign-in was checked.",
        K::CredentialSet => "A sign-in was saved.",
        K::CredentialRemoved => "A sign-in was removed.",
        K::TermsAccepted => "Terms were accepted.",
        K::ServiceDesired => "A service was switched on or off.",
        K::ServiceHealth => "A service's health changed.",
        K::ServiceRestarted => "A service was started again.",
        K::ServiceBroken => "A service keeps failing.",
        K::ServiceRemoved => "A service was removed.",
        K::ScheduleFired => "A schedule started its work.",
        K::ScheduleSkipped => "A schedule was passed over.",
        K::ScheduleCaughtUp => "A missed schedule was made up for.",
        K::ScheduleRemoved => "A schedule was removed.",
        K::ArtifactPublished => "A finished file was saved.",
        K::WorkspaceRemoved => "A working folder was cleared away.",
        K::PolicySet => "Settings were changed.",
        K::EnginePaused => "Work was paused.",
        K::EngineResumed => "Work was started again.",
        K::TickStalled => "Work that was ready did not start.",
        K::StatePruned => "Old records were tidied away.",
    };
    text.to_string()
}

pub(crate) fn money(amount: Micros) -> Money {
    Money {
        amount: amount.micros() as f64 / 1_000_000.0,
        currency: "USD".to_string(),
        at_least: None,
    }
}

/// A cost: "at least" when part of it was never said.
pub fn cost(amount: Micros, known: bool) -> Money {
    Money {
        at_least: (!known).then_some(true),
        ..money(amount)
    }
}

pub fn time(at: Time) -> String {
    at.to_rfc3339()
}

pub(crate) fn role_title(role: Role) -> String {
    static TITLES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    let id = format!("{role:?}").to_lowercase();
    TITLES
        .get_or_init(|| {
            let all = agents::roles().unwrap_or_default();
            all.into_iter().map(|r| (r.id, r.title)).collect()
        })
        .iter()
        .find(|(role, _)| *role == id)
        .map_or_else(|| id.clone(), |(_, title)| title.clone())
}

pub fn you() -> Actor {
    Actor {
        kind: "you".to_string(),
        role: None,
        name: None,
    }
}

pub(crate) fn product() -> Actor {
    Actor {
        kind: names::PRODUCT.to_string(),
        role: None,
        name: None,
    }
}

pub(crate) fn role_actor(role: Role) -> Actor {
    Actor {
        kind: "role".to_string(),
        role: Some(format!("{role:?}").to_lowercase()),
        name: Some(role_title(role)),
    }
}

/// Who an event came from.
pub fn actor(state: &State, by: &By) -> Actor {
    match by {
        By::Person => you(),
        By::Attempt(id) => state
            .attempts()
            .values()
            .find(|a| &a.id == id)
            .and_then(|a| state.step(&a.step))
            .and_then(Step::agent_role)
            .map_or_else(product, role_actor),
        By::Kernel | By::Runner(_) | By::Adapter => product(),
    }
}

/// The events about any of `streams`, newest first, at most `limit`.
pub(crate) fn events_of(
    app: &App,
    streams: Vec<String>,
    limit: usize,
) -> Result<Vec<StoredEvent>, ApiError> {
    let query = EventQuery {
        streams,
        order: Order::Newest,
        ..EventQuery::default()
    };
    Ok(app
        .engine
        .read_store(|s| s.events(&query, None, limit))?
        .items)
}

pub fn newest_event(app: &App, stream: String) -> Result<Option<StoredEvent>, ApiError> {
    Ok(events_of(app, vec![stream], 1)?.into_iter().next())
}

pub fn project_name(state: &State, id: &ProjectId) -> String {
    state
        .project(id)
        .map_or_else(|| id.to_string(), |p| p.name.clone())
}

/// The step the ticket's run is at.
fn current_step<'a>(state: &'a State, ticket: &Ticket) -> Option<&'a Step> {
    let run = state.run(ticket.run.as_ref()?)?;
    let steps = || run.steps.iter().filter_map(|id| state.step(id));
    steps()
        .find(|s| matches!(s.state, StepState::Running | StepState::Leased))
        .or_else(|| steps().find(|s| s.state == StepState::Ready))
        .or_else(|| steps().find(|s| s.state == StepState::Pending))
}

/// The approval of the ticket's run that waits for the person.
pub(crate) fn waiting_approval<'a>(state: &'a State, ticket: &Ticket) -> Option<&'a Step> {
    let run = state.run(ticket.run.as_ref()?)?;
    run.steps
        .iter()
        .filter_map(|id| state.step(id))
        .find(|s| s.executor() == Executor::Approval && s.state == StepState::Running)
}

pub fn stage(state: &State, ticket: &Ticket) -> &'static str {
    match ticket.state {
        TicketState::Done => "published",
        TicketState::Cancelled => "cancelled",
        TicketState::Parked => "stuck",
        TicketState::Open if ticket.needs_human() => "needs_you",
        TicketState::Open => "asked",
        TicketState::Active => {
            if ticket.needs_human() || waiting_approval(state, ticket).is_some() {
                return "needs_you";
            }
            match current_step(state, ticket) {
                None => "asked",
                Some(step) => match step.executor() {
                    Executor::Agent(Role::Review) | Executor::Review => "reviewing",
                    Executor::Agent(_)
                        if step.state == StepState::Ready && step.attempts.is_empty() =>
                    {
                        "asked"
                    }
                    Executor::Agent(_) | Executor::Approval => "writing",
                    Executor::Command
                    | Executor::Gates
                    | Executor::Merge
                    | Executor::Publish
                    | Executor::Probe => "checking",
                },
            }
        }
    }
}

pub(crate) const STAGES: [&str; 8] = [
    "asked",
    "writing",
    "checking",
    "reviewing",
    "published",
    "needs_you",
    "stuck",
    "cancelled",
];

pub fn column(stage: &str, ticket: &Ticket, now: Time) -> Option<&'static str> {
    let day = |t: Time| {
        let civil = t.civil();
        (civil.year, civil.month, civil.day)
    };
    match stage {
        "asked" => Some("asked"),
        "writing" => Some("building"),
        "checking" | "reviewing" => Some("checking"),
        "needs_you" | "stuck" => Some("ready_for_you"),
        "published" if ticket.closed.is_some_and(|c| day(c) == day(now)) => Some("done_today"),
        _ => None,
    }
}

fn waiting_on_you(state: &State, ticket: &Ticket) -> Option<String> {
    let what = match (&ticket.kind, ticket.state) {
        (TicketKind::Question(_), s) if !s.is_closed() => "question",
        (TicketKind::Todo, s) if !s.is_closed() => "todo",
        (_, TicketState::Parked) => "stuck",
        _ => waiting_approval(state, ticket).map(|_| "approval")?,
    };
    Some(what.to_string())
}

pub fn effort(profile: Profile) -> String {
    format!("{profile:?}").to_lowercase()
}

pub fn summary(app: &App, state: &State, ticket: &Ticket) -> Result<TicketSummary, ApiError> {
    let now = app.now();
    let stage = stage(state, ticket);
    let mut streams = vec![format!("ticket/{}", ticket.id)];
    streams.extend(ticket.run.iter().map(|r| format!("run/{r}")));
    let since = events_of(app, streams, 1)?
        .first()
        .map_or(ticket.created, |e| e.event.at);
    let who = current_step(state, ticket)
        .filter(|s| matches!(s.state, StepState::Running | StepState::Leased))
        .and_then(Step::agent_role)
        .map(role_actor);
    Ok(TicketSummary {
        id: ticket.id.to_string(),
        project: ticket.project.to_string(),
        project_name: project_name(state, &ticket.project),
        kind: if matches!(ticket.kind, TicketKind::Task { .. }) {
            "task"
        } else {
            "change"
        }
        .to_string(),
        title: ticket.title.clone(),
        stage: stage.to_string(),
        column: column(stage, ticket, now).map(str::to_string),
        effort: effort(ticket.profile),
        who,
        since: time(since),
        note: ticket
            .park
            .as_ref()
            .filter(|_| ticket.state == TicketState::Parked)
            .map(|p| format!("Stopped: {}", p.why)),
        waiting_on_you: waiting_on_you(state, ticket),
        published_at: (ticket.state == TicketState::Done)
            .then(|| ticket.closed.map(time))
            .flatten(),
    })
}

pub(crate) fn attempt_state(attempt: &Attempt) -> &'static str {
    match attempt.outcome() {
        None => "running",
        Some(Outcome::Ok) => "succeeded",
        Some(Outcome::Blocked(_)) if attempt.cancel => "cancelled",
        Some(_) => "failed",
    }
}

fn attempt_summary_text(state: &str) -> &'static str {
    match state {
        "running" => "Still going.",
        "succeeded" => "Finished.",
        "cancelled" => "Stopped before it finished.",
        _ => "Did not succeed.",
    }
}

pub fn attempt(app: &App, state: &State, attempt: &Attempt) -> Result<AttemptSummary, ApiError> {
    let step = state.step(&attempt.step);
    let leased = events_of(app, vec![format!("run/{}", attempt.run)], HISTORY)?
        .into_iter()
        .find(|e| {
            e.event.kind == EventKind::AttemptLeased.as_str()
                && e.event.payload.get("attempt").and_then(Value::as_str)
                    == Some(attempt.id.to_string().as_str())
        });
    let ended = match &attempt.state {
        AttemptState::Finished(f) => Some(f.at),
        AttemptState::Leased(_) | AttemptState::Running(_) => None,
    };
    let number = step
        .and_then(|s| s.attempts.iter().position(|a| *a == attempt.id))
        .map_or(1, |i| i as u64 + 1);
    let how = attempt_state(attempt);
    Ok(AttemptSummary {
        id: attempt.id.to_string(),
        ticket: attempt.ticket.as_ref().map(ToString::to_string),
        run: attempt.run.to_string(),
        step: attempt.step.to_string(),
        number,
        role: step.and_then(Step::agent_role).map(role_title),
        state: how.to_string(),
        started_at: leased.map(|e| time(e.event.at)),
        ended_at: ended.map(time),
        cost: cost(attempt.cost, attempt.cost_known),
        summary: attempt_summary_text(how).to_string(),
    })
}

fn criteria(ticket: &Ticket) -> Vec<CriterionResult> {
    let state_of = |index: usize| {
        let found = ticket.criteria_results.iter().find(|r| r.index == index);
        CriterionState {
            state: match found {
                None => "not_run",
                Some(r) if r.passed => "passed",
                Some(_) => "failed",
            }
            .to_string(),
            evidence: found.map(|r| r.detail.clone()).filter(|d| !d.is_empty()),
            reason: None,
        }
    };
    ticket
        .criteria
        .iter()
        .enumerate()
        .map(|(index, criterion)| {
            let (kind, sentence, detail) = match criterion {
                Criterion::Command { run, says } => ("command", says, run),
                Criterion::Test { selector, says, .. } => ("test", says, selector),
                Criterion::Artifact { name, shows } => ("artifact", shows, name),
                Criterion::Judgement { text } => ("judgement", text, text),
            };
            CriterionResult {
                id: index.to_string(),
                sentence: sentence.clone(),
                kind: kind.to_string(),
                detail: detail.clone(),
                result: state_of(index),
            }
        })
        .collect()
}

/// The request that takes `ticket` back, when one was filed.
pub(crate) fn revert_of<'a>(state: &'a State, ticket: &Ticket) -> Option<&'a Ticket> {
    let title = undo_title(ticket);
    state.tickets().values().find(|t| {
        t.discovered_from.as_ref() == Some(&ticket.id)
            && t.title == title
            && t.state != TicketState::Cancelled
    })
}

pub(crate) fn undo_title(ticket: &Ticket) -> String {
    format!("Undo: {}", ticket.title)
        .chars()
        .take(200)
        .collect()
}

fn undo(state: &State, ticket: &Ticket) -> UndoState {
    let (available, reason, filed) = if let Some(revert) = revert_of(state, ticket) {
        (false, None, Some(revert.id.to_string()))
    } else if ticket.state == TicketState::Done && ticket.merged_commit.is_some() {
        (true, None, None)
    } else {
        (
            false,
            Some("Only published work can be taken back.".to_string()),
            None,
        )
    };
    UndoState {
        available,
        reason,
        filed,
    }
}

fn stage_sentence(stage: &str) -> &'static str {
    match stage {
        "asked" => "Waiting to be started.",
        "writing" => "Being built.",
        "checking" => "Being checked.",
        "reviewing" => "Being reviewed.",
        "published" => "Published.",
        "needs_you" => "Waiting for you.",
        "stuck" => "Stuck. It needs you.",
        _ => "Cancelled.",
    }
}

fn timeline(
    app: &App,
    state: &State,
    ticket: &TicketId,
    runs: &[&Run],
) -> Result<Vec<TimelineEntry>, ApiError> {
    let mut streams = vec![format!("ticket/{ticket}")];
    for run in runs {
        streams.push(format!("run/{}", run.id));
    }
    streams.extend(
        state
            .attempts()
            .values()
            .filter(|a| a.ticket.as_ref() == Some(ticket))
            .map(|a| format!("attempt/{}", a.id)),
    );
    let mut events = events_of(app, streams, HISTORY)?;
    events.reverse();
    Ok(events
        .iter()
        .map(|e| {
            let text = |k: &str| {
                e.event
                    .payload
                    .get(k)
                    .and_then(Value::as_str)
                    .map(str::to_string)
            };
            TimelineEntry {
                seq: e.seq,
                at: time(e.event.at),
                actor: actor(state, &e.event.actor),
                sentence: sentence(&e.event.kind),
                step: text("step"),
                attempt: e
                    .event
                    .stream
                    .strip_prefix("attempt/")
                    .map(str::to_string)
                    .or_else(|| text("attempt")),
            }
        })
        .collect())
}

pub fn detail(app: &App, state: &State, ticket: &Ticket) -> Result<TicketDetail, ApiError> {
    let s = summary(app, state, ticket)?;
    let runs: Vec<&Run> = state
        .runs()
        .values()
        .filter(|r| r.ticket.as_ref() == Some(&ticket.id))
        .collect();
    let attempts = state
        .attempts()
        .values()
        .filter(|a| a.ticket.as_ref() == Some(&ticket.id))
        .map(|a| attempt(app, state, a))
        .collect::<Result<Vec<_>, _>>()?;
    let needs_you = crate::handlers::needs::items(app, state)?
        .into_iter()
        .filter(|n| n.ticket.as_deref() == Some(s.id.as_str()))
        .collect();
    Ok(TicketDetail {
        stage_sentence: stage_sentence(&s.stage).to_string(),
        id: s.id,
        project: s.project,
        project_name: s.project_name,
        kind: s.kind,
        title: s.title,
        stage: s.stage,
        column: s.column,
        effort: s.effort,
        who: s.who,
        since: s.since,
        note: s.note,
        waiting_on_you: s.waiting_on_you,
        published_at: s.published_at,
        body: ticket.body.clone(),
        plain_summary: Some(ticket.plain_summary.clone()).filter(|p| !p.is_empty()),
        timeline: timeline(app, state, &ticket.id, &runs)?,
        attempts,
        cost: cost(ticket.cost, ticket.cost_unknown == 0),
        merged_commit: ticket.merged_commit.as_ref().map(ToString::to_string),
        criteria: criteria(ticket),
        try_it: None,
        undo: undo(state, ticket),
        needs_you,
        deps: ticket.deps.iter().map(ToString::to_string).collect(),
        run: ticket.run.as_ref().map(ToString::to_string),
    })
}

pub(crate) fn run_state(state: RunState) -> String {
    format!("{state:?}").to_lowercase()
}

pub(crate) fn pipeline_name(pipeline: &PipelineRef) -> String {
    match pipeline {
        PipelineRef::Change => "change".to_string(),
        PipelineRef::Task => "task".to_string(),
        PipelineRef::Custom(id) => id.to_string(),
    }
}

pub(crate) fn run_summary(run: &Run) -> RunSummary {
    RunSummary {
        id: run.id.to_string(),
        project: run.project.to_string(),
        pipeline: pipeline_name(&run.pipeline),
        ticket: run.ticket.as_ref().map(ToString::to_string),
        state: run_state(run.state),
        started_at: Some(time(run.created)),
        ended_at: run.finished.map(time),
    }
}

pub(crate) fn step_summary(run: &Run, step: &Step) -> StepSummary {
    let executor = match step.executor() {
        Executor::Agent(role) => format!("{role:?}").to_lowercase(),
        other @ (Executor::Command
        | Executor::Gates
        | Executor::Review
        | Executor::Merge
        | Executor::Approval
        | Executor::Publish
        | Executor::Probe) => format!("{other:?}").to_lowercase(),
    };
    StepSummary {
        id: step.id.to_string(),
        run: run.id.to_string(),
        ticket: run.ticket.as_ref().map(ToString::to_string),
        name: step.name.to_string(),
        executor,
        state: format!("{:?}", step.state).to_lowercase(),
        needs: step.needs.iter().map(ToString::to_string).collect(),
        attempts: step.attempts.iter().map(ToString::to_string).collect(),
    }
}

/// The records one event is about.
#[derive(Default)]
pub struct About {
    pub project: Option<ProjectId>,
    pub ticket: Option<TicketId>,
    pub run: Option<RunId>,
    pub step: Option<StepId>,
    pub attempt: Option<AttemptId>,
}

/// Reads the ids from an event's stream and payload, and fills in the ones they belong to.
pub fn about(state: &State, stream: &str, payload: &Value) -> About {
    let mut about = About::default();
    let text = |key: &str| payload.get(key).and_then(Value::as_str);
    about.step = text("step").and_then(|t| StepId::parse(t).ok());
    about.attempt = text("attempt").and_then(|t| AttemptId::parse(t).ok());
    match stream.split_once('/') {
        Some(("project", id)) => about.project = ProjectId::parse(id).ok(),
        Some(("ticket", id)) => about.ticket = TicketId::parse(id).ok(),
        Some(("run", id)) => about.run = RunId::parse(id).ok(),
        Some(("attempt", id)) => about.attempt = AttemptId::parse(id).ok(),
        Some(_) | None => {}
    }
    if let Some(a) = about.attempt.and_then(|id| state.attempt(&id)) {
        about.step = Some(a.step);
        about.run = Some(a.run);
        about.ticket = a.ticket.clone();
        about.project = Some(a.project.clone());
    }
    if let Some(run) = about.run.and_then(|id| state.run(&id)) {
        about.ticket = about.ticket.or_else(|| run.ticket.clone());
        about.project = Some(run.project.clone());
    }
    if about.project.is_none() {
        about.project = about
            .ticket
            .as_ref()
            .and_then(|t| state.ticket(t))
            .map(|t| t.project.clone());
    }
    about
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l27_a_cost_says_at_least_only_when_part_of_it_was_never_said() {
        let part = serde_json::to_value(cost(Micros::from_micros(5), false)).unwrap();
        assert_eq!(part["at_least"], serde_json::Value::Bool(true));
        let all = serde_json::to_value(cost(Micros::from_micros(5), true)).unwrap();
        assert!(all.get("at_least").is_none());
    }
}
