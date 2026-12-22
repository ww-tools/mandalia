//! Health, sign-in, status, the stream, the description of the interface, roles and about.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{care, insight, page};
use crate::routes::{Control, ROUTES};
use crate::types::*;
use crate::views::{self, money, time};
use crate::{openapi, settings, start, stream};
use domain::model::account::Reading;
use domain::model::ticket::TicketState;
use domain::names;
use domain::policy::MergeMode;
use domain::state::State;
use domain::time::{Money as Micros, Time};
use domain::types::Role;
use engine::{Phase, PhaseOutcome};
use store::SpendGroup;

pub(crate) fn healthz(_: &App, _: &mut Call) -> Result<Answer, ApiError> {
    Answer::json(&Health { ok: true })
}

/// Ready means: a tick ran within three intervals and what it wrote was kept.
pub(crate) fn readyz(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let not = |why: &str| Err(ApiError::new(503, "kernel_not_ready", why.to_string()));
    let seconds = app.engine.read(|s| s.policy().limits.tick_seconds);
    let Some(report) = app.engine.last_tick() else {
        return not("Work has not started yet.");
    };
    if app.now().since(report.at).millis() > i64::from(seconds).saturating_mul(3_000) {
        return not("Work has not moved on for a while.");
    }
    let saved = report
        .phases
        .iter()
        .any(|p| p.phase == Phase::Ingest && p.outcome == PhaseOutcome::Ok);
    if !saved {
        return not("The last change could not be saved.");
    }
    Answer::json(&Health { ok: true })
}

pub(crate) fn enter(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    app.auth
        .enter(call.param("code"), app.now())
        .map_err(|_| ApiError::server("The sign-in could not be saved."))?
        .map(Answer::SignedIn)
        .ok_or_else(|| {
            ApiError::new(
                401,
                "not_signed_in",
                format!("Open {} from its icon.", names::PRODUCT),
            )
        })
}

pub fn grant(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let code = app
        .auth
        .new_code(app.now())
        .map_err(|_| ApiError::server("A sign-in could not be made."))?;
    Answer::json(&Grant {
        url: format!("/enter/{code}"),
    })
}

pub(crate) fn openapi(_: &App, _: &mut Call) -> Result<Answer, ApiError> {
    Ok(Answer::Json(openapi::document()))
}

fn counts(app: &App, state: &State) -> Counts {
    let mut c = Counts {
        building: 0,
        checking: 0,
        waiting: 0,
        ready_for_you: 0,
        done_today: 0,
        needs_you: 0,
        workers_busy: 0,
        workers_total: 0,
    };
    let now = app.now();
    for ticket in state.tickets().values() {
        let stage = views::stage(state, ticket);
        match views::column(stage, ticket, now) {
            Some("asked") => c.waiting += 1,
            Some("building") => c.building += 1,
            Some("checking") => c.checking += 1,
            Some("ready_for_you") => c.ready_for_you += 1,
            Some("done_today") => c.done_today += 1,
            _ => {}
        }
        let waits = ticket.state != TicketState::Cancelled
            && (ticket.needs_human() || views::waiting_approval(state, ticket).is_some());
        c.needs_you += u64::from(waits);
    }
    for runner in state.runners().values() {
        c.workers_total += 1;
        c.workers_busy += u64::from(state.runner_load(&runner.id) > 0);
    }
    c
}

fn usage(state: &State) -> Vec<UsageMeter> {
    state
        .accounts()
        .values()
        .map(|account| {
            let unit = |kind: &str| UsageUnit {
                kind: kind.to_string(),
                used_percent: None,
                spent: None,
                limit: None,
            };
            let (unit, resets) = match &account.usage.reading {
                Reading::Windows(windows) => match windows.iter().max_by_key(|w| w.percent) {
                    Some(w) => (
                        UsageUnit {
                            used_percent: Some(w.percent),
                            ..unit("percent")
                        },
                        Some(w.resets),
                    ),
                    None => (unit("unknown"), None),
                },
                Reading::Money(spent) => (
                    UsageUnit {
                        spent: Some(money(*spent)),
                        ..unit("money")
                    },
                    None,
                ),
                Reading::Unknown => (unit("unknown"), None),
            };
            UsageMeter {
                account: account.id.to_string(),
                label: account.id.to_string(),
                unit,
                resets_at: resets.map(time),
            }
        })
        .collect()
}

/// What was spent since midnight, by the universal clock.
fn spent_today(app: &App) -> Result<Money, ApiError> {
    let now = app.now();
    let midnight = Time::from_millis(now.millis() - now.millis().rem_euclid(86_400_000));
    let until = Time::from_millis(now.millis().saturating_add(1));
    let totals = app
        .engine
        .read_store(|s| s.spend_totals(midnight, until, SpendGroup::Day))?;
    let spent = totals.iter().fold(Micros::ZERO, |sum, t| sum.plus(t.cost));
    Ok(views::cost(spent, totals.iter().all(|t| t.cost_known)))
}

fn banner(kind: &str, id: String) -> Banner {
    Banner {
        kind: kind.to_string(),
        id,
        summary: None,
        incident: None,
        label: None,
        key: None,
        keys: None,
    }
}

/// A change that was undone at a start, and changes that wait for a restart.
fn settings_banners(app: &App) -> Vec<Banner> {
    let mut banners: Vec<Banner> = start::undone(&app.config.root)
        .into_iter()
        .map(|key| Banner {
            label: Some(settings::label_for(&key)),
            key: Some(key.clone()),
            ..banner("config_undone", format!("config_undone:{key}"))
        })
        .collect();
    let waiting = app.settings.waiting_for_restart();
    if !waiting.is_empty() {
        banners.push(Banner {
            keys: Some(waiting),
            ..banner("restart_needed", "restart_needed".to_string())
        });
    }
    banners
}

pub(crate) fn current_status(app: &App) -> Result<Status, ApiError> {
    let state = app.state();
    let mut banners: Vec<Banner> = state
        .incidents()
        .values()
        .filter(|i| i.state == domain::model::infra::IncidentState::Open)
        .map(|i| Banner {
            summary: Some(i.summary.clone()),
            incident: Some(i.id.to_string()),
            ..banner("problem", i.id.to_string())
        })
        .collect();
    banners.extend(settings_banners(app));
    let (name, fingerprint) = {
        let live = app.settings.live();
        let running = &live.running.config;
        (running.instance.name.clone(), config::fingerprint(running))
    };
    Ok(Status {
        instance: Instance {
            name,
            version: names::VERSION.to_string(),
            engine_digest: app.config.engine_digest.clone(),
            settings_fingerprint: fingerprint,
        },
        paused: state.is_paused(),
        publishing: match state.policy().merge {
            MergeMode::Auto => "auto",
            MergeMode::Approval => "ask",
        }
        .to_string(),
        counts: counts(app, &state),
        usage: usage(&state),
        spending_today: SpendingToday {
            spent: spent_today(app)?,
            limit: None,
        },
        banners,
        now: time(app.now()),
    })
}

pub fn status(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    Answer::json(&current_status(app)?)
}

pub fn stream(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let last =
        match call.last_event_id.as_deref() {
            None => None,
            Some(text) => Some(text.parse::<u64>().map_err(|_| {
                ApiError::bad_request("The place to continue from is not a number.")
            })?),
        };
    stream::open(app, last).map(Answer::Stream)
}

pub fn roles(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let figures = app.engine.read_store(|s| s.figures())?;
    let state = app.state();
    let all = agents::roles().map_err(|_| ApiError::server("The roles could not be read."))?;
    let mut items = Vec::new();
    for (index, role) in all.into_iter().enumerate() {
        let which = [
            Role::Intake,
            Role::Onboard,
            Role::Implement,
            Role::Review,
            Role::Diagnose,
            Role::Perform,
        ]
        .into_iter()
        .find(|r| format!("{r:?}").to_lowercase() == role.id);
        let settings = which.map(|which| {
            let profile = match role.effort {
                agents::Effort::Small => domain::types::Profile::Small,
                agents::Effort::Large => domain::types::Profile::Large,
                agents::Effort::Request | agents::Effort::Standard | agents::Effort::Reviewer => {
                    domain::types::Profile::Standard
                }
            };
            state.policy().settings_for(which, profile)
        });
        let figure = figures.by_role.iter().find(|line| line.key == role.id);
        let figure = figure.map(insight::row);
        let info = RoleInfo {
            id: role.id.clone(),
            name: role.title.clone(),
            does: role.does.clone(),
            effort: format!("{:?}", role.effort).to_lowercase(),
            workspace: match role.workspace {
                agents::Workspace::ReadOnly => "read_only",
                agents::Workspace::ReadWrite => "read_write",
            }
            .to_string(),
            network: format!("{:?}", role.network).to_lowercase(),
            may: role.may.iter().map(|m| m.as_str().to_string()).collect(),
            account: settings.map(|s| s.account.to_string()),
            model: settings.map(|s| s.model.clone()),
            brief: which.map(domain::brief_of).unwrap_or_default(),
            doing: Doing {
                attempts: figure.as_ref().map_or(0, |f| f.attempts),
                work_failure_rate: figure.as_ref().and_then(|f| f.work_failure_rate),
                first_pass_rate: figure.as_ref().and_then(|f| f.first_pass_rate),
                attempts_per_request: figure.as_ref().and_then(|f| f.attempts_per_request),
                cost_at_least: figure.as_ref().is_some_and(|f| f.cost_at_least),
                cost_per_request: figure.and_then(|f| f.cost_per_request),
            },
            numbers: RoleNumbers {
                brief_budget_bytes: role.brief_budget_bytes as u64,
                max_turns: settings.map_or(0, |s| s.max_turns),
                timeout_minutes: settings.map_or(0, |s| {
                    u64::try_from(s.timeout.millis() / 60_000).unwrap_or(0)
                }),
            },
        };
        items.push((format!("{index:04}"), info));
    }
    page(call, items)
}

pub fn about(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    Answer::json(&About {
        version: names::VERSION.to_string(),
        engine_digest: app.config.engine_digest.clone(),
        settings_fingerprint: config::fingerprint(&app.settings.live().running.config),
        flags: app.config.flags.clone(),
        upgrade: Upgrade {
            state: "idle".to_string(),
            checked_at: None,
        },
        report_available: false,
        licences: Vec::new(),
        checks: care::checks(app),
    })
}

/// One row for each route that changes something.
pub fn parity_rows() -> Vec<ParityRow> {
    ROUTES
        .iter()
        .filter(|r| r.method != "GET")
        .map(|r| {
            let (control, automation_only) = match r.control {
                Control::App(id) => (Some(id.to_string()), None),
                Control::Automation(why) => (None, Some(why.to_string())),
                Control::Shows(view) => (Some(view.to_string()), None),
            };
            ParityRow {
                command: format!("{} {}", r.method, r.path),
                surface: "api".to_string(),
                control,
                automation_only,
            }
        })
        .collect()
}

pub fn parity(_: &App, _: &mut Call) -> Result<Answer, ApiError> {
    Answer::json(&ParityTable {
        rows: parity_rows(),
    })
}
