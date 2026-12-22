//! The audit event and the registry of its kinds (L12: open kinds, validated in code).
//!
//! Kinds are strings in storage so an old row stays readable, but code makes them only
//! from [`EventKind`], so a kind that is not registered cannot be written.

use crate::time::Time;
use crate::types::{AttemptId, RunnerId};
use serde::{Deserialize, Serialize};

macro_rules! event_kinds {
    ($($variant:ident => $text:literal),+ $(,)?) => {
        /// Every kind of audit event the kernel writes.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum EventKind {
            $($variant),+
        }

        impl EventKind {
            pub const ALL: &'static [EventKind] = &[$(EventKind::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(EventKind::$variant => $text),+
                }
            }

            /// The registered kind a stored string names, if it is one of ours.
            pub fn parse(text: &str) -> Option<EventKind> {
                match text {
                    $($text => Some(EventKind::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

event_kinds! {
    ProjectAdded => "project.added",
    ProjectRemoved => "project.removed",
    ProjectManifestSet => "project.manifest_set",
    ProjectBaseBroken => "project.base_broken",
    ProjectBaseRestored => "project.base_restored",
    ProjectMainStale => "project.main_stale",
    TicketCreated => "ticket.created",
    TicketDuplicate => "ticket.duplicate",
    TicketStarted => "ticket.started",
    TicketDone => "ticket.done",
    TicketCancelled => "ticket.cancelled",
    TicketParked => "ticket.parked",
    TicketRestarted => "ticket.restarted",
    TicketAnswered => "ticket.answered",
    TicketProfileRaised => "ticket.profile_raised",
    TicketDiagnosed => "ticket.diagnosed",
    TicketSplit => "ticket.split",
    DiscoveredFiled => "discovered.filed",
    DraftCreated => "draft.created",
    DraftRevised => "draft.revised",
    DraftReady => "draft.ready",
    DraftQuestion => "draft.question",
    DraftFailed => "draft.failed",
    DraftStarted => "draft.started",
    DraftDropped => "draft.dropped",
    ProjectOnboardStarted => "project.onboard_started",
    ProjectOnboardReady => "project.onboard_ready",
    ProjectOnboardFailed => "project.onboard_failed",
    ProjectOnboardAccepted => "project.onboard_accepted",
    QuestionAsked => "question.asked",
    RunStarted => "run.started",
    RunFinished => "run.finished",
    StepAppended => "step.appended",
    AttemptLeased => "attempt.leased",
    AttemptFinished => "attempt.finished",
    BriefNotesCut => "brief.notes_cut",
    AttemptCancelRequested => "attempt.cancel_requested",
    WaitExpired => "wait.expired",
    VerifyGateResult => "verify.gate_result",
    VerifyBaseBroken => "verify.base_broken",
    ReviewVerdict => "review.verdict",
    ReviewFindingDowngraded => "review.finding_downgraded",
    FlakeSighting => "flake.sighting",
    FlakeTicketFiled => "flake.ticket_filed",
    FindingClassFiled => "finding.class_filed",
    EvalCaseKept => "eval.case_kept",
    MergeQueued => "merge.queued",
    MergeCandidate => "merge.candidate",
    MergeMerged => "merge.merged",
    MergeBaseMoved => "merge.base_moved",
    MergeConflict => "merge.conflict",
    EffectQueued => "effect.queued",
    EffectDone => "effect.done",
    EffectApplied => "effect.applied",
    IncidentOpened => "incident.opened",
    IncidentCleared => "incident.cleared",
    RunnerRegistered => "runner.registered",
    UsageReading => "usage.reading",
    UsageHold => "usage.hold",
    UsageReleased => "usage.released",
    CredentialProbe => "credential.probe",
    CredentialSet => "credential.set",
    CredentialRemoved => "credential.removed",
    TermsAccepted => "terms.accepted",
    ServiceDesired => "service.desired",
    ServiceHealth => "service.health",
    ServiceRestarted => "service.restarted",
    ServiceBroken => "service.broken",
    ServiceRemoved => "service.removed",
    ScheduleFired => "schedule.fired",
    ScheduleSkipped => "schedule.skipped",
    ScheduleCaughtUp => "schedule.caught_up",
    ScheduleRemoved => "schedule.removed",
    ArtifactPublished => "artifact.published",
    WorkspaceRemoved => "workspace.removed",
    PolicySet => "policy.set",
    EnginePaused => "engine.paused",
    EngineResumed => "engine.resumed",
    TickStalled => "tick.stalled",
    StatePruned => "state.pruned",
}

/// Who did it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    Kernel,
    Person,
    Runner(RunnerId),
    Attempt(AttemptId),
    Adapter,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// What it is about: `ticket/APP-1`, `run/r-3`, `project/app`.
    pub stream: String,
    /// A registered kind; kept as text so rows from other releases still load.
    pub kind: String,
    /// The payload's schema version.
    pub schema: u32,
    pub payload: serde_json::Value,
    pub actor: Actor,
    pub at: Time,
}

impl Event {
    pub fn new(
        stream: &str,
        kind: EventKind,
        payload: serde_json::Value,
        actor: Actor,
        at: Time,
    ) -> Event {
        Event {
            stream: stream.to_string(),
            kind: kind.as_str().to_string(),
            schema: 1,
            payload,
            actor,
            at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn l12_every_kind_is_registered_once_and_round_trips() {
        let mut seen = BTreeSet::new();
        for kind in EventKind::ALL {
            let text = kind.as_str();
            assert!(seen.insert(text), "{text} is registered twice");
            assert_eq!(EventKind::parse(text), Some(*kind));
            let (area, name) = text.split_once('.').unwrap();
            for part in [area, name] {
                assert!(
                    !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                    "{text}"
                );
            }
        }
        assert_eq!(seen.len(), EventKind::ALL.len());
    }

    #[test]
    fn l12_an_unknown_stored_kind_still_loads() {
        let json = r#"{"stream":"x","kind":"from.the.future","schema":9,"payload":{"a":1},"actor":"kernel","at":5}"#;
        let event: Event = serde_json::from_str(json).unwrap();
        assert_eq!(EventKind::parse(&event.kind), None);
        assert_eq!(serde_json::to_string(&event.at).unwrap(), "5");
    }

    #[test]
    fn an_event_round_trips() {
        let e = Event::new(
            "ticket/APP-1",
            EventKind::TicketCreated,
            serde_json::json!({"title": "t"}),
            Actor::Runner(RunnerId::parse("builtin").unwrap()),
            Time::from_millis(7),
        );
        assert_eq!(EventKind::parse(&e.kind), Some(EventKind::TicketCreated));
        assert_eq!(
            serde_json::from_str::<Event>(&serde_json::to_string(&e).unwrap()).unwrap(),
            e
        );
    }
}
