//! Services (spec 04 section 12): desired state per service and a reconcile that starts,
//! restarts and stops instances by queueing effects. Health comes in as observations.
//!
//! - A service nobody enabled is never started.
//! - Unhealthy for `unhealthy_checks` observations in a row: restart, within the hourly cap;
//!   past it the service is `broken`, one incident is opened and nothing restarts it.
//! - With `auto_deploy`, a new instance starts when main moves and the old one is stopped
//!   only once the new one is healthy; a new instance that never gets healthy is stopped and
//!   that commit is not tried again.

use super::{Handled, refuse};
use crate::command::{RefusalCode, Reply};
use crate::model::effect::{EffectKind, EffectResult};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::IncidentKind;
use crate::model::service::{Instance, Service, ServiceHealth};
use crate::state::State;
use crate::time::Time;
use crate::types::{CommitSha, ServiceId};
use serde_json::json;

/// Phase 5, services: each one is brought to its desired state.
pub(crate) fn reconcile(state: &mut State, now: Time) {
    let ids: Vec<ServiceId> = state.services().keys().cloned().collect();
    for id in ids {
        if let Some(service) = state.service(&id).cloned() {
            reconcile_one(state, &service, now);
        }
    }
}

fn reconcile_one(state: &mut State, service: &Service, now: Time) {
    if !service.enabled {
        if service.instance.is_some() || service.next.is_some() {
            stop_all(state, service, ServiceHealth::Stopped, now);
        }
        return;
    }
    if service.health == ServiceHealth::Broken {
        return;
    }
    let main = main_of(state, service);
    let Some(instance) = &service.instance else {
        start(state, service, main, now);
        return;
    };
    let limit = state.policy().unhealthy_checks;
    if instance.failed_checks >= limit {
        restart_or_break(state, service, instance, now);
    } else if service
        .next
        .as_ref()
        .is_some_and(|next| next.failed_checks >= limit)
    {
        reject_deploy(state, service, now);
    } else if service.def.auto_deploy
        && service.next.is_none()
        && main.is_some()
        && main != instance.commit
        && main != service.rejected
    {
        deploy(state, service, main, now);
    }
}

/// The commit a service of a project runs: the project's main, when it has one.
fn main_of(state: &State, service: &Service) -> Option<CommitSha> {
    service
        .project
        .as_ref()
        .and_then(|p| state.project(p))
        .and_then(|p| p.main.clone())
}

fn queue_start(state: &mut State, service: &Service, commit: Option<CommitSha>, now: Time) {
    state.queue_effect(
        EffectKind::ServiceStart {
            service: service.id.clone(),
            project: service.project.clone(),
            commit,
        },
        now,
    );
}

fn start(state: &mut State, service: &Service, commit: Option<CommitSha>, now: Time) {
    queue_start(state, service, commit.clone(), now);
    if let Some(s) = state.service_mut(&service.id) {
        s.instance = Some(Instance::new(commit, now));
        s.health = ServiceHealth::Starting;
    }
}

/// Asks for every instance of a service to be stopped.
pub(super) fn stop_effect(state: &mut State, service: &ServiceId, now: Time) {
    state.queue_effect(
        EffectKind::ServiceStop {
            service: service.clone(),
            commit: None,
        },
        now,
    );
}

fn stop_all(state: &mut State, service: &Service, health: ServiceHealth, now: Time) {
    stop_effect(state, &service.id, now);
    if let Some(s) = state.service_mut(&service.id) {
        s.instance = None;
        s.next = None;
        s.health = health;
    }
}

fn restart_or_break(state: &mut State, service: &Service, instance: &Instance, now: Time) {
    if service.may_restart(now) {
        queue_start(state, service, instance.commit.clone(), now);
        if let Some(s) = state.service_mut(&service.id) {
            s.restarts.push(now);
            s.instance = Some(Instance::new(instance.commit.clone(), now));
            s.health = ServiceHealth::Starting;
        }
        state.emit(
            &format!("service/{}", service.id),
            EventKind::ServiceRestarted,
            json!({}),
            Actor::Kernel,
            now,
        );
        return;
    }
    stop_all(state, service, ServiceHealth::Broken, now);
    state.open_incident(
        IncidentKind::ServiceBroken,
        &format!("service:{}", service.id),
        &format!(
            "{} was restarted {} times in an hour and is still unhealthy",
            service.id, service.def.restart_max_per_hour
        ),
        vec![format!("service/{}", service.id)],
        now,
    );
    state.emit(
        &format!("service/{}", service.id),
        EventKind::ServiceBroken,
        json!({}),
        Actor::Kernel,
        now,
    );
}

fn deploy(state: &mut State, service: &Service, main: Option<CommitSha>, now: Time) {
    queue_start(state, service, main.clone(), now);
    if let Some(s) = state.service_mut(&service.id) {
        s.next = Some(Instance::new(main, now));
    }
}

fn reject_deploy(state: &mut State, service: &Service, now: Time) {
    let Some(next) = &service.next else {
        return;
    };
    state.queue_effect(
        EffectKind::ServiceStop {
            service: service.id.clone(),
            commit: next.commit.clone(),
        },
        now,
    );
    if let Some(s) = state.service_mut(&service.id) {
        s.next = None;
        s.rejected = next.commit.clone();
    }
    state.open_incident(
        IncidentKind::ServiceBroken,
        &format!("service:{}:deploy", service.id),
        &format!("the new version of {} never became healthy", service.id),
        vec![format!("service/{}", service.id)],
        now,
    );
}

/// A health check was seen. It is about the new instance when `commit` names it, else about
/// the current one; a check of a service with nothing running changes nothing.
pub(super) fn observe(
    state: &mut State,
    id: &ServiceId,
    healthy: bool,
    commit: Option<&CommitSha>,
    now: Time,
) -> Handled {
    let Some(service) = state.service(id).cloned() else {
        return refuse(RefusalCode::UnknownService, format!("no service {id}"));
    };
    state.emit(
        &format!("service/{id}"),
        EventKind::ServiceHealth,
        json!({ "healthy": healthy }),
        Actor::Adapter,
        now,
    );
    let about_next =
        commit.is_some() && service.next.as_ref().and_then(|n| n.commit.as_ref()) == commit;
    if about_next && healthy {
        promote(state, &service, now);
    } else if let Some(s) = state.service_mut(id) {
        let target = if about_next {
            &mut s.next
        } else {
            &mut s.instance
        };
        let Some(instance) = target else {
            return Ok(Reply::Done);
        };
        instance.failed_checks = if healthy {
            0
        } else {
            instance.failed_checks.saturating_add(1)
        };
        if !about_next {
            s.health = if healthy {
                ServiceHealth::Healthy
            } else {
                ServiceHealth::Unhealthy
            };
        }
    }
    Ok(Reply::Done)
}

/// The new instance is healthy: it becomes the current one and only now is the old one stopped.
fn promote(state: &mut State, service: &Service, now: Time) {
    let old = service.instance.as_ref().and_then(|i| i.commit.clone());
    state.queue_effect(
        EffectKind::ServiceStop {
            service: service.id.clone(),
            commit: old,
        },
        now,
    );
    if let Some(s) = state.service_mut(&service.id) {
        s.instance = s.next.take();
        s.health = ServiceHealth::Healthy;
    }
}

/// A start that could not even be attempted counts as an unhealthy check.
pub(super) fn start_result(
    state: &mut State,
    id: &ServiceId,
    commit: Option<&CommitSha>,
    result: &EffectResult,
    now: Time,
) {
    if matches!(result, EffectResult::Failed(_)) {
        let _ = observe(state, id, false, commit, now);
    }
}

/// A person switches a service. Enabling a broken one gives it a fresh start.
pub(super) fn set_enabled(state: &mut State, id: &ServiceId, enabled: bool, now: Time) -> Handled {
    let Some(service) = state.service_mut(id) else {
        return refuse(RefusalCode::UnknownService, format!("no service {id}"));
    };
    service.enabled = enabled;
    if enabled && service.health == ServiceHealth::Broken {
        service.health = ServiceHealth::Stopped;
        service.restarts.clear();
    }
    state.emit(
        &format!("service/{id}"),
        EventKind::ServiceDesired,
        json!({ "enabled": enabled }),
        Actor::Person,
        now,
    );
    Ok(Reply::Done)
}
