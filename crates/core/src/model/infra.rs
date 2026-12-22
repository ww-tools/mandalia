//! Projects, runners, incidents and artifacts.

use crate::manifest::Manifest;
use crate::time::Time;
use crate::types::{
    ArtifactId, BlobHash, CommitSha, ForgeId, IncidentId, ProjectId, ProjectKey, RunId, RunnerId,
    StepId, TicketId, TreeHash,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub key: ProjectKey,
    pub name: String,
    pub forge: ForgeId,
    pub remote: Option<String>,
    pub default_branch: String,
    /// The commit and tree `main` points at.
    pub main: Option<CommitSha>,
    pub main_tree: Option<TreeHash>,
    /// True for the project that is the factory's own source (the self-work share applies).
    pub kernel_project: bool,
    /// The p0 ticket that repairs a broken base; no `change` work is dispatched meanwhile.
    pub base_broken: Option<TicketId>,
    pub manifest: Manifest,
    pub next_ticket: u32,
    /// The person's own folder this project was assigned, if any.
    pub folder: Option<String>,
    pub merge_queue: Vec<TicketId>,
    /// Rounds spent rebuilding the candidate for the head of the queue.
    pub merge_rounds: u32,
    /// The commits `main` pointed at before, oldest first, at most `MAIN_HISTORY` of them.
    /// A pure state machine cannot ask the forge which of two commits is newer, so what it
    /// has already seen as `main` is what it knows to be older.
    #[serde(default)]
    pub main_before: Vec<CommitSha>,
    /// An older commit the forge reported as `main`, once: believed if it is reported again
    /// straight away, which is how a real rewind of `main` tells itself from a late answer.
    #[serde(default)]
    pub main_doubt: Option<CommitSha>,
    /// The commit of `main` the manifest file was last read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_at: Option<CommitSha>,
    /// True when the manifest in force is the one a file on `main` gave.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manifest_from_file: bool,
    /// What that file holds that was not understood, such as a key this release does not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manifest_warnings: Vec<String>,
    /// The person stopped using it. The row and its history stay, so that its id, its short
    /// name and the numbers of its requests are never given out twice; adding the same code
    /// again brings it back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// How many earlier values of `main` a project remembers.
pub(crate) const MAIN_HISTORY: usize = 64;

impl Project {
    pub fn new(id: ProjectId, key: ProjectKey, name: &str, forge: ForgeId) -> Project {
        let manifest = Manifest::default_for(&key);
        Project {
            id,
            key,
            name: name.to_string(),
            forge,
            remote: None,
            default_branch: manifest.default_branch.clone(),
            main: None,
            main_tree: None,
            kernel_project: false,
            base_broken: None,
            manifest,
            next_ticket: 1,
            folder: None,
            merge_queue: Vec::new(),
            merge_rounds: 0,
            main_before: Vec::new(),
            main_doubt: None,
            manifest_at: None,
            manifest_from_file: false,
            manifest_warnings: Vec::new(),
            removed: false,
        }
    }

    /// Moves `main`, remembering where it was.
    pub(crate) fn set_main(&mut self, sha: CommitSha, tree: TreeHash) {
        if let Some(old) = self.main.take()
            && old != sha
        {
            self.main_before.retain(|seen| seen != &old);
            self.main_before.push(old);
            let over = self.main_before.len().saturating_sub(MAIN_HISTORY);
            self.main_before.drain(..over);
        }
        self.main_before.retain(|seen| seen != &sha);
        self.main = Some(sha);
        self.main_tree = Some(tree);
        self.main_doubt = None;
    }

    /// The next ticket id, `KEY-n`; the counter lives here so a replay makes the same ids.
    pub(crate) fn take_ticket_id(&mut self) -> TicketId {
        let id = TicketId::new(self.key.clone(), self.next_ticket);
        self.next_ticket = self.next_ticket.saturating_add(1);
        id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecMode {
    Container,
    Native,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runner {
    pub id: RunnerId,
    pub labels: Vec<String>,
    /// Weight units it can carry.
    pub capacity: u32,
    pub modes: Vec<ExecMode>,
    #[serde(default)]
    pub holds_credentials: bool,
    pub last_seen: Time,
}

impl Runner {
    /// True when the runner has every label a step asks for.
    pub(crate) fn has_labels(&self, wanted: &[String]) -> bool {
        wanted.iter().all(|label| self.labels.contains(label))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentKind {
    Stall,
    Invariant,
    Environment,
    BaseBroken,
    MergeRounds,
    Phase,
    ServiceBroken,
    Credential,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentState {
    Open,
    Cleared,
}

/// The ticks whose recorded inputs an incident captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayRange {
    pub from_tick: u64,
    pub to_tick: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incident {
    pub id: IncidentId,
    pub kind: IncidentKind,
    /// The same fingerprint seen again bumps the count instead of making a new incident.
    pub fingerprint: String,
    pub summary: String,
    /// More to read for a person who wants it; empty when there is nothing more to say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// What it names: tickets, runners, accounts, as text.
    pub subjects: Vec<String>,
    pub first: Time,
    pub last: Time,
    pub count: u32,
    pub state: IncidentState,
    pub replay: Option<ReplayRange>,
}

impl Incident {
    pub fn open(
        id: IncidentId,
        kind: IncidentKind,
        fingerprint: &str,
        summary: &str,
        subjects: Vec<String>,
        now: Time,
    ) -> Incident {
        Incident {
            id,
            kind,
            fingerprint: fingerprint.to_string(),
            summary: summary.to_string(),
            detail: String::new(),
            subjects,
            first: now,
            last: now,
            count: 1,
            state: IncidentState::Open,
            replay: None,
        }
    }

    pub(crate) fn seen_again(&mut self, now: Time) {
        self.last = now;
        self.count = self.count.saturating_add(1);
        self.state = IncidentState::Open;
    }

    pub(crate) fn is_open(&self) -> bool {
        self.state == IncidentState::Open
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub id: ArtifactId,
    pub ticket: Option<TicketId>,
    pub run: Option<RunId>,
    pub step: Option<StepId>,
    pub name: String,
    pub blob: BlobHash,
    pub created: Time,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_ids_count_up_per_project() {
        let mut p = Project::new(
            ProjectId::parse("app").unwrap(),
            ProjectKey::parse("APP").unwrap(),
            "App",
            ForgeId::parse("local").unwrap(),
        );
        assert_eq!(p.take_ticket_id().to_string(), "APP-1");
        assert_eq!(p.take_ticket_id().to_string(), "APP-2");
        assert_eq!(p.next_ticket, 3);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), p);
    }

    #[test]
    fn a_runner_needs_every_label() {
        let r = Runner {
            id: RunnerId::parse("builtin").unwrap(),
            labels: vec!["linux".into(), "docker".into()],
            capacity: 8,
            modes: vec![ExecMode::Container],
            holds_credentials: false,
            last_seen: Time::EPOCH,
        };
        assert!(r.has_labels(&["docker".to_string()]));
        assert!(r.has_labels(&[]));
        assert!(!r.has_labels(&["docker".to_string(), "gpu".to_string()]));
    }

    #[test]
    fn an_incident_seen_again_counts() {
        let mut i = Incident::open(
            IncidentId::new(1),
            IncidentKind::Stall,
            "stall:app",
            "s",
            vec![],
            Time::EPOCH,
        );
        i.state = IncidentState::Cleared;
        i.seen_again(Time::from_millis(5));
        assert_eq!(
            (i.count, i.is_open(), i.last),
            (2, true, Time::from_millis(5))
        );
        let json = serde_json::to_string(&i).unwrap();
        assert_eq!(serde_json::from_str::<Incident>(&json).unwrap(), i);
    }
}
