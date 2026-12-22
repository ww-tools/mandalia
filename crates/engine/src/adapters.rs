//! What the engine asks of the world, as traits: the forge (where changes are published), the
//! host (workspaces and services on the machine) and the agent runtime's meters. Each trait
//! has exactly the calls the domain's effects and readings need, and nothing more (B35).
//!
//! The real implementations live in the `adapters` crate; the simulation kit has fakes.
//! Calls are blocking. The outbox executor makes them on its own threads, with a timeout,
//! and never while it holds the engine lock.

use domain::model::account::Reading;
use domain::model::effect::{EffectKind, EffectResult, MergeRequest, StatusState};
use domain::types::{AccountId, CommitSha, ForgeId, ProjectId, ServiceId, TicketId, TreeHash};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Why a call did not give an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdapterError {
    /// The other side could not be reached or did not answer: the engine tries again later,
    /// with a growing wait.
    Unavailable(String),
    /// The other side answered and said no. The engine records that as the effect's result
    /// and the domain decides what it means (a refused merge is `environment/forge_error`).
    Refused(String),
}

/// How a merge ended when the forge answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeAnswer {
    /// `main` moved to the candidate.
    Merged,
    /// `main` was no longer the commit the candidate was built on.
    BaseMoved,
}

/// Where a project's `main` is, as the forge reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MainSeen {
    pub commit: CommitSha,
    pub tree: TreeHash,
}

/// A place changes are published to (spec 03 section 2). One value per connection.
pub trait Forge: Send + Sync {
    /// The commit and tree `main` of the project is at now. The tick asks this on an interval,
    /// and tells the state when it is not what the state knows (`Command::MainMoved`).
    fn read_main(&self, project: &ProjectId) -> Result<MainSeen, AdapterError>;
    /// Compare-and-swap of `main` from `expect_main` to `candidate` (ADR 0001 point 6).
    fn merge(&self, request: &MergeRequest) -> Result<MergeAnswer, AdapterError>;
    fn open_change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        branch: &str,
        head: &CommitSha,
        title: &str,
    ) -> Result<(), AdapterError>;
    fn close_change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        why: &str,
    ) -> Result<(), AdapterError>;
    /// A status for people to read; the kernel never depends on it.
    fn post_status(
        &self,
        project: &ProjectId,
        commit: &CommitSha,
        name: &str,
        state: StatusState,
        text: &str,
    ) -> Result<(), AdapterError>;
}

/// The machine the work runs on: ticket workspaces, project services and module events.
pub trait Host: Send + Sync {
    /// Removes a ticket's workspace; with `salvage`, unpushed commits are kept first.
    fn remove_workspace(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        salvage: bool,
    ) -> Result<(), AdapterError>;
    fn start_service(
        &self,
        service: &ServiceId,
        project: Option<&ProjectId>,
        commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError>;
    /// Stops the instance at `commit`, or every instance when none is named.
    fn stop_service(
        &self,
        service: &ServiceId,
        commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError>;
    fn module_event(
        &self,
        module: &str,
        name: &str,
        payload: &serde_json::Value,
    ) -> Result<(), AdapterError>;
}

/// What the engine reads from an AI account: how much of it is used, and whether its
/// credential still works. Running an agent is the runner's business, not the engine's.
pub trait AgentRuntime: Send + Sync {
    fn usage(&self, account: &AccountId) -> Result<Reading, AdapterError>;
    fn probe(&self, account: &AccountId) -> Result<bool, AdapterError>;
}

/// Everything the engine can call.
#[derive(Clone)]
pub struct Adapters {
    pub forges: BTreeMap<ForgeId, Arc<dyn Forge>>,
    pub host: Arc<dyn Host>,
    pub runtime: Arc<dyn AgentRuntime>,
}

impl Adapters {
    /// Performs one effect. `forge` is the connection of the effect's project, when it has one.
    pub(crate) fn execute(
        &self,
        forge: Option<&ForgeId>,
        kind: &EffectKind,
    ) -> Result<EffectResult, AdapterError> {
        let connection = || -> Result<&Arc<dyn Forge>, AdapterError> {
            forge
                .and_then(|id| self.forges.get(id))
                .ok_or_else(|| AdapterError::Refused("no connection to a forge for it".into()))
        };
        match kind {
            EffectKind::ForgeMerge(request) => Ok(match connection()?.merge(request)? {
                MergeAnswer::Merged => EffectResult::Merged,
                MergeAnswer::BaseMoved => EffectResult::BaseMoved,
            }),
            EffectKind::ForgeOpenChange {
                project,
                ticket,
                branch,
                head,
                title,
            } => connection()?
                .open_change(project, ticket, branch, head, title)
                .map(|()| EffectResult::Done),
            EffectKind::ForgeCloseChange {
                project,
                ticket,
                why,
            } => connection()?
                .close_change(project, ticket, why)
                .map(|()| EffectResult::Done),
            EffectKind::ForgePostStatus {
                project,
                commit,
                name,
                state,
                text,
            } => connection()?
                .post_status(project, commit, name, *state, text)
                .map(|()| EffectResult::Done),
            EffectKind::WorkspaceRemove {
                project,
                ticket,
                salvage,
            } => self
                .host
                .remove_workspace(project, ticket, *salvage)
                .map(|()| EffectResult::Done),
            EffectKind::ServiceStart {
                service,
                project,
                commit,
            } => self
                .host
                .start_service(service, project.as_ref(), commit.as_ref())
                .map(|()| EffectResult::Done),
            EffectKind::ServiceStop { service, commit } => self
                .host
                .stop_service(service, commit.as_ref())
                .map(|()| EffectResult::Done),
            EffectKind::ModuleEvent {
                module,
                name,
                payload,
            } => self
                .host
                .module_event(module, name, payload)
                .map(|()| EffectResult::Done),
        }
    }
}

/// The ticket a forge call is about. At most one call for a ticket is in flight at a time, so
/// that a later call (the close) is never overtaken by an earlier one that is still running (the
/// open).
pub(crate) fn forge_ticket(kind: &EffectKind) -> Option<&TicketId> {
    match kind {
        EffectKind::ForgeMerge(request) => Some(request.ticket()),
        EffectKind::ForgeOpenChange { ticket, .. }
        | EffectKind::ForgeCloseChange { ticket, .. } => Some(ticket),
        EffectKind::ForgePostStatus { .. }
        | EffectKind::WorkspaceRemove { .. }
        | EffectKind::ServiceStart { .. }
        | EffectKind::ServiceStop { .. }
        | EffectKind::ModuleEvent { .. } => None,
    }
}

/// The project an effect is about, when it is about one: the engine looks up its forge.
pub(crate) fn project_of(kind: &EffectKind) -> Option<&ProjectId> {
    match kind {
        EffectKind::ForgeMerge(request) => Some(request.project()),
        EffectKind::ForgeOpenChange { project, .. }
        | EffectKind::ForgeCloseChange { project, .. }
        | EffectKind::ForgePostStatus { project, .. } => Some(project),
        EffectKind::WorkspaceRemove { .. }
        | EffectKind::ServiceStart { .. }
        | EffectKind::ServiceStop { .. }
        | EffectKind::ModuleEvent { .. } => None,
    }
}
