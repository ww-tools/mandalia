//! Services and schedules as the kernel keeps them (spec 04 sections 11 and 12).

use crate::manifest::{ScheduleDef, ServiceDef};
use crate::time::{Span, Time};
use crate::types::{CommitSha, ProjectId, RunId, ScheduleId, ServiceId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceHealth {
    Stopped,
    Starting,
    Healthy,
    Unhealthy,
    /// Over the restart cap: an incident was recorded and nothing restarts it.
    Broken,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    pub commit: Option<CommitSha>,
    pub started: Time,
    /// Unhealthy checks in a row.
    pub failed_checks: u32,
}

impl Instance {
    pub fn new(commit: Option<CommitSha>, started: Time) -> Instance {
        Instance {
            commit,
            started,
            failed_checks: 0,
        }
    }
}

/// Desired state, and what was last observed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    pub id: ServiceId,
    /// The project that declared it; `None` for a module's service.
    pub project: Option<ProjectId>,
    pub def: ServiceDef,
    /// A service the person did not enable is never started.
    pub enabled: bool,
    pub health: ServiceHealth,
    /// When it was restarted, to enforce the cap per hour.
    pub restarts: Vec<Time>,
    pub instance: Option<Instance>,
    /// An `auto_deploy` replacement that is starting: the old instance stops only once this
    /// one is healthy.
    pub next: Option<Instance>,
    /// The commit whose deploy failed; it is not tried again until main moves.
    pub rejected: Option<CommitSha>,
}

impl Service {
    pub fn new(project: Option<ProjectId>, def: ServiceDef) -> Service {
        Service {
            id: def.id.clone(),
            project,
            def,
            enabled: false,
            health: ServiceHealth::Stopped,
            restarts: Vec::new(),
            instance: None,
            next: None,
            rejected: None,
        }
    }

    pub fn restarts_in_last_hour(&self, now: Time) -> usize {
        let from = now.minus(Span::from_hours(1));
        self.restarts
            .iter()
            .filter(|t| **t > from && **t <= now)
            .count()
    }

    /// True when another restart would stay within `max_per_hour`.
    pub(crate) fn may_restart(&self, now: Time) -> bool {
        self.restarts_in_last_hour(now) < self.def.restart_max_per_hour as usize
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: ScheduleId,
    pub project: ProjectId,
    pub def: ScheduleDef,
    /// Starts as the manifest says; a person switches it with `SetSchedule`.
    pub enabled: bool,
    pub last_fired: Option<Time>,
    /// The next firing the kernel has worked out; checked against the clock each tick.
    pub next_due: Option<Time>,
    /// The run still going from the last firing, for `overlap`.
    pub current_run: Option<RunId>,
    /// A firing that came while the last run still went and waits for it (`overlap = queue`).
    pub queued: bool,
}

impl Schedule {
    pub fn new(project: ProjectId, def: ScheduleDef, now: Time) -> Schedule {
        let next_due = def.cron.next_after(now, def.zone);
        Schedule {
            id: def.id.clone(),
            project,
            enabled: def.enabled,
            def,
            last_fired: None,
            next_due,
            current_run: None,
            queued: false,
        }
    }

    /// The firing after `after`, in the schedule's zone.
    pub(crate) fn next_after(&self, after: Time) -> Option<Time> {
        self.def.cron.next_after(after, self.def.zone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Manifest;

    #[test]
    fn restarts_are_capped_per_hour() {
        let m = Manifest::parse(crate::manifest::tests::EXAMPLE).unwrap();
        let mut s = Service::new(
            Some(ProjectId::parse("app").unwrap()),
            m.services[0].clone(),
        );
        let now = Time::EPOCH.plus(Span::from_hours(5));
        s.restarts = vec![
            now.minus(Span::from_minutes(70)),
            now.minus(Span::from_minutes(30)),
            now.minus(Span::from_minutes(10)),
        ];
        assert_eq!(s.restarts_in_last_hour(now), 2);
        assert!(s.may_restart(now));
        s.restarts.push(now);
        assert!(!s.may_restart(now));
        assert!(!s.enabled);
        assert_eq!(
            serde_json::from_str::<Service>(&serde_json::to_string(&s).unwrap()).unwrap(),
            s
        );
    }

    #[test]
    fn a_schedule_knows_its_next_firing() {
        let m = Manifest::parse(crate::manifest::tests::EXAMPLE).unwrap();
        let now = Time::parse_rfc3339("2027-01-01T12:00:00Z").unwrap();
        let s = Schedule::new(
            ProjectId::parse("app").unwrap(),
            m.schedules[0].clone(),
            now,
        );
        assert_eq!(s.next_due, Time::parse_rfc3339("2027-01-02T03:00:00Z").ok());
        assert_eq!(
            serde_json::from_str::<Schedule>(&serde_json::to_string(&s).unwrap()).unwrap(),
            s
        );
    }
}
