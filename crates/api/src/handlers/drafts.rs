//! The two things a person waits for before there is a request: a draft made from what they
//! typed, and the proposal of how a project is checked.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::types::*;
use crate::views::{summary, time};
use domain::command::{Command, ProbeAnswer, RefusalCode, Reply};
use domain::model::draft::{DRAFT_TEXT_MOST, Draft, DraftState, Drafted, OnboardState, Proposal};
use domain::model::infra::Project as Record;
use domain::output::{CheckKind, Criterion, Question};
use domain::state::State;
use domain::types::{DraftId, Profile, ProjectId, TicketId};

fn no_draft() -> ApiError {
    ApiError::not_found("There is no such draft.")
}

fn draft_id(call: &mut Call) -> Result<DraftId, ApiError> {
    let id = call.id("id", "draft", |t| DraftId::parse(t).ok())?;
    call.concerns("draft", id);
    Ok(id)
}

fn words(text: &str) -> Result<(), ApiError> {
    if text.trim().is_empty() {
        return Err(ApiError::invalid(&[(
            "text".to_string(),
            "This is needed.".to_string(),
        )]));
    }
    if text.chars().count() > DRAFT_TEXT_MOST {
        return Err(ApiError::too_large());
    }
    Ok(())
}

fn done_when(criterion: &Criterion) -> DoneWhen {
    let (sentence, kind, text) = match criterion {
        Criterion::Command { run, says } => (says, "command", run),
        Criterion::Test { selector, says, .. } => (says, "test", selector),
        Criterion::Artifact { name, shows } => (shows, "artifact", name),
        Criterion::Judgement { text } => (text, "judgement", text),
    };
    DoneWhen {
        sentence: sentence.clone(),
        detail: CheckDetail {
            kind: kind.to_string(),
            text: text.clone(),
        },
    }
}

fn request_view(order: usize, drafted: &Drafted) -> DraftRequestView {
    let request = &drafted.request;
    DraftRequestView {
        order: order as u64 + 1,
        title: request.title.clone(),
        summary: request.plain_summary.clone(),
        done_when: request.criteria.iter().map(done_when).collect(),
        effort: match request.profile {
            Profile::Small => "small",
            Profile::Standard => "standard",
            Profile::Large => "large",
        }
        .to_string(),
    }
}

/// A choice is named by its position.
fn question_view(draft: DraftId, at: usize, question: &Question) -> DraftQuestionView {
    let options = question.options.iter().enumerate();
    DraftQuestionView {
        id: format!("{draft}.{at}"),
        text: question.text.clone(),
        options: options
            .map(|(i, label)| ChoiceView {
                id: i.to_string(),
                label: label.clone(),
                effect: question.effects.get(i).cloned(),
            })
            .collect(),
        recommended: question.recommended.to_string(),
    }
}

/// A draft that was started or thrown away is gone.
fn draft_view(state: &State, draft: &Draft) -> Result<DraftView, ApiError> {
    let mut view = DraftView {
        id: draft.id.to_string(),
        project: draft.project.to_string(),
        text: draft.text.clone(),
        created_at: time(draft.created_at),
        state: String::new(),
        requests: None,
        duplicate_of: None,
        questions: None,
        error: None,
    };
    let name = match &draft.state {
        DraftState::Drafting { .. } => "drafting",
        DraftState::Ready {
            requests,
            duplicate_of,
        } => {
            let all = requests.iter().enumerate();
            view.requests = Some(all.map(|(i, d)| request_view(i, d)).collect());
            let repeated = duplicate_of.as_ref().and_then(|t| state.ticket(t));
            view.duplicate_of = Some(repeated.map(|t| RepeatedView {
                ticket: t.id.to_string(),
                title: t.title.clone(),
            }));
            "ready"
        }
        DraftState::Question { questions } => {
            let all = questions.iter().enumerate();
            view.questions = Some(all.map(|(i, q)| question_view(draft.id, i, q)).collect());
            "question"
        }
        DraftState::Failed { reason } => {
            view.error = Some(plain_error("draft_failed", reason));
            "failed"
        }
        DraftState::Started { .. } | DraftState::Dropped => return Err(no_draft()),
    };
    view.state = name.to_string();
    Ok(view)
}

fn plain_error(code: &str, reason: &str) -> ErrorBody {
    ErrorBody {
        code: code.to_string(),
        message: reason.to_string(),
        problems: None,
        ticket: None,
        run: None,
        step: None,
        attempt: None,
    }
}

fn answer_draft(app: &App, call: &mut Call, id: DraftId) -> Result<Answer, ApiError> {
    call.concerns("draft", id);
    let state = app.state();
    let draft = state.draft(&id).ok_or_else(no_draft)?;
    Answer::json(&draft_view(&state, draft)?)
}

/// Sends a command about one draft. A draft that is over is not there any more; the command
/// goes first, so that a repeat of the request that ended it gets its first answer. `early` is
/// what a draft that is not far enough for the command is told.
fn on_draft(
    app: &App,
    call: &mut Call,
    id: DraftId,
    command: Command,
    early: &str,
) -> Result<Reply, ApiError> {
    match app.send(call, command)? {
        Reply::Refused(refusal) | Reply::Late(refusal) => {
            let over = app.state().draft(&id).is_some_and(|d| {
                matches!(d.state, DraftState::Started { .. } | DraftState::Dropped)
            });
            Err(if refusal.code != RefusalCode::WrongState {
                ApiError::from(&refusal)
            } else if over {
                no_draft()
            } else {
                ApiError::conflict(early)
            })
        }
        reply @ (Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::RunStarted(_)
        | Reply::Drafted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Cancellations(_)) => Ok(reply),
    }
}

const NOTHING_TO_START: &str = "There is nothing to start yet.";

pub(crate) fn create(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: CreateDraftBody = call.json()?;
    let project = ProjectId::parse(&body.project)
        .map_err(|_| ApiError::bad_request("That project id is not written right."))?;
    words(&body.text)?;
    let command = Command::CreateDraft {
        project,
        text: body.text,
    };
    match app.submit(call, command)? {
        Reply::Drafted(id) => answer_draft(app, call, id),
        Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::RunStarted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Cancellations(_)
        | Reply::Late(_)
        | Reply::Refused(_) => Err(ApiError::server("The draft was not made.")),
    }
}

pub(crate) fn one(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = draft_id(call)?;
    answer_draft(app, call, id)
}

pub(crate) fn revise(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = draft_id(call)?;
    let body: ReviseDraftBody = call.json()?;
    words(&body.text)?;
    let command = Command::ReviseDraft {
        draft: id,
        text: body.text,
    };
    on_draft(app, call, id, command, NOTHING_TO_START)?;
    answer_draft(app, call, id)
}

pub(crate) fn start(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = draft_id(call)?;
    let command = Command::StartDraft { draft: id };
    let reply = on_draft(app, call, id, command, NOTHING_TO_START)?;
    let Reply::Imported {
        created,
        mut duplicates,
    } = reply
    else {
        return Err(ApiError::server("The requests were not filed."));
    };
    // Two parts of one draft can be the same: that is not a request that was open before.
    duplicates.sort();
    duplicates.dedup();
    duplicates.retain(|t| !created.contains(t));
    let state = app.state();
    let mut summaries = |ids: &[TicketId]| {
        ids.iter()
            .map(|id| {
                call.concerns("ticket", id);
                summary(app, &state, crate::handlers::tickets::find(&state, id)?)
            })
            .collect::<Result<Vec<_>, ApiError>>()
    };
    Answer::json(&StartDraftResponse {
        tickets: summaries(&created)?,
        duplicates: summaries(&duplicates)?,
    })
}

pub(crate) fn remove(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = draft_id(call)?;
    let command = Command::DropDraft { draft: id };
    on_draft(app, call, id, command, NOTHING_TO_START)?;
    Answer::json(&Removed {
        removed: id.to_string(),
    })
}

// ----------------------------------------------------------- setting a project up

/// The three checks every project is asked about.
const KINDS: [(CheckKind, &str, &str); 3] = [
    (CheckKind::Tests, "tests", "Tests"),
    (CheckKind::Lint, "lint", "Code style"),
    (CheckKind::Types, "types", "Type check"),
];

fn kind_name(kind: CheckKind) -> &'static str {
    match kind {
        CheckKind::Tests => "tests",
        CheckKind::Lint => "lint",
        CheckKind::Types => "types",
        CheckKind::Other => "other",
    }
}

fn result_view(answer: &ProbeAnswer) -> CheckResultView {
    let (state, summary, reason) = match answer {
        ProbeAnswer::Passed => ("passes", Some("It ran and passed."), None),
        ProbeAnswer::Failed { .. } => (
            "fails",
            Some("It ran and failed on the project as it is now."),
            None,
        ),
        ProbeAnswer::CouldNotRun { .. } => (
            "not_found",
            None,
            Some("It could not be run on this computer."),
        ),
    };
    CheckResultView {
        state: state.to_string(),
        summary: summary.map(str::to_string),
        reason: reason.map(str::to_string),
    }
}

/// The proposed checks, the three kinds first; a kind nothing was proposed for is not found.
fn check_views(proposal: &Proposal) -> Vec<OnboardCheckView> {
    let proposed: Vec<_> = proposal.checks.iter().zip(&proposal.answers).collect();
    let row = |(check, answer): &(&domain::output::ProposedCheck, &ProbeAnswer)| OnboardCheckView {
        id: check.id.clone(),
        kind: kind_name(check.kind).to_string(),
        label: check.what.clone(),
        result: result_view(answer),
        command: Some(check.run.clone()),
    };
    let mut rows = Vec::new();
    for (kind, id, label) in KINDS {
        let before = rows.len();
        rows.extend(proposed.iter().filter(|(c, _)| c.kind == kind).map(row));
        if rows.len() == before {
            rows.push(OnboardCheckView {
                // A proposed id has no `_`, so this one is nobody else's.
                id: format!("no_{id}"),
                kind: id.to_string(),
                label: label.to_string(),
                result: CheckResultView {
                    state: "not_found".to_string(),
                    summary: None,
                    reason: None,
                },
                command: None,
            });
        }
    }
    let others = proposed.iter().filter(|(c, _)| c.kind == CheckKind::Other);
    rows.extend(others.map(row));
    rows
}

fn ready_view(view: &mut OnboardView, project: &Record, proposal: &Proposal) {
    let checks = check_views(proposal);
    let missing = |kind: &str| {
        !checks
            .iter()
            .any(|c| c.kind == kind && c.result.state != "not_found")
    };
    let note = if proposal.image_missing {
        Some("Nothing could be tried, because what this project runs in is not on this computer.")
    } else if KINDS.iter().any(|(_, id, _)| missing(id)) {
        Some("Some kinds of check were not found, so changes are not checked that way.")
    } else {
        None
    };
    view.note = Some(note.map(str::to_string));
    view.nothing_checks = Some(checks.iter().all(|c| c.result.state == "not_found"));
    view.manifest = Some(proposal.manifest(&project.key, &project.default_branch));
    view.missing_image = proposal.image_missing.then(|| proposal.image.clone());
    view.checks = Some(checks);
}

/// Where the setting up stands. Before it starts, and after it was used, there is nothing.
fn onboard_view(state: &State, project: &ProjectId) -> Result<OnboardView, ApiError> {
    let nothing = || ApiError::not_found("Nothing has been proposed for this project.");
    let record = state.active_project(project).ok_or_else(nothing)?;
    let onboarding = state.onboarding(project).ok_or_else(nothing)?;
    let mut view = OnboardView {
        state: String::new(),
        project: project.to_string(),
        error: None,
        checks: None,
        note: None,
        nothing_checks: None,
        manifest: None,
        missing_image: None,
    };
    let name = match &onboarding.state {
        OnboardState::Reading { .. } => "reading",
        OnboardState::Ready { proposal } => {
            ready_view(&mut view, record, proposal);
            "ready"
        }
        OnboardState::Failed { reason } => {
            view.error = Some(plain_error("onboard_failed", reason));
            "failed"
        }
        OnboardState::Accepted { .. } => return Err(nothing()),
    };
    view.state = name.to_string();
    Ok(view)
}

fn project_id(call: &mut Call) -> Result<ProjectId, ApiError> {
    let id = call.id("id", "project", |t| ProjectId::parse(t).ok())?;
    call.concerns("project", &id);
    Ok(id)
}

pub(crate) fn onboard(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let project = project_id(call)?;
    Answer::json(&onboard_view(&app.state(), &project)?)
}

pub(crate) fn start_onboard(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let project = project_id(call)?;
    let command = Command::StartOnboard {
        project: project.clone(),
    };
    app.submit(call, command)?;
    Answer::json(&onboard_view(&app.state(), &project)?)
}

pub(crate) fn accept_onboard(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let project = project_id(call)?;
    let command = Command::AcceptOnboard {
        project,
        text: None,
    };
    filed(app, call, app.send(call, command)?)
}

/// The request that saves the project setup, or why none was filed.
pub(crate) fn filed(app: &App, call: &mut Call, reply: Reply) -> Result<Answer, ApiError> {
    let ticket = match reply {
        Reply::Created(ticket) | Reply::Duplicate(ticket) => ticket,
        Reply::Refused(refusal) | Reply::Late(refusal) => {
            return Err(if refusal.code == RefusalCode::WrongState {
                ApiError::conflict("There is no proposal waiting to be used.")
            } else {
                ApiError::from(&refusal)
            });
        }
        Reply::Done
        | Reply::RunStarted(_)
        | Reply::Drafted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Cancellations(_) => {
            return Err(ApiError::server("The request was not filed."));
        }
    };
    call.concerns("ticket", &ticket);
    let state = app.state();
    let record = crate::handlers::tickets::find(&state, &ticket)?;
    Answer::json(&summary(app, &state, record)?)
}
