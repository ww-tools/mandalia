//! The outside world where nothing is connected: every call answers "not connected", so the
//! engine tries again later and nothing is taken for done or for refused. `replay` runs
//! against it, and `serve` for what has no adapter yet (code host services).

use config::Config;
use domain::model::account::Reading;
use domain::model::effect::{MergeRequest, StatusState};
use domain::types::{AccountId, CommitSha, ForgeId, ProjectId, ServiceId, TicketId};
use engine::{AdapterError, Adapters, AgentRuntime, Forge, Host, MainSeen, MergeAnswer, RepoFile};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The connection a project gets when the settings name no code host.
pub(crate) const LOCAL_FORGE: &str = "local";

struct NotConnected;

fn not_connected<T>(what: &str) -> Result<T, AdapterError> {
    Err(AdapterError::Unavailable(format!(
        "{what} is not connected yet in this version."
    )))
}

impl Forge for NotConnected {
    fn probe(&self) -> Result<bool, AdapterError> {
        not_connected("The code host")
    }

    fn read_main(&self, _: &ProjectId) -> Result<MainSeen, AdapterError> {
        not_connected("The code host")
    }
    fn read_file(&self, _: &ProjectId, _: &CommitSha, _: &str) -> Result<RepoFile, AdapterError> {
        not_connected("The code host")
    }
    fn merge(&self, _: &MergeRequest) -> Result<MergeAnswer, AdapterError> {
        not_connected("The code host")
    }
    fn open_change(
        &self,
        _: &ProjectId,
        _: &TicketId,
        _: &str,
        _: &CommitSha,
        _: &str,
    ) -> Result<(), AdapterError> {
        not_connected("The code host")
    }
    fn keep_commit(&self, _: &ProjectId, _: &CommitSha) -> Result<(), AdapterError> {
        not_connected("The code host")
    }
    fn close_change(&self, _: &ProjectId, _: &TicketId, _: &str) -> Result<(), AdapterError> {
        not_connected("The code host")
    }
    fn post_status(
        &self,
        _: &ProjectId,
        _: &CommitSha,
        _: &str,
        _: StatusState,
        _: &str,
    ) -> Result<(), AdapterError> {
        not_connected("The code host")
    }
}

impl Host for NotConnected {
    fn remove_workspace(&self, _: &ProjectId, _: &TicketId, _: bool) -> Result<(), AdapterError> {
        not_connected("The work folders")
    }
    fn start_service(
        &self,
        _: &ServiceId,
        _: Option<&ProjectId>,
        _: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        not_connected("Running services")
    }
    fn stop_service(&self, _: &ServiceId, _: Option<&CommitSha>) -> Result<(), AdapterError> {
        not_connected("Running services")
    }
    fn module_event(&self, _: &str, _: &str, _: &Value) -> Result<(), AdapterError> {
        not_connected("Modules")
    }
}

impl AgentRuntime for NotConnected {
    fn usage(&self, _: &AccountId) -> Result<Reading, AdapterError> {
        not_connected("The AI account")
    }
    fn probe(&self, _: &AccountId) -> Result<bool, AdapterError> {
        not_connected("The AI account")
    }
}

/// The ids of the connections the settings name, with the local one.
pub(crate) fn forge_ids(config: &Config) -> Vec<ForgeId> {
    config
        .forge
        .iter()
        .map(|f| f.id.as_str())
        .chain([LOCAL_FORGE])
        .filter_map(|id| ForgeId::parse(id).ok())
        .collect()
}

pub(crate) fn adapters(config: &Config) -> Adapters {
    let other = Arc::new(NotConnected);
    let mut forges: BTreeMap<ForgeId, Arc<dyn Forge>> = BTreeMap::new();
    for id in forge_ids(config) {
        forges.insert(id, other.clone());
    }
    Adapters {
        forges,
        host: other.clone(),
        runtime: other,
    }
}
