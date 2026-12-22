//! Projects, the pause flag, policy and incidents: the small commands.

use super::drafts::{forget_project, is_waited_for};
use super::{Handled, refuse, services};
use crate::command::{
    INCIDENT_FINGERPRINT_MAX, INCIDENT_TEXT_MAX, NewIncident, NewProject, RefusalCode, Reply,
    clipped,
};
use crate::manifest::{Manifest, ManifestFound, ScheduleDef, ServiceDef};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::{IncidentKind, IncidentState, Project, ReplayRange};
use crate::model::service::{Schedule, Service};
use crate::model::wait::WaitSubject;
use crate::policy::Policy;
use crate::state::State;
use crate::time::Time;
use crate::types::{CommitSha, IncidentId, ProjectId, ScheduleId, TreeHash};
use serde_json::json;

pub(super) fn add(state: &mut State, new: NewProject, now: Time) -> Handled {
    let exists = || {
        refuse(
            RefusalCode::ProjectExists,
            format!("project {} or its key {} exists", new.id, new.key),
        )
    };
    // A project that was stopped comes back under its id and short name, with its history.
    let back = match state.project(&new.id) {
        Some(old) if old.removed && old.key == new.key => Some(old.clone()),
        Some(_) => return exists(),
        None if state.projects().values().any(|p| p.key == new.key) => return exists(),
        None => None,
    };
    if let Some(manifest) = &new.manifest
        && manifest.key != new.key
    {
        return refuse(
            RefusalCode::InvalidManifest,
            "the manifest's key is not the project's key",
        );
    }
    let fresh = Project::new(
        new.id.clone(),
        new.key.clone(),
        &new.name,
        new.forge.clone(),
    );
    let mut project = match back {
        Some(old) => Project {
            removed: false,
            name: fresh.name,
            forge: fresh.forge,
            manifest: fresh.manifest,
            default_branch: fresh.default_branch,
            // The settings file on main is read anew: what it gave was replaced just above.
            manifest_at: None,
            manifest_from_file: false,
            manifest_warnings: Vec::new(),
            ..old
        },
        None => fresh,
    };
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

pub(super) fn remove(state: &mut State, id: &ProjectId, now: Time) -> Handled {
    if state.active_project(id).is_none() {
        return refuse(RefusalCode::UnknownProject, format!("no project {id}"));
    }
    let tickets = state.tickets().values();
    let open = tickets.filter(|t| &t.project == id && !t.state.is_closed());
    // Drafting and reading a project are dropped with it; other work must end first.
    let mut runs = state.runs().values();
    if open.count() > 0
        || runs.any(|r| &r.project == id && !r.state.is_terminal() && !is_waited_for(r))
    {
        return refuse(
            RefusalCode::WrongState,
            format!("project {id} has unfinished work"),
        );
    }
    if let Some(project) = state.project_mut(id) {
        project.removed = true;
    }
    forget_project(state, id, now);
    // Its services are stopped and its schedules dropped, as if it named none.
    drop_unnamed(state, id, &[], &[], now);
    state.emit(
        &format!("project/{id}"),
        EventKind::ProjectRemoved,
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
    let Some(project) = state.active_project(id) else {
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
    }
    put_manifest(state, id, manifest, Actor::Person, now);
    Ok(Reply::Done)
}

fn put_manifest(state: &mut State, id: &ProjectId, manifest: Manifest, actor: Actor, now: Time) {
    if let Some(project) = state.project_mut(id) {
        project.manifest = manifest;
    }
    sync_manifest(state, id, now);
    state.emit(
        &format!("project/{id}"),
        EventKind::ProjectManifestSet,
        json!({}),
        actor,
        now,
    );
}

/// The manifest file of `main` was read at `commit`. A good file is in force from now on; one
/// that cannot be used leaves the old manifest in force and is one incident, which ends when
/// the file is good again. With no file, a manifest that came from a file gives way to the
/// defaults; one the project was added with stays. The branch the project was added on stays
/// too: it is the one the forge reads, and a file there cannot rename it.
pub(super) fn manifest_read(
    state: &mut State,
    id: &ProjectId,
    commit: &CommitSha,
    found: ManifestFound,
    now: Time,
) -> Handled {
    let Some(project) = state.project(id) else {
        return refuse(RefusalCode::UnknownProject, format!("no project {id}"));
    };
    if project.main.as_ref() != Some(commit) {
        return Ok(Reply::Done);
    }
    let (key, name) = (project.key.clone(), project.name.clone());
    let (manifest, from_file, warnings) = match found {
        ManifestFound::Read { manifest, warnings } if manifest.key == key => {
            (*manifest, true, warnings)
        }
        ManifestFound::Read { manifest, .. } => {
            let why = format!(
                "key: the file says {}, the project's key is {key}",
                manifest.key
            );
            unusable(state, id, &name, commit, &[why], now);
            return Ok(Reply::Done);
        }
        ManifestFound::Unusable { problems } => {
            unusable(state, id, &name, commit, &problems, now);
            return Ok(Reply::Done);
        }
        ManifestFound::Missing if project.manifest_from_file => {
            (Manifest::default_for(&key), false, Vec::new())
        }
        ManifestFound::Missing => (project.manifest.clone(), false, Vec::new()),
    };
    let changed = project.manifest != manifest || project.manifest_warnings != warnings;
    if let Some(project) = state.project_mut(id) {
        project.manifest_at = Some(commit.clone());
        project.manifest_from_file = from_file;
        project.manifest_warnings = warnings;
    }
    if changed {
        put_manifest(state, id, manifest, Actor::Kernel, now);
    }
    mend(state, &manifest_fingerprint(id), now);
    Ok(Reply::Done)
}

fn manifest_fingerprint(id: &ProjectId) -> String {
    format!("manifest:{id}")
}

fn unusable(
    state: &mut State,
    id: &ProjectId,
    name: &str,
    commit: &CommitSha,
    problems: &[String],
    now: Time,
) {
    if let Some(project) = state.project_mut(id) {
        project.manifest_at = Some(commit.clone());
    }
    let incident = state.open_incident(
        IncidentKind::Environment,
        &manifest_fingerprint(id),
        &format!(
            "The settings file of {name} could not be used. The settings from before stay until the file is fixed."
        ),
        vec![format!("project/{id}")],
        now,
    );
    if let Some(incident) = state.incident_mut(&incident) {
        incident.detail = clipped(problems.join("\n"), INCIDENT_TEXT_MAX);
    }
}

/// Closes the open incident with this fingerprint, when there is one: what it was about is
/// over, and nobody has to say so.
pub(super) fn mend(state: &mut State, fingerprint: &str, now: Time) {
    let open = state
        .incidents()
        .values()
        .find(|i| i.fingerprint == fingerprint && i.state == IncidentState::Open)
        .map(|i| i.id);
    let Some(open) = open else {
        return;
    };
    if let Some(incident) = state.incident_mut(&open) {
        incident.state = IncidentState::Cleared;
    }
    state.emit(
        &format!("incident/{open}"),
        EventKind::IncidentCleared,
        json!({}),
        Actor::Kernel,
        now,
    );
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
    incident.state = IncidentState::Cleared;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::apply;
    use crate::command::Command;
    use crate::types::{ForgeId, ProjectKey};

    fn commit(c: char) -> CommitSha {
        CommitSha::parse(&c.to_string().repeat(40)).unwrap()
    }

    fn id() -> ProjectId {
        ProjectId::parse("app").unwrap()
    }

    fn move_to(state: &mut State, c: char) {
        let tree = TreeHash::parse(&c.to_string().repeat(40)).unwrap();
        let command = Command::MainMoved {
            project: id(),
            sha: commit(c),
            tree,
        };
        apply(state, command, Time::from_millis(1));
    }

    fn read(state: &mut State, c: char, content: Option<&str>) {
        let command = Command::ManifestRead {
            project: id(),
            commit: commit(c),
            found: content.map_or(ManifestFound::Missing, |t| {
                ManifestFound::parse(t.as_bytes())
            }),
        };
        assert_eq!(apply(state, command, Time::from_millis(2)), Reply::Done);
    }

    fn open_incidents(state: &State) -> usize {
        state
            .incidents()
            .values()
            .filter(|i| i.state == IncidentState::Open)
            .count()
    }

    const GOOD: &str =
        "key = \"APP\"\nsurprise = 1\n[[gate]]\nid = \"t\"\nstage = \"fast\"\nrun = \"x\"\n";

    #[test]
    fn a_manifest_file_is_taken_kept_when_bad_and_dropped_when_gone() {
        let mut state = State::default();
        let new = NewProject {
            id: id(),
            key: ProjectKey::parse("APP").unwrap(),
            name: "App".into(),
            forge: ForgeId::parse("local").unwrap(),
            remote: None,
            default_branch: None,
            kernel_project: false,
            folder: None,
            manifest: None,
        };
        apply(
            &mut state,
            Command::AddProject(Box::new(new)),
            Time::from_millis(0),
        );
        let gates = |s: &State| s.project(&id()).unwrap().manifest.gates.len();

        move_to(&mut state, 'a');
        read(&mut state, 'a', Some(GOOD));
        assert_eq!(gates(&state), 1);
        assert_eq!(
            state.project(&id()).unwrap().manifest_warnings,
            vec!["surprise: unknown key, ignored".to_string()]
        );

        // Read at a commit `main` has left: nothing is taken from it.
        move_to(&mut state, 'b');
        read(&mut state, 'a', None);
        assert_eq!(gates(&state), 1);
        assert_ne!(state.project(&id()).unwrap().manifest_at, Some(commit('b')));

        for bad in ["key = [", "key = \"OTH\"\n"] {
            read(&mut state, 'b', Some(bad));
            assert_eq!(gates(&state), 1, "the old manifest stays");
            assert_eq!(open_incidents(&state), 1, "one incident");
        }

        move_to(&mut state, 'c');
        read(&mut state, 'c', None);
        assert_eq!(gates(&state), 0, "no file means the defaults");
        assert!(state.project(&id()).unwrap().manifest_warnings.is_empty());
        assert_eq!(open_incidents(&state), 0, "and ends the incident");
    }

    fn add(state: &mut State, branch: Option<&str>) {
        let new = NewProject {
            id: id(),
            key: ProjectKey::parse("APP").unwrap(),
            name: "App".into(),
            forge: ForgeId::parse("local").unwrap(),
            remote: None,
            default_branch: branch.map(str::to_string),
            kernel_project: false,
            folder: None,
            manifest: None,
        };
        apply(
            state,
            Command::AddProject(Box::new(new)),
            Time::from_millis(0),
        );
    }

    #[test]
    fn a_file_does_not_rename_the_branch_the_project_was_added_on() {
        let mut state = State::default();
        add(&mut state, Some("trunk"));
        move_to(&mut state, 'a');
        read(&mut state, 'a', Some(GOOD));
        assert_eq!(state.project(&id()).unwrap().default_branch, "trunk");
        move_to(&mut state, 'b');
        read(&mut state, 'b', None);
        assert_eq!(state.project(&id()).unwrap().default_branch, "trunk");
    }

    #[test]
    fn the_reasons_kept_on_the_incident_stay_within_the_limit_of_an_incident() {
        let mut state = State::default();
        add(&mut state, None);
        move_to(&mut state, 'a');
        let keys: String = (0..40)
            .map(|n| format!("{}{n} = 1\n", "g".repeat(400)))
            .collect();
        let text =
            format!("key = \"APP\"\n[[task]]\nid = \"t\"\nrun = \"x\"\n[task.params]\n{keys}");
        read(&mut state, 'a', Some(&text));
        let detail = &state.incidents().values().next().unwrap().detail;
        assert!(!detail.is_empty());
        assert!(detail.len() <= INCIDENT_TEXT_MAX, "{}", detail.len());
    }

    #[test]
    fn a_hostile_or_windows_written_file_is_answered_and_does_not_crash() {
        for text in [
            format!("a = {}", "[".repeat(60_000)),
            format!("a = {}", "{a=".repeat(20_000)),
            format!("{}a = 1", "a.".repeat(30_000)),
            format!("[{}a]", "a.".repeat(30_000)),
        ] {
            let found = ManifestFound::parse(text.as_bytes());
            assert!(!matches!(found, ManifestFound::Missing));
        }
        let found = ManifestFound::parse("\u{feff}key = \"APP\"\r\n".as_bytes());
        assert!(matches!(found, ManifestFound::Read { .. }), "{found:?}");
    }
}
