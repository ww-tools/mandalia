//! Projects, the pause flag, policy and incidents: the small commands.

use super::{Handled, refuse, services};
use crate::command::{
    INCIDENT_FINGERPRINT_MAX, INCIDENT_TEXT_MAX, NewIncident, NewProject, RefusalCode, Reply,
};
use crate::manifest::{Manifest, ScheduleDef, ServiceDef};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::{Project, ReplayRange};
use crate::model::service::{Schedule, Service};
use crate::model::wait::WaitSubject;
use crate::policy::Policy;
use crate::state::State;
use crate::time::Time;
use crate::types::{CommitSha, IncidentId, ProjectId, ScheduleId, TreeHash};
use serde_json::json;

pub(super) fn add(state: &mut State, new: NewProject, now: Time) -> Handled {
    if state.project(&new.id).is_some() || state.projects().values().any(|p| p.key == new.key) {
        return refuse(
            RefusalCode::ProjectExists,
            format!("project {} or its key {} exists", new.id, new.key),
        );
    }
    if let Some(manifest) = &new.manifest
        && manifest.key != new.key
    {
        return refuse(
            RefusalCode::InvalidManifest,
            "the manifest's key is not the project's key",
        );
    }
    let mut project = Project::new(new.id.clone(), new.key, &new.name, new.forge);
    project.remote = new.remote;
    project.kernel_project = new.kernel_project;
    project.folder = new.folder;
    if let Some(manifest) = new.manifest {
        project.default_branch = manifest.default_branch.clone();
        project.manifest = manifest;
    }
    if let Some(branch) = new.default_branch {
        project.default_branch = branch;
    }
    state.put_project(new.id.clone(), project);
    sync_manifest(state, &new.id, now);
    state.emit(
        &format!("project/{}", new.id),
        EventKind::ProjectAdded,
        json!({}),
        Actor::Person,
        now,
    );
    Ok(Reply::Done)
}

pub(super) fn set_manifest(
    state: &mut State,
    id: &ProjectId,
    manifest: Manifest,
    now: Time,
) -> Handled {
    let Some(project) = state.project(id) else {
        return refuse(RefusalCode::UnknownProject, format!("no project {id}"));
    };
    if manifest.key != project.key {
        return refuse(
            RefusalCode::InvalidManifest,
            "the manifest's key is not the project's key",
        );
    }
    if let Some(project) = state.project_mut(id) {
        project.default_branch = manifest.default_branch.clone();
        project.manifest = manifest;
    }
    sync_manifest(state, id, now);
    state.emit(
        &format!("project/{id}"),
        EventKind::ProjectManifestSet,
        json!({}),
        Actor::Person,
        now,
    );
    Ok(Reply::Done)
}

/// Makes a service or schedule row for each one the manifest declares and the state lacks,
/// and removes the ones this project declared before and the manifest no longer names.
/// Existing rows keep their own state (enabled, last fired) but take the new definition.
fn sync_manifest(state: &mut State, id: &ProjectId, now: Time) {
    let Some(project) = state.project(id) else {
        return;
    };
    let services = project.manifest.services.clone();
    let schedules = project.manifest.schedules.clone();
    drop_unnamed(state, id, &services, &schedules, now);
    for def in services {
        match state.service_mut(&def.id) {
            Some(existing) if existing.project.as_ref() == Some(id) => existing.def = def,
            Some(_) => {}
            None => state.put_service(def.id.clone(), Service::new(Some(id.clone()), def)),
        }
    }
    for def in schedules {
        match state.schedule_mut(&def.id) {
            Some(existing) if &existing.project == id => existing.def = def,
            Some(_) => {}
            None => state.put_schedule(def.id.clone(), Schedule::new(id.clone(), def, now)),
        }
    }
}

/// The services and schedules of `id` that `services` and `schedules` no longer name are
/// removed from the state, each with an audit event. A service that is running is stopped
/// first, through the same effect a disabled service is stopped with.
fn drop_unnamed(
    state: &mut State,
    id: &ProjectId,
    services: &[ServiceDef],
    schedules: &[ScheduleDef],
    now: Time,
) {
    let gone_services: Vec<Service> = state
        .services()
        .values()
        .filter(|s| s.project.as_ref() == Some(id) && !services.iter().any(|d| d.id == s.id))
        .cloned()
        .collect();
    for service in gone_services {
        if service.instance.is_some() || service.next.is_some() {
            services::stop_effect(state, &service.id, now);
        }
        state.remove_service(&service.id);
        state.emit(
            &format!("service/{}", service.id),
            EventKind::ServiceRemoved,
            json!({ "project": id.to_string(), "was_running": service.instance.is_some() }),
            Actor::Kernel,
            now,
        );
    }
    let gone_schedules: Vec<ScheduleId> = state
        .schedules()
        .values()
        .filter(|s| &s.project == id && !schedules.iter().any(|d| d.id == s.id))
        .map(|s| s.id.clone())
        .collect();
    for schedule in gone_schedules {
        state.remove_schedule(&schedule);
        state.emit(
            &format!("schedule/{schedule}"),
            EventKind::ScheduleRemoved,
            json!({ "project": id.to_string() }),
            Actor::Kernel,
            now,
        );
    }
}

pub(super) fn set_paused(state: &mut State, paused: bool, now: Time) -> Handled {
    if state.is_paused() != paused {
        state.meta_mut().paused = paused;
        let kind = if paused {
            EventKind::EnginePaused
        } else {
            EventKind::EngineResumed
        };
        state.emit("engine", kind, json!({}), Actor::Person, now);
    }
    Ok(Reply::Done)
}

pub(super) fn set_policy(state: &mut State, policy: Policy, now: Time) -> Handled {
    let problems = policy.validate();
    if let Some(first) = problems.first() {
        return refuse(
            RefusalCode::InvalidPolicy,
            format!("{}: {}", first.path, first.message),
        );
    }
    state.set_policy(policy);
    state.emit(
        "engine",
        EventKind::PolicySet,
        json!({}),
        Actor::Person,
        now,
    );
    Ok(Reply::Done)
}

pub(super) fn clear_incident(state: &mut State, id: &IncidentId, now: Time) -> Handled {
    let Some(incident) = state.incident_mut(id) else {
        return refuse(RefusalCode::UnknownIncident, format!("no incident {id}"));
    };
    incident.state = crate::model::infra::IncidentState::Cleared;
    let subjects = incident.subjects.clone();
    state.emit(
        &format!("incident/{id}"),
        EventKind::IncidentCleared,
        json!({}),
        Actor::Person,
        now,
    );
    // A step that waits for this incident to clear is released with it.
    for subject in subjects {
        let released = subject
            .strip_prefix("step/")
            .and_then(|s| crate::types::StepId::parse(s).ok());
        if let Some(step) = released {
            state.clear_waits(&WaitSubject::Step(step));
            if let Some(step) = state.step_mut(&step) {
                step.not_before = None;
            }
        }
    }
    Ok(Reply::Done)
}

pub(super) fn record_incident(state: &mut State, new: NewIncident, now: Time) -> Handled {
    let sound = !new.fingerprint.trim().is_empty()
        && new.fingerprint.len() <= INCIDENT_FINGERPRINT_MAX
        && !new.summary.trim().is_empty()
        && new.summary.len() <= INCIDENT_TEXT_MAX
        && new.detail.len() <= INCIDENT_TEXT_MAX
        && new.ticks.is_none_or(|r| r.from_tick <= r.to_tick);
    if !sound {
        return refuse(
            RefusalCode::InvalidRequest,
            "an incident needs a fingerprint and a summary of sensible length, and a range of ticks that starts before it ends",
        );
    }
    let existed = state
        .incidents()
        .values()
        .any(|i| i.fingerprint == new.fingerprint);
    let id = state.open_incident(new.kind, &new.fingerprint, &new.summary, new.subjects, now);
    if !existed && let Some(incident) = state.incident_mut(&id) {
        incident.detail = new.detail;
        incident.replay = new.ticks;
    }
    Ok(Reply::Done)
}

pub(super) fn capture_replay(state: &mut State, id: &IncidentId, range: ReplayRange) -> Handled {
    let Some(incident) = state.incident_mut(id) else {
        return refuse(RefusalCode::UnknownIncident, format!("no incident {id}"));
    };
    if incident.replay.is_none() && range.from_tick <= range.to_tick {
        incident.replay = Some(range);
    }
    Ok(Reply::Done)
}

/// The forge says where `main` is now. A pure state machine cannot ask the forge which of two
/// commits is newer, so it goes by what it has already seen:
/// - the commit `main` already is: nothing to do;
/// - a commit `main` was before: a late or repeated answer, so `main` stays and the commit is
///   noted as doubtful. If the very next report says the same commit again, the forge really
///   is there (a force-push or a revert) and `main` goes back to it;
/// - any other commit: `main` moves to it.
pub(super) fn main_moved(
    state: &mut State,
    id: &ProjectId,
    sha: CommitSha,
    tree: TreeHash,
    now: Time,
) -> Handled {
    let Some(project) = state.project(id) else {
        return refuse(RefusalCode::UnknownProject, format!("no project {id}"));
    };
    if project.main.as_ref() == Some(&sha) {
        if project.main_doubt.is_some()
            && let Some(project) = state.project_mut(id)
        {
            project.main_doubt = None;
        }
        return Ok(Reply::Done);
    }
    let older = project.main_before.contains(&sha);
    let confirmed = project.main_doubt.as_ref() == Some(&sha);
    if older && !confirmed {
        if let Some(project) = state.project_mut(id) {
            project.main_doubt = Some(sha.clone());
        }
        state.emit(
            &format!("project/{id}"),
            EventKind::ProjectMainStale,
            json!({ "commit": sha.as_str() }),
            Actor::Adapter,
            now,
        );
        return Ok(Reply::Done);
    }
    if let Some(project) = state.project_mut(id) {
        project.set_main(sha, tree);
    }
    Ok(Reply::Done)
}
