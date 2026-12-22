//! The kernel's side of setup. A step that needs an adapter this version does not have yet
//! says so with one code, `not_available_yet`, and can be skipped.

use crate::auth::write_private;
use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::projects;
use crate::types::*;
use config::Config;
use serde::{Deserialize, Serialize};
use serde_json::Value;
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

fn mark(app: &App, step: &str, done: bool, summary: &str) -> Result<(), ApiError> {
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

fn accounts(config: &Config) -> Vec<SetupAccount> {
    let runtime = config
        .runtime_account
        .iter()
        .filter(|a| a.runtime != config::RuntimeKind::Scripted)
        .map(|a| SetupAccount {
            id: a.id.clone(),
            provider: a.provider.clone().unwrap_or_default(),
            mode: a.auth.map_or("", config::Auth::as_str).to_string(),
            probe: None::<Value>,
        });
    let forges = config
        .forge
        .iter()
        .filter(|f| f.kind != config::ForgeKind::Local)
        .map(|f| SetupAccount {
            id: f.id.clone(),
            provider: f.kind.as_str().to_string(),
            mode: "token".to_string(),
            probe: None,
        });
    runtime.chain(forges).collect()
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
        accounts: accounts(&effective.config),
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
        ("runtime", "add_account" | "probe" | "map_effort")
        | ("forge", "add_connection" | "probe")
        | ("prove", "start" | "live_run") => return Err(not_yet()),
        _ => {
            return Err(ApiError::bad_request(
                "That cannot be done at this setup step.",
            ));
        }
    }
    app.wake();
    Answer::json(&state(app)?)
}
