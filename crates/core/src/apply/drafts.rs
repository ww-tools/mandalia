//! Work without a ticket (spec 11 sections 4.2 and 4.3, spec 12 section 4): the runs that
//! draft requests and set projects up, and the commands on drafts. A run is an agent step and
//! then a probe of the commands it proposed. It obeys pause, budget holds and limits like
//! other agent work, goes before most of it because a person waits, and never merges.

use super::runs::{self, NewStep};
use super::tickets::{Created, create_ticket};
use super::{Handled, onboard, refuse};
use crate::command::{
    DraftInput, NewTicket, PROBE_COMMANDS, ProbeAnswer, ProbeRow, RefusalCode, Reply, Report,
};
use crate::manifest::Env;
use crate::model::attempt::{EnvDetail, Outcome, WorkDetail};
use crate::model::draft::{DRAFT_TEXT_MOST, Draft, DraftState, Drafted, PendingDraft, Round};
use crate::model::event::{Actor, EventKind};
use crate::model::run::{Run, Step, StepSpec, StepState};
use crate::model::ticket::{KindName, TicketState, ticket_fingerprint};
use crate::output::{AgentOutput, Criterion, DraftRequest, IntakeOutput, Question};
use crate::pipeline::Facts;
use crate::state::State;
use crate::time::Time;
use crate::types::{CommitSha, DraftId, PipelineRef, ProjectId, Role, RunId, StepId, TicketId};
use serde_json::json;

/// The most of the earlier rounds that goes along with a change, in bytes.
const CONTEXT_MOST: usize = 4_000;

pub(crate) const DRAFT: &str = "draft";
pub(crate) const ONBOARD: &str = "onboard";

/// True for the runs that work for a person who is looking at the screen.
pub(crate) fn is_waited_for(run: &Run) -> bool {
    matches!(&run.pipeline, PipelineRef::Custom(id) if id.as_str() == DRAFT || id.as_str() == ONBOARD)
}

/// A run for `project` whose first step is an agent of `role`.
pub(super) fn start_run(
    state: &mut State,
    project: &ProjectId,
    pipeline: &str,
    role: Role,
    now: Time,
) -> Option<RunId> {
    let pipeline = PipelineRef::parse(pipeline).ok()?;
    let run = runs::new_run(
        state,
        project,
        pipeline,
        None,
        crate::model::run::Trigger::Manual,
        now,
    )?;
    append_agent(state, &run, role, Vec::new(), now)?;
    Some(run)
}

/// An agent step; `refused` is what was wrong with the last result, said in its brief.
fn append_agent(
    state: &mut State,
    run: &RunId,
    role: Role,
    refused: Vec<String>,
    now: Time,
) -> Option<()> {
    let name = if role == Role::Intake {
        "intake"
    } else {
        "onboard"
    };
    let spec = StepSpec::Agent {
        role,
        rework: None,
        conflict_resolution: false,
        brief: None,
    };
    let new = NewStep::new(name, spec, crate::types::Profile::Standard)?;
    let id = runs::append_step(state, run, new, now)?;
    if let Some(step) = state.step_mut(&id) {
        step.handed_back = refused;
    }
    Some(())
}

fn say(state: &mut State, id: DraftId, kind: EventKind, actor: Actor, now: Time) {
    state.emit(&format!("draft/{id}"), kind, json!({}), actor, now);
}

/// Moves a draft to `to` and says so.
fn settle_draft(state: &mut State, id: DraftId, to: DraftState, now: Time) {
    let kind = match &to {
        DraftState::Drafting { .. } => EventKind::DraftRevised,
        DraftState::Ready { .. } => EventKind::DraftReady,
        DraftState::Question { .. } => EventKind::DraftQuestion,
        DraftState::Failed { .. } => EventKind::DraftFailed,
        DraftState::Started { .. } => EventKind::DraftStarted,
        DraftState::Dropped => EventKind::DraftDropped,
    };
    let Some(draft) = state.draft_mut(&id) else {
        return;
    };
    draft.state = to;
    draft.changed_at = now;
    let by_person = matches!(
        kind,
        EventKind::DraftStarted | EventKind::DraftDropped | EventKind::DraftRevised
    );
    let actor = if by_person {
        Actor::Person
    } else {
        Actor::Kernel
    };
    say(state, id, kind, actor, now);
}

fn checked_text(text: &str) -> Result<(), crate::command::Refusal> {
    if text.trim().is_empty() || text.chars().count() > DRAFT_TEXT_MOST {
        return refuse(
            RefusalCode::InvalidRequest,
            format!("say what you want, in at most {DRAFT_TEXT_MOST} characters"),
        );
    }
    Ok(())
}

pub(super) fn create(state: &mut State, project: &ProjectId, text: &str, now: Time) -> Handled {
    if state.active_project(project).is_none() {
        return refuse(RefusalCode::UnknownProject, format!("no project {project}"));
    }
    checked_text(text)?;
    let Some(run) = start_run(state, project, DRAFT, Role::Intake, now) else {
        return refuse(RefusalCode::Inconsistent, "the run could not be made");
    };
    let id = state.meta_mut().counters.take_draft();
    state.put_draft(
        id,
        Draft {
            id,
            project: project.clone(),
            text: text.to_string(),
            earlier: Vec::new(),
            state: DraftState::Drafting { pending: None },
            created_at: now,
            changed_at: now,
            run,
        },
    );
    say(state, id, EventKind::DraftCreated, Actor::Person, now);
    Ok(Reply::Drafted(id))
}

/// A draft a person can still change or start.
fn open_draft(state: &State, id: DraftId) -> Result<&Draft, crate::command::Refusal> {
    let Some(draft) = state.draft(&id) else {
        return refuse(RefusalCode::UnknownDraft, format!("no draft {id}"));
    };
    match draft.state {
        DraftState::Started { .. } | DraftState::Dropped => refuse(
            RefusalCode::WrongState,
            format!("draft {id} is already over"),
        ),
        DraftState::Drafting { .. }
        | DraftState::Ready { .. }
        | DraftState::Question { .. }
        | DraftState::Failed { .. } => Ok(draft),
    }
}

/// What came back for the last text, in words the planner can use.
fn came_back(state: &DraftState) -> String {
    match state {
        DraftState::Ready { requests, .. } if requests.is_empty() => {
            "Nothing new: it repeats a request that is already open.".to_string()
        }
        DraftState::Ready { requests, .. } => {
            let titles: Vec<&str> = requests.iter().map(|d| d.request.title.as_str()).collect();
            format!("A draft of: {}.", titles.join("; "))
        }
        DraftState::Question { questions } => {
            let asked: Vec<String> = questions
                .iter()
                .map(|q| format!("{} ({})", q.text, q.options.join(" / ")))
                .collect();
            format!("Questions: {}", asked.join(" "))
        }
        DraftState::Failed { reason } => format!("Nothing, because: {reason}"),
        DraftState::Drafting { .. } | DraftState::Started { .. } | DraftState::Dropped => {
            String::new()
        }
    }
}

pub(super) fn revise(state: &mut State, id: DraftId, text: &str, now: Time) -> Handled {
    let draft = open_draft(state, id)?;
    checked_text(text)?;
    let (project, old_run) = (draft.project.clone(), draft.run);
    if state.active_project(&project).is_none() {
        return refuse(RefusalCode::UnknownProject, format!("no project {project}"));
    }
    let mut came_back = came_back(&draft.state);
    if came_back.is_empty() {
        // Changed again before anything came: what was said last still stands.
        let last = draft.earlier.last();
        came_back = last.map(|r| r.came_back.clone()).unwrap_or_default();
    }
    let round = Round {
        text: draft.text.clone(),
        came_back,
    };
    let Some(run) = start_run(state, &project, DRAFT, Role::Intake, now) else {
        return refuse(RefusalCode::Inconsistent, "the run could not be made");
    };
    if let Some(draft) = state.draft_mut(&id) {
        draft.earlier.push(round);
        // A brief takes only the end of the earlier rounds: older ones are not kept.
        while draft.earlier.len() > 1
            && draft.earlier[1..]
                .iter()
                .map(|r| r.text.len())
                .sum::<usize>()
                >= CONTEXT_MOST
        {
            draft.earlier.remove(0);
        }
        draft.text = text.to_string();
        draft.run = run;
    }
    // The draft no longer names the old run, so its end says nothing about the draft.
    runs::cancel_run(state, &old_run, now);
    settle_draft(state, id, DraftState::Drafting { pending: None }, now);
    Ok(Reply::Done)
}

pub(super) fn discard(state: &mut State, id: DraftId, now: Time) -> Handled {
    let run = open_draft(state, id)?.run;
    settle_draft(state, id, DraftState::Dropped, now);
    runs::cancel_run(state, &run, now);
    Ok(Reply::Done)
}

/// The ticket a drafted request becomes, waiting for the tickets `made` for the earlier ones.
pub(crate) fn request_ticket(
    project: &ProjectId,
    request: &DraftRequest,
    made: &[TicketId],
) -> NewTicket {
    let mut new = NewTicket::change(project.clone(), &request.title, request.criteria.clone());
    new.body = request.body.clone();
    new.plain_summary = request.plain_summary.clone();
    new.profile = request.profile;
    new.deps = request
        .after
        .iter()
        .filter_map(|after| made.get(*after).cloned())
        .collect();
    new
}

/// Files every request of a ready draft, or none.
pub(super) fn start(state: &mut State, id: DraftId, now: Time) -> Handled {
    let draft = open_draft(state, id)?;
    let project = draft.project.clone();
    let requests = match &draft.state {
        DraftState::Ready { requests, .. } if !requests.is_empty() => requests.clone(),
        DraftState::Ready { .. }
        | DraftState::Drafting { .. }
        | DraftState::Question { .. }
        | DraftState::Failed { .. }
        | DraftState::Started { .. }
        | DraftState::Dropped => {
            return refuse(RefusalCode::WrongState, "there is nothing to start yet");
        }
    };
    // All or none: the tickets are made on a copy, which takes the state's place only whole.
    let mut trial = state.clone();
    let (mut made, mut created, mut duplicates) = (Vec::new(), Vec::new(), Vec::new());
    for drafted in &requests {
        let mut new = request_ticket(&project, &drafted.request, &made);
        let still_open = drafted.also_after.iter().filter(|t| {
            trial
                .ticket(t)
                .is_some_and(|t| t.state != TicketState::Cancelled)
        });
        new.deps.extend(still_open.cloned().collect::<Vec<_>>());
        match create_ticket(&mut trial, new, now)? {
            Created::New(ticket) => {
                created.push(ticket.clone());
                made.push(ticket);
            }
            Created::Duplicate(ticket) => {
                duplicates.push(ticket.clone());
                made.push(ticket);
            }
        }
    }
    settle_draft(&mut trial, id, DraftState::Started { tickets: made }, now);
    *state = trial;
    Ok(Reply::Imported {
        created,
        duplicates,
    })
}

/// What the runner's brief says about the draft a run is for.
pub(crate) fn brief_input(state: &State, run: &RunId) -> Option<DraftInput> {
    let draft = state.drafts().values().find(|d| &d.run == run)?;
    let mut last_round = String::new();
    if let Some(last) = draft.earlier.last() {
        // The first words too: a change is often only an answer to a question.
        for round in &draft.earlier {
            last_round.push_str(&format!("They wrote before: {}\n", round.text));
        }
        if !last.came_back.is_empty() {
            last_round.push_str(&format!("What came back: {}", last.came_back));
        }
    }
    let mut from = last_round.len().saturating_sub(CONTEXT_MOST);
    while !last_round.is_char_boundary(from) {
        from += 1;
    }
    Some(DraftInput {
        text: draft.text.clone(),
        last_round: last_round.split_off(from),
    })
}

// ------------------------------------------------------------- what follows a step

/// Decides what follows a step of a run without a ticket. False when the run is not one of
/// these, so that the project pipeline's rules apply.
pub(crate) fn decide(
    state: &mut State,
    step: &Step,
    outcome: &Outcome,
    facts: &Facts,
    now: Time,
) -> bool {
    let Some(run) = state.run(&step.run) else {
        return false;
    };
    if !is_waited_for(run) {
        return false;
    }
    match outcome {
        Outcome::Ok => succeeded(state, step, facts, now),
        Outcome::Work(detail) => failed_work(state, step, *detail, facts, now),
        Outcome::Conflict | Outcome::Environment(_) | Outcome::Budget | Outcome::Blocked(_) => {}
    }
    true
}

fn set_step(state: &mut State, step: &Step, to: StepState) {
    if let Some(s) = state.step_mut(&step.id) {
        s.state = to;
        s.env_failures_in_row = 0;
    }
}

fn succeeded(state: &mut State, step: &Step, facts: &Facts, now: Time) {
    set_step(state, step, StepState::Succeeded);
    let result = facts.agent().and_then(|a| a.result.clone());
    match (&step.spec, result) {
        (StepSpec::Probe { .. }, _) => {
            if let Some(Report::Probe(_)) = &facts.report {
                probed(state, step, now);
            }
        }
        (_, Some(AgentOutput::Intake(o))) => drafted(state, step, o, now),
        (_, Some(AgentOutput::Onboard(o))) => onboard::proposed(state, step, o, now),
        (_, _) => {}
    }
    runs::settle_run(state, &step.run, now);
}

fn probed(state: &mut State, step: &Step, now: Time) {
    if draft_of(state, &step.run).is_some() {
        draft_probed(state, step, now);
    } else {
        onboard::probed(state, step, now);
    }
}

/// A refused result that was already handed back once, or a step out of tries.
fn failed_work(state: &mut State, step: &Step, detail: WorkDetail, facts: &Facts, now: Time) {
    let refused = detail == WorkDetail::NoResult
        && !step.handed_back.is_empty()
        && facts.agent().is_some_and(|a| {
            a.end == crate::command::AgentEnd::Finished
                && !super::reports::refusal_reasons(state, step, a).is_empty()
        });
    let failures = state.run(&step.run).map_or(0, |run| {
        run.steps
            .iter()
            .filter_map(|s| state.step(s))
            .flat_map(|s| &s.attempts)
            .filter_map(|a| state.attempt(a))
            .filter(|a| !a.handed_back && a.outcome().is_some_and(Outcome::counts_as_work_failure))
            .count()
    });
    if !refused && failures < state.policy().escalation.park_at as usize {
        return;
    }
    set_step(state, step, StepState::Failed);
    match draft_of(state, &step.run) {
        Some(id) if refused => ask_the_person(state, id, now),
        Some(id) => {
            let reason = "The planner could not finish the draft. You can try again.".to_string();
            settle_draft(state, id, DraftState::Failed { reason }, now);
        }
        None => onboard::fail(
            state,
            &step.run,
            "The project could not be read well enough to propose how to check it.",
            now,
        ),
    }
    runs::skip_dependents(state, &step.run);
    runs::settle_run(state, &step.run, now);
}

/// A step that failed for reasons outside the work as often as is allowed: what the person
/// waits for has failed. What they wrote is kept, and they can try again.
pub(super) fn give_up(state: &mut State, step_id: &StepId, detail: EnvDetail, now: Time) {
    let Some(step) = state.step(step_id).cloned() else {
        return;
    };
    set_step(state, &step, StepState::Failed);
    let what = if detail == EnvDetail::CredentialRejected {
        "The AI account did not accept its sign-in, even after several tries. Check the \
         sign-in, then try again."
    } else {
        "Something went wrong outside your project, even after several tries. You can try \
         again."
    };
    match draft_of(state, &step.run) {
        Some(id) => {
            let reason = format!("{what} What you wrote is kept.");
            settle_draft(state, id, DraftState::Failed { reason }, now);
        }
        None => onboard::fail(state, &step.run, what, now),
    }
    runs::skip_dependents(state, &step.run);
    runs::settle_run(state, &step.run, now);
}

/// The second refusal: only the person can settle what was meant.
fn ask_the_person(state: &mut State, id: DraftId, now: Time) {
    let question = Question {
        text: "I could not turn this into a request the factory can check. What should I do?"
            .to_string(),
        options: vec![
            "I will say how I would tell that it worked".to_string(),
            "I will ask for something smaller".to_string(),
        ],
        recommended: 0,
        reversible: true,
        effects: vec![
            "The next draft checks what you describe.".to_string(),
            "The next draft covers only that part.".to_string(),
        ],
    };
    let to = DraftState::Question {
        questions: vec![question],
    };
    settle_draft(state, id, to, now);
}

/// The draft a run is working on now.
fn draft_of(state: &State, run: &RunId) -> Option<DraftId> {
    state
        .drafts()
        .values()
        .find(|d| &d.run == run && d.is_drafting())
        .map(|d| d.id)
}

fn drafted(state: &mut State, step: &Step, output: IntakeOutput, now: Time) {
    let Some(id) = draft_of(state, &step.run) else {
        return;
    };
    let requests = match output {
        IntakeOutput::Ask { questions } => {
            return settle_draft(state, id, DraftState::Question { questions }, now);
        }
        IntakeOutput::Draft { requests } => requests,
    };
    let Some(project) = state.draft(&id).map(|d| d.project.clone()) else {
        return;
    };
    let pending = without_duplicates(state, &project, requests);
    if let Some(draft) = state.draft_mut(&id) {
        draft.state = DraftState::Drafting {
            pending: Some(pending),
        };
    }
    try_commands(state, step, id, now);
}

/// Drops each request that repeats an open one; what waited for it waits for that one.
fn without_duplicates(
    state: &State,
    project: &ProjectId,
    requests: Vec<DraftRequest>,
) -> PendingDraft {
    let mut kept: Vec<Drafted> = Vec::new();
    let mut duplicate_of = None;
    // Where each proposed request went: its place in `kept`, or the open request it repeats.
    let mut went: Vec<Result<usize, TicketId>> = Vec::new();
    for mut request in requests {
        let fingerprint = ticket_fingerprint(&request.title, project, KindName::Change);
        let open = state.tickets().values().find(|t| {
            &t.project == project && !t.state.is_closed() && t.fingerprint == fingerprint
        });
        if let Some(open) = open {
            duplicate_of.get_or_insert_with(|| open.id.clone());
            went.push(Err(open.id.clone()));
            continue;
        }
        let (mut after, mut also_after) = (Vec::new(), Vec::new());
        for earlier in &request.after {
            match went.get(*earlier) {
                Some(Ok(place)) => after.push(*place),
                Some(Err(ticket)) => also_after.push(ticket.clone()),
                None => {}
            }
        }
        request.after = after;
        went.push(Ok(kept.len()));
        kept.push(Drafted {
            request,
            also_after,
        });
    }
    PendingDraft {
        requests: kept,
        duplicate_of,
    }
}

/// The distinct commands behind the "done when" lines of the requests.
pub(super) fn commands_of<'a>(requests: impl Iterator<Item = &'a DraftRequest>) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    requests
        .flat_map(|r| &r.criteria)
        .filter_map(|c| match c {
            Criterion::Command { run, .. } => Some(run),
            Criterion::Test { .. } | Criterion::Artifact { .. } | Criterion::Judgement { .. } => {
                None
            }
        })
        .filter(|run| seen.insert(run.as_str()))
        .cloned()
        .collect()
}

/// Every row the probes of a run have answered.
pub(super) fn rows_of(state: &State, run: &RunId) -> Vec<ProbeRow> {
    state
        .run(run)
        .into_iter()
        .flat_map(|r| &r.steps)
        .filter_map(|s| state.step(s))
        .filter(|s| s.state == StepState::Succeeded)
        .flat_map(|s| s.probed.iter().cloned())
        .collect()
}

/// Appends a probe for the commands that have no answer yet, as many as one probe takes.
/// False when there is nothing left to try.
pub(super) fn probe_rest(
    state: &mut State,
    after: &Step,
    env: Env,
    commands: &[String],
    now: Time,
) -> bool {
    let rows = rows_of(state, &after.run);
    let rest: Vec<String> = commands
        .iter()
        .filter(|c| !rows.iter().any(|r| !r.setup && &r.run == *c))
        .cloned()
        .collect();
    let set_up_done = env.setup.is_empty() || rows.iter().any(|r| r.setup);
    if rest.is_empty() && set_up_done {
        return false;
    }
    let chunk = rest.into_iter().take(PROBE_COMMANDS).collect();
    let at = state
        .run(&after.run)
        .and_then(|r| state.project(&r.project))
        .and_then(|p| p.main.clone())
        .unwrap_or_else(CommitSha::zero);
    let Some(mut new) = runs::probe_step(at, env, chunk) else {
        return false;
    };
    new.needs = vec![after.id];
    runs::append_step(state, &after.run, new, now).is_some()
}

/// The environment of the project a run works on.
fn env_of(state: &State, run: &RunId) -> Option<Env> {
    state.run(run).map(|r| r.manifest.env.clone())
}

/// Probes the pending draft's commands; with none left the draft is ready.
fn try_commands(state: &mut State, step: &Step, id: DraftId, now: Time) {
    let Some(DraftState::Drafting {
        pending: Some(pending),
    }) = state.draft(&id).map(|d| d.state.clone())
    else {
        return;
    };
    let commands = commands_of(pending.requests.iter().map(|d| &d.request));
    // Nothing to set up for a draft with no command to try.
    let more = !commands.is_empty()
        && env_of(state, &step.run).is_some_and(|env| probe_rest(state, step, env, &commands, now));
    if !more {
        let to = DraftState::Ready {
            requests: pending.requests,
            duplicate_of: pending.duplicate_of,
        };
        settle_draft(state, id, to, now);
    }
}

/// Why no command of a draft could be judged, when the fault is the project's and not the
/// planner's: it could not be made ready, or its container image cannot be used here.
fn not_ready(rows: &[ProbeRow]) -> Option<String> {
    if rows
        .iter()
        .any(|r| r.setup && r.answer != ProbeAnswer::Passed)
    {
        return Some(
            "A step that gets the project ready failed, so nothing could be tried. Check how \
             the project is set up, then try again."
                .to_string(),
        );
    }
    onboard::image_missing(rows).then(|| {
        "The set of tools this project needs cannot be used on this computer, so nothing could \
         be tried."
            .to_string()
    })
}

/// True when the planner was already given this draft again because a command could not run:
/// the step made for that carries the reasons from its start. A step whose result was refused
/// for its form carries them too, and has the attempt that was handed back.
fn gone_back(state: &State, run: &RunId) -> bool {
    let form = |s: &Step| {
        s.attempts
            .iter()
            .any(|a| state.attempt(a).is_some_and(|a| a.handed_back))
    };
    state.run(run).is_some_and(|r| {
        r.steps
            .iter()
            .filter_map(|s| state.step(s))
            .any(|s| !s.handed_back.is_empty() && !form(s))
    })
}

/// A command that cannot run goes back to the planner once; after that the person is asked.
fn draft_probed(state: &mut State, step: &Step, now: Time) {
    let Some(id) = draft_of(state, &step.run) else {
        return;
    };
    let rows = rows_of(state, &step.run);
    if let Some(reason) = not_ready(&rows) {
        return settle_draft(state, id, DraftState::Failed { reason }, now);
    }
    let mut reasons: Vec<String> = rows
        .iter()
        .filter_map(|row| match &row.answer {
            ProbeAnswer::CouldNotRun { reason } => Some(format!(
                "the command \"{}\" cannot run in this project: {reason}",
                row.run
            )),
            ProbeAnswer::Passed | ProbeAnswer::Failed { .. } => None,
        })
        .collect();
    if reasons.is_empty() {
        return try_commands(state, step, id, now);
    }
    crate::output::shorten(&mut reasons);
    if gone_back(state, &step.run) {
        return ask_the_person(state, id, now);
    }
    if let Some(draft) = state.draft_mut(&id) {
        draft.state = DraftState::Drafting { pending: None };
    }
    // The new planner's commands are tried anew.
    let steps = state.run(&step.run).map(|r| r.steps.clone());
    for old in steps.unwrap_or_default() {
        if let Some(s) = state.step_mut(&old)
            && !s.probed.is_empty()
        {
            s.state = StepState::Skipped;
        }
    }
    let _ = append_agent(state, &step.run, Role::Intake, reasons, now);
}

/// A run ended: whatever still waits for it has failed.
pub(crate) fn run_ended(state: &mut State, run: &RunId, now: Time) {
    let reason = "The work was stopped before it finished.";
    if let Some(id) = draft_of(state, run) {
        let to = DraftState::Failed {
            reason: reason.to_string(),
        };
        settle_draft(state, id, to, now);
    }
    onboard::fail(state, run, reason, now);
}

/// Forgets the drafts and the setting up of a project that is no longer used.
pub(super) fn forget_project(state: &mut State, project: &ProjectId, now: Time) {
    let drafts: Vec<(DraftId, RunId)> = state
        .drafts()
        .values()
        .filter(|d| &d.project == project)
        .map(|d| (d.id, d.run))
        .collect();
    for (id, run) in drafts {
        state.remove_draft(&id);
        runs::cancel_run(state, &run, now);
    }
    if let Some(run) = state.remove_onboarding(project).map(|o| o.run) {
        runs::cancel_run(state, &run, now);
    }
}
