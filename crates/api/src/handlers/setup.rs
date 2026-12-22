//! The kernel's side of setup. A step that needs an adapter this version does not have yet
//! says so with one code, `not_available_yet`, and can be skipped.

use crate::auth::write_private;
use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{accounts, projects, secrets};
use crate::types::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const FILE: &str = "setup-state.json";
/// The steps in order, with whether they may be left out.
const STEPS: [(&str, bool); 5] = [
    ("runtime", false),
    ("forge", true),
    ("runners", false),
    ("project", true),
    ("prove", false),
];

#[derive(Clone, Serialize, Deserialize)]
struct Mark {
    done: bool,
    summary: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Marks {
    steps: BTreeMap<String, Mark>,
}

fn marks(app: &App) -> Marks {
    std::fs::read(app.config.root.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(crate) fn mark(app: &App, step: &str, done: bool, summary: &str) -> Result<(), ApiError> {
    let _held = app.files();
    let mut all = marks(app);
    let summary = summary.to_string();
    all.steps.insert(step.to_string(), Mark { done, summary });
    let unsaved = || ApiError::server("The setup progress could not be saved.");
    let bytes = serde_json::to_vec(&all).map_err(|_| unsaved())?;
    write_private(&app.config.root.join(FILE), &bytes).map_err(|_| unsaved())
}

fn status(state: &str) -> SetupStatus {
    SetupStatus {
        state: state.to_string(),
        message: None,
        summary: None,
        error: None,
    }
}

/// What the person would install for this program, on the computer the kernel runs on.
fn program(p: &providers::Program) -> ProgramView {
    let copy: Result<providers::CheckedCopy<'_>, String> =
        p.checked_copy(providers::platform_here());
    ProgramView {
        name: p.name.clone(),
        version: p.version.clone(),
        terms_link: p.terms_link.clone(),
        size: copy.as_ref().ok().map(|c| c.size),
        blocked: copy.err(),
    }
}

/// What can be signed in to. It is what the adapters declare and nothing else.
pub fn catalogue(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let shown = |kind: providers::OptionKind| {
        app.vault
            .catalogue()
            .options()
            // What is always there is not something a person signs in to.
            .filter(|o| o.kind == kind && !o.always_on())
            .map(|o| AuthOption {
                id: o.id.clone(),
                adapter: o.adapter.clone(),
                provider: o.label.clone(),
                mode: o.mode.as_str().to_string(),
                summary: o.summary.clone(),
                recommended: o.recommended,
                not_yet: o.not_yet.clone(),
                terms_note: Some(o.terms_note().to_string()).filter(|n| !n.is_empty()),
                terms_link: o.terms.as_ref().map(|t| t.link.clone()),
                login: json!(o.login),
                probe: ProbeDescription {
                    description: o.probe_says.clone(),
                },
                revoke_hint: secrets::shown_hint(o.revoke_hint.clone()),
                expiry: json!(o.expiry),
                program: app
                    .vault
                    .catalogue()
                    .adapter(&o.adapter)
                    .and_then(|a| a.program.as_ref())
                    .map(program),
            })
            .collect()
    };
    Answer::json(&Catalogue {
        runtime: shown(providers::OptionKind::Runtime),
        forge: shown(providers::OptionKind::Forge),
    })
}

fn state(app: &App) -> Result<SetupState, ApiError> {
    let (_, effective) = app.settings.look(&app.engine, app.now())?;
    let all = marks(app);
    let steps: Vec<SetupStep> = STEPS
        .iter()
        .map(|(id, optional)| {
            let status = match all.steps.get(*id) {
                Some(m) if m.done => SetupStatus {
                    summary: Some(m.summary.clone()),
                    ..status("done")
                },
                Some(_) => status("skipped"),
                None => status("todo"),
            };
            SetupStep {
                id: (*id).to_string(),
                optional: *optional,
                status,
            }
        })
        .collect();
    let current = steps
        .iter()
        .find(|s| s.status.state == "todo")
        .map(|s| s.id.clone());
    Ok(SetupState {
        first_run: current.is_some(),
        steps,
        current,
        accounts: accounts::accounts(app, &effective.config),
        programs: accounts::programs(app),
        sign_ins: accounts::sign_ins(app, &effective.config),
        prove: status("not_started"),
    })
}

pub fn get(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    Answer::json(&state(app)?)
}

fn not_yet() -> ApiError {
    ApiError::new(
        501,
        "not_available_yet",
        "This version cannot do that yet. You can skip this step.",
    )
}

fn confirm_workers(app: &App, capacity: Option<u32>) -> Result<(), ApiError> {
    let capacity = capacity.ok_or_else(crate::dispatch::unreadable)?;
    let changes = BTreeMap::from([("runner.builtin.capacity".to_string(), Value::from(capacity))]);
    app.settings.save(&app.engine, None, &changes, app.now())?;
    mark(
        app,
        "runners",
        true,
        "The worker on this computer is ready.",
    )
}

fn add_project(app: &App, call: &mut Call, source: Option<SourceBody>) -> Result<(), ApiError> {
    let source = source.ok_or_else(crate::dispatch::unreadable)?;
    projects::add(app, call, CreateProjectBody { source, name: None })?;
    mark(app, "project", true, "A project is added.")
}

pub fn run(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: SetupStepBody = call.json()?;
    let step = call.param("step").to_string();
    let Some((step, _)) = STEPS.into_iter().find(|(id, _)| *id == step) else {
        return Err(ApiError::not_found("There is no such setup step."));
    };
    call.concerns("setup", step);
    if body.step.as_deref().is_some_and(|s| s != step) {
        return Err(ApiError::bad_request(
            "The step does not match the address.",
        ));
    }
    match (step, body.action.as_str()) {
        // What is already done stays done; there is nothing left to leave out.
        (_, "skip") if marks(app).steps.get(step).is_some_and(|m| m.done) => {}
        (_, "skip") => mark(app, step, false, "")?,
        ("runners", "confirm") => confirm_workers(app, body.capacity)?,
        ("project", "add") => add_project(app, call, body.source)?,
        ("runtime", _) if accounts::run(app, call, &body)? => {}
        ("forge", "add_connection" | "probe") | ("prove", "start" | "live_run") => {
            return Err(not_yet());
        }
        _ => {
            return Err(ApiError::bad_request(
                "That cannot be done at this setup step.",
            ));
        }
    }
    app.wake();
    Answer::json(&state(app)?)
}
