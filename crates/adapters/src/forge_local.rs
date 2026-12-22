//! The forge that lives in the data folder (spec 03 section 7). A merge is a
//! compare-and-swap of `main`; change requests and statuses are small files the forge keeps
//! beside the project's repository.

use crate::git::{refused, safe_ref, unavailable};
use crate::repos::{Repos, io_failed, kept_ref};
use domain::model::effect::{MergeRequest, StatusState};
use domain::names::PRODUCT;
use domain::types::{CommitSha, ProjectId, TicketId};
use engine::{AdapterError, Forge, MainSeen, MergeAnswer, RepoFile};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// A change request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub ticket: TicketId,
    pub branch: String,
    pub head: CommitSha,
    pub title: String,
    /// Why it was closed; `None` while it is open.
    pub closed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub state: StatusState,
    pub text: String,
}

#[derive(Debug)]
pub struct LocalForge {
    repos: Repos,
    records: Mutex<()>,
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, AdapterError> {
    match fs::read(path) {
        // A record cut short by a crash is the same as none: the effect is carried out again.
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_failed("reading a record", &e)),
    }
}

fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), AdapterError> {
    let failed = |e| io_failed("keeping a record", &e);
    let bytes = serde_json::to_vec(value)
        .map_err(|e| refused(format!("a record could not be written: {e}")))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    let side = path.with_extension("new");
    fs::write(&side, bytes).map_err(failed)?;
    fs::rename(&side, path).map_err(failed)
}

impl LocalForge {
    pub fn new(repos: Repos) -> LocalForge {
        LocalForge {
            repos,
            records: Mutex::new(()),
        }
    }

    fn records_dir(&self, project: &ProjectId) -> Result<PathBuf, AdapterError> {
        self.repos.git_dir(project)?;
        Ok(self.repos.bare(project).join(PRODUCT))
    }

    fn change_path(&self, project: &ProjectId, ticket: &TicketId) -> Result<PathBuf, AdapterError> {
        let dir = self.records_dir(project)?;
        Ok(dir.join("changes").join(format!("{ticket}.json")))
    }

    /// The change request of a ticket, open or closed.
    pub fn change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
    ) -> Result<Option<Change>, AdapterError> {
        load(&self.change_path(project, ticket)?)
    }

    fn status_path(
        &self,
        project: &ProjectId,
        commit: &CommitSha,
    ) -> Result<PathBuf, AdapterError> {
        let dir = self.records_dir(project)?;
        Ok(dir.join("statuses").join(format!("{commit}.json")))
    }

    #[cfg(test)]
    /// The statuses of a commit, by name.
    pub(crate) fn statuses(
        &self,
        project: &ProjectId,
        commit: &CommitSha,
    ) -> Result<BTreeMap<String, Status>, AdapterError> {
        Ok(load(&self.status_path(project, commit)?)?.unwrap_or_default())
    }

    /// `main` moved to the candidate, or it held it already (the same merge asked again).
    fn swap(
        &self,
        request: &MergeRequest,
        branch: &str,
    ) -> Result<Option<MergeAnswer>, AdapterError> {
        let project = request.project();
        let (candidate, expect) = (request.candidate(), request.expect_main());
        let now = self.repos.main(project)?.commit;
        if now != CommitSha::zero() && self.repos.reaches(project, &now, candidate)? {
            return Ok(Some(MergeAnswer::Merged));
        }
        if now != *expect {
            return Ok(Some(MergeAnswer::BaseMoved));
        }
        match self.repos.on(
            project,
            &["update-ref", branch, candidate.as_str(), expect.as_str()],
        ) {
            Ok(_) => Ok(Some(MergeAnswer::Merged)),
            // Another writer held the branch or got there first: look again.
            Err(AdapterError::Refused(why)) if why.contains("lock") => Ok(None),
            Err(other) => Err(other),
        }
    }
}

impl Forge for LocalForge {
    /// A repository on this computer asks for no credential.
    fn probe(&self) -> Result<bool, AdapterError> {
        Ok(true)
    }

    fn read_main(&self, project: &ProjectId) -> Result<MainSeen, AdapterError> {
        self.repos.main(project)
    }

    fn read_file(
        &self,
        project: &ProjectId,
        commit: &CommitSha,
        path: &str,
    ) -> Result<RepoFile, AdapterError> {
        self.repos.entry(project, commit, path)
    }

    fn merge(&self, request: &MergeRequest) -> Result<MergeAnswer, AdapterError> {
        let project = request.project();
        let (candidate, expect) = (request.candidate(), request.expect_main());
        // A worker of its own built it in its copy and sent only the branch: built here
        // from the same parts it is the same commit (ADR 0014).
        if self.repos.resolve(project, candidate.as_str())?.is_none()
            && *expect != CommitSha::zero()
        {
            self.repos.candidate(project, request.ticket(), expect)?;
        }
        if self.repos.resolve(project, candidate.as_str())?.is_none() {
            return Err(refused("the change to merge is not in the saved code"));
        }
        // `main` never goes back: the candidate must be built on what it expects.
        if *expect != CommitSha::zero()
            && (self.repos.resolve(project, expect.as_str())?.is_none()
                || !self.repos.reaches(project, candidate, expect)?)
        {
            return Err(refused(
                "the change to merge is not built on the main it names",
            ));
        }
        let branch = self.repos.main_ref(project)?;
        for attempt in 1..=20_u64 {
            if let Some(answer) = self.swap(request, &branch)? {
                return Ok(answer);
            }
            std::thread::sleep(Duration::from_millis(5 * attempt));
        }
        Err(unavailable("the main branch stayed busy"))
    }

    fn open_change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        branch: &str,
        head: &CommitSha,
        title: &str,
    ) -> Result<(), AdapterError> {
        if !safe_ref(branch) {
            return Err(refused("the branch has a name that is not usable"));
        }
        let path = self.change_path(project, ticket)?;
        let _held = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        let change = Change {
            ticket: ticket.clone(),
            branch: branch.to_string(),
            head: head.clone(),
            title: title.to_string(),
            closed: None,
        };
        save(&path, &change)
    }

    fn keep_commit(&self, project: &ProjectId, commit: &CommitSha) -> Result<(), AdapterError> {
        let name = kept_ref(commit);
        self.repos
            .on(project, &["update-ref", &name, commit.as_str()])
            .map(|_| ())
    }

    fn close_change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        why: &str,
    ) -> Result<(), AdapterError> {
        let path = self.change_path(project, ticket)?;
        let _held = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(mut change) = load::<Change>(&path)? else {
            return Ok(());
        };
        change.closed.get_or_insert_with(|| why.to_string());
        save(&path, &change)
    }

    fn post_status(
        &self,
        project: &ProjectId,
        commit: &CommitSha,
        name: &str,
        state: StatusState,
        text: &str,
    ) -> Result<(), AdapterError> {
        let path = self.status_path(project, commit)?;
        let _held = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all: BTreeMap<String, Status> = load(&path)?.unwrap_or_default();
        all.insert(
            name.to_string(),
            Status {
                state,
                text: text.to_string(),
            },
        );
        save(&path, &all)
    }
}

#[cfg(test)]
#[path = "t_forge.rs"]
mod tests;
