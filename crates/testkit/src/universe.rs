//! The world outside the kernel, as the simulation plays it: the forge with its toy
//! repositories, the host with its workspaces and services, and the agent runtime's meters.
//! One `Universe` behind one lock is shared by the fakes the engine calls (`SimForge`,
//! `SimHost`, `ScriptedRuntime`) and by the fake runner and the world, which read and change it
//! between steps. Faults are set here: a forge that is down, says no, is slow, or reports the
//! base moved.
//!
//! By the build design the scripted runtime belongs in the `adapters` crate (a second
//! implementation of the runtime trait). Until that crate has it, only this test fake exists.

use crate::repo::{Files, Repo};
use domain::manifest::MANIFEST_MAX;
use domain::model::account::Reading;
use domain::model::effect::{MergeRequest, StatusState};
use domain::types::{AccountId, CommitSha, ForgeId, ProjectId, ServiceId, TicketId};
use engine::{AdapterError, Adapters, AgentRuntime, Forge, Host, MainSeen, MergeAnswer, RepoFile};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How a fake answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Works,
    /// The other side cannot be reached (`AdapterError::Unavailable`).
    Down,
    /// The other side answers no (`AdapterError::Refused`).
    SaysNo,
    /// The call takes this many milliseconds of real time, then works.
    Slow(u64),
}

/// A ticket's branch as the runner keeps it in its workspace.
#[derive(Clone, Debug)]
pub struct Branch {
    pub base: CommitSha,
    pub head: CommitSha,
    /// What the change wrote on top of the base.
    pub writes: Files,
    /// The forge has the branch (a change request was opened for it).
    pub pushed: bool,
}

/// One merge the forge was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeLog {
    pub project: ProjectId,
    pub ticket: TicketId,
    pub candidate: CommitSha,
    pub expect_main: CommitSha,
    /// `main` moved to the candidate because of this call.
    pub moved: bool,
}

#[derive(Default)]
pub struct Universe {
    pub repos: BTreeMap<ProjectId, Repo>,
    pub branches: BTreeMap<TicketId, Branch>,
    pub open_changes: BTreeSet<TicketId>,
    pub salvage: BTreeMap<TicketId, CommitSha>,
    /// Workspaces that were removed, with whether unpushed commits were to be kept.
    pub removed: Vec<(TicketId, bool)>,
    pub merges: Vec<MergeLog>,
    pub services: BTreeMap<ServiceId, i64>,
    pub forge_mode: BTreeMap<ForgeId, Mode>,
    pub host_mode: Option<Mode>,
    pub runtime_mode: Option<Mode>,
    /// The forge answers "the base moved" to this many merges, and moves `main` each time.
    pub lag_base_moved: u32,
    /// Every call an adapter was asked to make, in order.
    pub calls: Vec<String>,
    /// The words that went out with those calls: branch names, titles, reasons, payloads.
    pub sent: Vec<String>,
    /// Calls the forge refused (it said no): their effect ends as failed and is not tried again.
    pub refused: BTreeSet<String>,
    pub readings: BTreeMap<AccountId, Reading>,
    pub credential_ok: BTreeMap<AccountId, bool>,
    /// Forges whose probe says no.
    pub forge_refused: BTreeSet<ForgeId>,
}

pub type Shared = Arc<Mutex<Universe>>;

pub fn shared() -> Shared {
    Arc::new(Mutex::new(Universe::default()))
}

pub fn lock(u: &Shared) -> MutexGuard<'_, Universe> {
    u.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Universe {
    pub fn repo(&mut self, project: &ProjectId) -> &mut Repo {
        self.repos.entry(project.clone()).or_default()
    }

    /// How many calls start with `prefix`.
    pub fn count(&self, prefix: &str) -> usize {
        self.calls.iter().filter(|c| c.starts_with(prefix)).count()
    }
}

/// A call whose answer comes late: the request was carried out, and the caller hears of it
/// only when this is dropped, at the end of the call.
pub struct Late(Duration);

impl Drop for Late {
    fn drop(&mut self) {
        if !self.0.is_zero() {
            std::thread::sleep(self.0);
        }
    }
}

/// Applies a mode before a call: a pause, or an error.
fn gate(mode: Mode) -> Result<Late, AdapterError> {
    match mode {
        Mode::Works => Ok(Late(Duration::ZERO)),
        Mode::Down => Err(AdapterError::Unavailable("cannot be reached".to_string())),
        Mode::SaysNo => Err(AdapterError::Refused("it said no".to_string())),
        // The request is carried out and the answer is late: the usual way a call times out.
        Mode::Slow(ms) => Ok(Late(Duration::from_millis(ms))),
    }
}

pub struct SimForge {
    pub id: ForgeId,
    pub world: Shared,
}

impl SimForge {
    fn enter(&self, what: String) -> Result<Late, AdapterError> {
        let mode = {
            let mut u = lock(&self.world);
            let mode = u.forge_mode.get(&self.id).copied().unwrap_or(Mode::Works);
            if mode == Mode::SaysNo {
                u.refused.insert(what.clone());
            }
            u.calls.push(what);
            mode
        };
        gate(mode)
    }
}

impl Forge for SimForge {
    fn read_main(&self, project: &ProjectId) -> Result<MainSeen, AdapterError> {
        let _late = self.enter(format!("main {project}"))?;
        let mut u = lock(&self.world);
        let repo = u.repo(project);
        let commit = repo.main.clone();
        let tree = repo.tree(&commit);
        Ok(MainSeen { commit, tree })
    }
    fn read_file(
        &self,
        project: &ProjectId,
        commit: &CommitSha,
        path: &str,
    ) -> Result<RepoFile, AdapterError> {
        let _late = self.enter(format!("manifest {project}"))?;
        let files = lock(&self.world).repo(project).files(commit);
        let folder = format!("{path}/");
        Ok(match files.get(path) {
            Some(content) if content.len() as u64 > MANIFEST_MAX => RepoFile::TooLarge,
            Some(content) => RepoFile::File(content.clone().into_bytes()),
            None if files.keys().any(|p| p.starts_with(&folder)) => RepoFile::Folder,
            None => RepoFile::Missing,
        })
    }
    fn merge(&self, request: &MergeRequest) -> Result<MergeAnswer, AdapterError> {
        let _late = self.enter(format!("merge {}", request.ticket()))?;
        let mut u = lock(&self.world);
        let project = request.project().clone();
        let lagging = u.lag_base_moved > 0;
        if lagging {
            u.lag_base_moved -= 1;
        }
        let repo = u.repo(&project);
        let duplicate = repo.merged.contains(request.candidate());
        let answer = if duplicate {
            // The same merge asked for again: it was done, and is done.
            MergeAnswer::Merged
        } else if lagging || repo.main != *request.expect_main() {
            if lagging {
                let n = repo.merged.len();
                repo.push_outside("lag", &format!("someone else pushed {n}"));
            }
            MergeAnswer::BaseMoved
        } else if !repo.has(request.candidate()) {
            return Err(AdapterError::Refused("no such commit".to_string()));
        } else {
            repo.main = request.candidate().clone();
            repo.merged.insert(request.candidate().clone());
            MergeAnswer::Merged
        };
        u.merges.push(MergeLog {
            project,
            ticket: request.ticket().clone(),
            candidate: request.candidate().clone(),
            expect_main: request.expect_main().clone(),
            moved: answer == MergeAnswer::Merged && !duplicate,
        });
        Ok(answer)
    }

    fn open_change(
        &self,
        _project: &ProjectId,
        ticket: &TicketId,
        branch: &str,
        _head: &CommitSha,
        title: &str,
    ) -> Result<(), AdapterError> {
        let _late = self.enter(format!("open {ticket}"))?;
        let mut u = lock(&self.world);
        u.sent.extend([branch.to_string(), title.to_string()]);
        u.open_changes.insert(ticket.clone());
        if let Some(b) = u.branches.get_mut(ticket) {
            b.pushed = true;
        }
        Ok(())
    }

    fn keep_commit(&self, _project: &ProjectId, commit: &CommitSha) -> Result<(), AdapterError> {
        let _late = self.enter(format!("keep {commit}"))?;
        Ok(())
    }

    fn close_change(
        &self,
        _project: &ProjectId,
        ticket: &TicketId,
        why: &str,
    ) -> Result<(), AdapterError> {
        let _late = self.enter(format!("close {ticket}"))?;
        lock(&self.world).sent.push(why.to_string());
        lock(&self.world).open_changes.remove(ticket);
        Ok(())
    }

    fn post_status(
        &self,
        _project: &ProjectId,
        commit: &CommitSha,
        name: &str,
        _state: StatusState,
        text: &str,
    ) -> Result<(), AdapterError> {
        lock(&self.world).sent.push(text.to_string());
        self.enter(format!("status {name} {commit}")).map(|_| ())
    }

    fn probe(&self) -> Result<bool, AdapterError> {
        let _late = self.enter(format!("probe {}", self.id))?;
        Ok(!lock(&self.world).forge_refused.contains(&self.id))
    }
}

pub struct SimHost {
    pub world: Shared,
}

impl SimHost {
    fn enter(&self, what: String) -> Result<Late, AdapterError> {
        let mode = {
            let mut u = lock(&self.world);
            u.calls.push(what);
            u.host_mode.unwrap_or(Mode::Works)
        };
        gate(mode)
    }
}

impl Host for SimHost {
    fn remove_workspace(
        &self,
        _project: &ProjectId,
        ticket: &TicketId,
        salvage: bool,
    ) -> Result<(), AdapterError> {
        let _late = self.enter(format!("remove {ticket}"))?;
        let mut u = lock(&self.world);
        if let Some(branch) = u.branches.remove(ticket)
            && salvage
            && branch.head != branch.base
        {
            u.salvage.insert(ticket.clone(), branch.head);
        }
        u.removed.push((ticket.clone(), salvage));
        Ok(())
    }

    fn start_service(
        &self,
        service: &ServiceId,
        _project: Option<&ProjectId>,
        _commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        let _late = self.enter(format!("start {service}"))?;
        *lock(&self.world)
            .services
            .entry(service.clone())
            .or_insert(0) += 1;
        Ok(())
    }

    fn stop_service(
        &self,
        service: &ServiceId,
        _commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        let _late = self.enter(format!("stop {service}"))?;
        lock(&self.world).services.insert(service.clone(), 0);
        Ok(())
    }

    fn module_event(
        &self,
        module: &str,
        name: &str,
        payload: &serde_json::Value,
    ) -> Result<(), AdapterError> {
        lock(&self.world).sent.push(payload.to_string());
        self.enter(format!("module {module} {name}")).map(|_| ())
    }
}

/// The meters of the agent runtime, played from a script: the world sets the readings.
pub struct ScriptedRuntime {
    pub world: Shared,
}

impl ScriptedRuntime {
    fn enter(&self, what: String) -> Result<Late, AdapterError> {
        let mode = {
            let mut u = lock(&self.world);
            u.calls.push(what);
            u.runtime_mode.unwrap_or(Mode::Works)
        };
        gate(mode)
    }
}

impl AgentRuntime for ScriptedRuntime {
    fn usage(&self, account: &AccountId) -> Result<Reading, AdapterError> {
        let _late = self.enter(format!("usage {account}"))?;
        Ok(lock(&self.world)
            .readings
            .get(account)
            .cloned()
            .unwrap_or(Reading::Unknown))
    }

    fn probe(&self, account: &AccountId) -> Result<bool, AdapterError> {
        let _late = self.enter(format!("probe {account}"))?;
        Ok(lock(&self.world)
            .credential_ok
            .get(account)
            .copied()
            .unwrap_or(true))
    }
}

/// The engine's view of the universe: one fake forge for each id named, the host and the
/// runtime.
pub fn adapters(world: &Shared, forges: &[&str]) -> Adapters {
    let mut map: BTreeMap<ForgeId, Arc<dyn Forge>> = BTreeMap::new();
    for name in forges {
        let id = ForgeId::parse(name).expect("a forge id");
        map.insert(
            id.clone(),
            Arc::new(SimForge {
                id,
                world: world.clone(),
            }),
        );
    }
    Adapters {
        forges: map,
        host: Arc::new(SimHost {
            world: world.clone(),
        }),
        runtime: Arc::new(ScriptedRuntime {
            world: world.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> ProjectId {
        ProjectId::parse("app").unwrap()
    }

    #[test]
    fn a_down_forge_says_unavailable_and_a_working_one_records_the_call() {
        let world = shared();
        let forge = SimForge {
            id: ForgeId::parse("local").unwrap(),
            world: world.clone(),
        };
        let ticket = TicketId::parse("APP-1").unwrap();
        forge.close_change(&project(), &ticket, "because").unwrap();
        lock(&world)
            .forge_mode
            .insert(ForgeId::parse("local").unwrap(), Mode::Down);
        let err = forge.close_change(&project(), &ticket, "because");
        assert!(matches!(err, Err(AdapterError::Unavailable(_))));
        assert_eq!(lock(&world).count("close"), 2);
    }

    #[test]
    fn removing_a_workspace_with_commits_keeps_them_under_a_salvage_ref() {
        let world = shared();
        let host = SimHost {
            world: world.clone(),
        };
        let ticket = TicketId::parse("APP-1").unwrap();
        let head = crate::repo::Repo::new().commit(&CommitSha::zero(), Files::new());
        lock(&world).branches.insert(
            ticket.clone(),
            Branch {
                base: CommitSha::zero(),
                head: head.clone(),
                writes: Files::new(),
                pushed: false,
            },
        );
        host.remove_workspace(&project(), &ticket, true).unwrap();
        assert_eq!(lock(&world).salvage.get(&ticket), Some(&head));
    }
}
