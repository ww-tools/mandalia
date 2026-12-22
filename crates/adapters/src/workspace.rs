//! Ticket workspaces (ADR 0003): a full clone per ticket at `work/<project>/<ticket>`, on
//! branch `t/<ticket>`. The agent writes everything in it, `.git` included, so nothing in it
//! is trusted: before git runs on a workspace again, links and special files are removed from
//! `.git` and its settings file is written anew. Call `hand_over`, `remove` and `prepare` only
//! when no step container has the workspace mounted.

use crate::git::{self, parse_tips, refused};
use crate::repos::{Repos, candidate_ref, io_failed, path_text, remove_tree, ticket_branch};
use domain::command::{Head, WorkspaceMode, WorkspaceSpec};
use domain::types::{CommitSha, ProjectId, TicketId};
use engine::AdapterError;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// How merging the base into the branch went, when the step asked for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseMerge {
    NotAsked,
    Clean,
    /// The conflict is left in the files for the agent to solve.
    Conflicted,
}

/// A workspace ready for a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub dir: PathBuf,
    /// The commit checked out.
    pub head: CommitSha,
    pub merge: BaseMerge,
}

#[derive(Clone, Debug)]
pub struct Workspaces {
    repos: Repos,
}

impl Workspaces {
    pub fn new(repos: Repos) -> Workspaces {
        Workspaces { repos }
    }

    pub fn repos(&self) -> &Repos {
        &self.repos
    }

    /// The folder of a ticket's workspace, relative to the data root (for a mount).
    pub fn relative(project: &ProjectId, ticket: &TicketId) -> String {
        format!("work/{project}/{ticket}")
    }

    pub fn dir(&self, project: &ProjectId, ticket: &TicketId) -> PathBuf {
        self.repos.data_root().join(Self::relative(project, ticket))
    }

    /// Runs git on a workspace, naming its `.git` so that no enclosing repository is found.
    fn on(&self, dir: &Path, args: &[&str]) -> Result<String, AdapterError> {
        let git_dir = format!("--git-dir={}", path_text(&dir.join(".git"))?);
        let tree = format!("--work-tree={}", path_text(dir)?);
        let mut all = vec![git_dir.as_str(), tree.as_str()];
        all.extend_from_slice(args);
        self.repos.git.text(&all)
    }

    /// Whether the workspace has a commit of that name. A git that fails is an error, never
    /// a "no": what reads as absent is not handed over and not kept.
    fn has(&self, dir: &Path, name: &str) -> Result<bool, AdapterError> {
        let git_dir = format!("--git-dir={}", path_text(&dir.join(".git"))?);
        let spec = format!("{name}^{{commit}}");
        let done = self.repos.git.any(
            &[&git_dir, "rev-parse", "-q", "--verify", &spec],
            Vec::new(),
        )?;
        match done.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            Some(_) | None => Err(git::failed(&done)),
        }
    }

    /// Creates or updates the workspace for a step. Changes that were never committed are
    /// dropped; commits stay. A step that only reads, or that looks at one commit, gets a
    /// new clone: whatever an earlier step left in the folder or its `.git` (ignored files,
    /// index marks, objects) must not pass for part of that commit. A workspace git cannot
    /// work with is set aside and made again.
    pub fn prepare(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        spec: &WorkspaceSpec,
    ) -> Result<Prepared, AdapterError> {
        let branch = ticket_branch(ticket);
        if spec.branch != branch {
            return Err(refused(format!("the branch for {ticket} must be {branch}")));
        }
        let dir = self.dir(project, ticket);
        if spec.checkout.is_some() || spec.mode == WorkspaceMode::ReadOnly {
            self.discard(project, ticket, true)?;
        }
        let existed = is_real_dir(&dir) && is_real_dir(&dir.join(".git"));
        if !existed {
            self.create(project, ticket)?;
        }
        match self.bring(project, ticket, &dir, spec) {
            Err(AdapterError::Refused(_)) if existed => {
                self.create_anew(project, ticket)?;
                self.bring(project, ticket, &dir, spec)
            }
            other => other,
        }
    }

    fn create_anew(&self, project: &ProjectId, ticket: &TicketId) -> Result<(), AdapterError> {
        self.set_aside(project, ticket)?;
        self.create(project, ticket)
    }

    /// Puts what the step asks for into a workspace that is there.
    fn bring(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        dir: &Path,
        spec: &WorkspaceSpec,
    ) -> Result<Prepared, AdapterError> {
        let branch = ticket_branch(ticket);
        self.clean_settings(project, dir)?;
        self.fetch_from_bare(project, ticket, dir)?;
        if self.has(dir, "MERGE_HEAD")? {
            self.on(dir, &["merge", "--abort"])?;
        }
        let remote = format!("refs/remotes/origin/{branch}");
        let local = format!("refs/heads/{branch}");
        if !self.has(dir, &local)? {
            let start = if self.has(dir, &remote)? {
                remote.clone()
            } else if spec.base == CommitSha::zero() {
                return Err(refused("the project has no first commit to start from"));
            } else {
                spec.base.to_string()
            };
            self.on(dir, &["branch", "--no-track", &branch, &start])?;
        }
        self.on(dir, &["checkout", "-q", "-f", &branch])?;
        self.on(dir, &["clean", "-q", "-f", "-d"])?;
        // A runner elsewhere may have pushed newer commits of this branch.
        if self.has(dir, &remote)? {
            let ahead = self.on(dir, &["rev-list", "--count", &format!("{remote}..{local}")])?;
            if ahead == "0" {
                self.on(dir, &["reset", "-q", "--hard", &remote])?;
            }
        }
        let mut merge = BaseMerge::NotAsked;
        if let Some(commit) = &spec.checkout {
            self.on(dir, &["checkout", "-q", "-f", "--detach", commit.as_str()])?;
        } else if spec.merge_base_first {
            merge = self.merge_base(dir, &spec.base)?;
        }
        let head = git::parse_commit(&self.on(dir, &["rev-parse", "HEAD"])?)?;
        let dir = dir.to_path_buf();
        Ok(Prepared { dir, head, merge })
    }

    fn merge_base(&self, dir: &Path, base: &CommitSha) -> Result<BaseMerge, AdapterError> {
        match self.on(dir, &["merge", "-q", "--no-edit", base.as_str()]) {
            Ok(_) => Ok(BaseMerge::Clean),
            Err(error) => {
                if self
                    .on(dir, &["diff", "--name-only", "--diff-filter=U"])?
                    .is_empty()
                {
                    Err(error)
                } else {
                    Ok(BaseMerge::Conflicted)
                }
            }
        }
    }

    /// Clones into a side folder and moves it into place, so a killed clone leaves no half.
    fn create(&self, project: &ProjectId, ticket: &TicketId) -> Result<(), AdapterError> {
        let dir = self.dir(project, ticket);
        let parent = self.repos.data_root().join("work").join(project.as_str());
        fs::create_dir_all(&parent).map_err(|e| io_failed("making the workspace folder", &e))?;
        let incoming = parent.join(format!(".new-{ticket}"));
        remove_tree(&incoming)?;
        if fs::symlink_metadata(&dir).is_ok() {
            self.set_aside(project, ticket)?;
        }
        let bare = self.repos.bare(project);
        self.repos.git_dir(project)?;
        // No hard links: the step user is later given these files, and must not be given
        // the project's own.
        let args = [
            "clone",
            "--quiet",
            "--no-hardlinks",
            "--no-checkout",
            "--template=",
            "--",
            path_text(&bare)?,
            path_text(&incoming)?,
        ];
        self.repos.git.bytes(&args, Vec::new())?;
        fs::rename(&incoming, &dir).map_err(|e| io_failed("keeping the workspace", &e))
    }

    fn fetch_from_bare(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        dir: &Path,
    ) -> Result<(), AdapterError> {
        let branch = ticket_branch(ticket);
        let main = self.repos.main_ref(project)?;
        let candidate = candidate_ref(ticket);
        let bare = self.repos.bare(project);
        let mut specs = Vec::new();
        if self.repos.resolve(project, &main)?.is_some() {
            let short = main.trim_start_matches("refs/heads/");
            specs.push(format!("+{main}:refs/remotes/origin/{short}"));
        }
        if self
            .repos
            .resolve(project, &format!("refs/heads/{branch}"))?
            .is_some()
        {
            specs.push(format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"));
        }
        if self.repos.resolve(project, &candidate)?.is_some() {
            specs.push(format!("+{candidate}:{candidate}"));
        }
        if specs.is_empty() {
            return Ok(());
        }
        let mut args = vec![
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            path_text(&bare)?,
        ];
        args.extend(specs.iter().map(String::as_str));
        self.on(dir, &args).map(|_| ())
    }

    /// Makes a `.git` the agent has written safe to run git on.
    fn clean_settings(&self, project: &ProjectId, dir: &Path) -> Result<(), AdapterError> {
        let dot_git = dir.join(".git");
        if !is_real_dir(dir) || !is_real_dir(&dot_git) {
            return Err(refused("the workspace has no history folder"));
        }
        remove_odd_files(&dot_git)?;
        for name in [
            "commondir",
            "gitdir",
            "config",
            "config.worktree",
            "objects/info/alternates",
            "objects/info/http-alternates",
            "info/grafts",
            "shallow",
        ] {
            let path = dot_git.join(name);
            if is_real_dir(&path) {
                remove_tree(&path)?;
            } else if fs::symlink_metadata(&path).is_ok() {
                fs::remove_file(&path).map_err(|e| io_failed("removing a settings file", &e))?;
            }
        }
        let format = self
            .repos
            .on(project, &["rev-parse", "--show-object-format"])?;
        let settings = if format == "sha256" {
            "[core]\n\trepositoryformatversion = 1\n\tbare = false\n\
             [extensions]\n\tobjectformat = sha256\n"
        } else {
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n"
        };
        fs::write(dot_git.join("config"), settings)
            .map_err(|e| io_failed("writing the settings file", &e))
    }

    /// The hand-over after a step: the ticket branch of the workspace goes into the
    /// project's repository. `None` when the workspace has no such branch.
    pub fn hand_over(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
    ) -> Result<Option<Head>, AdapterError> {
        let dir = self.dir(project, ticket);
        self.clean_settings(project, &dir)?;
        let branch = format!("refs/heads/{}", ticket_branch(ticket));
        if !self.has(&dir, &branch)? {
            return Ok(None);
        }
        self.fetch_into_bare(project, &dir, &format!("+{branch}:{branch}"))?;
        self.head(project, ticket)
    }

    fn fetch_into_bare(
        &self,
        project: &ProjectId,
        dir: &Path,
        spec: &str,
    ) -> Result<(), AdapterError> {
        let from = dir.join(".git");
        let args = [
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            git::UPLOAD_PACK,
            path_text(&from)?,
            spec,
        ];
        self.repos.on(project, &args).map(|_| ())
    }

    /// The ticket branch as the project's repository has it, with what `verify` needs.
    pub fn head(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
    ) -> Result<Option<Head>, AdapterError> {
        let branch = format!("refs/heads/{}", ticket_branch(ticket));
        let Some(sha) = self.repos.resolve(project, &branch)? else {
            return Ok(None);
        };
        let main = self.repos.main(project)?.commit;
        let tree = self
            .repos
            .on(project, &["rev-parse", &format!("{sha}^{{tree}}")])?;
        let base = if main == CommitSha::zero() {
            main
        } else {
            let found = self
                .repos
                .on(project, &["merge-base", main.as_str(), sha.as_str()])?;
            git::parse_commit(&found)?
        };
        // From the empty tree when there is no base commit.
        let from = if base == CommitSha::zero() {
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
        } else {
            base.as_str()
        };
        let dir = self.repos.git_dir(project)?;
        let diff = self.repos.git.bytes(
            &[
                &dir,
                "diff-tree",
                "-r",
                "-p",
                "--binary",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                from,
                sha.as_str(),
            ],
            Vec::new(),
        )?;
        let id = self
            .repos
            .git
            .bytes(&[&dir, "patch-id", "--stable"], diff)?;
        Ok(Some(Head {
            tree: git::parse_tree(&tree)?,
            patch_id: git::parse_patch_id(&id)?,
            sha,
            base,
        }))
    }

    /// Keeps every commit of the workspace that the project's repository has on no branch,
    /// under `refs/salvage/<ticket>/<commit>`. Returns those commits.
    fn salvage(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        dir: &Path,
    ) -> Result<Vec<CommitSha>, AdapterError> {
        self.clean_settings(project, dir)?;
        // Every ref, wherever the agent put it.
        let listed = self.on(
            dir,
            &[
                "for-each-ref",
                "--format=%(objecttype) %(objectname) %(*objecttype) %(*objectname)",
            ],
        )?;
        let mut tips = parse_tips(listed.as_bytes());
        // All but the newest stash live only in the log of that ref.
        if self.has(dir, "refs/stash")? {
            let stashed = self.on(dir, &["log", "-g", "--format=%H", "refs/stash", "--"])?;
            for line in stashed.lines() {
                tips.push(git::parse_commit(line)?);
            }
        }
        if self.has(dir, "HEAD")? {
            tips.push(git::parse_commit(&self.on(dir, &["rev-parse", "HEAD"])?)?);
        }
        // What a ref of the project points at is held; asking about each would start git
        // twice for every tag.
        let pointed = self.repos.on(
            project,
            &["for-each-ref", "--format=%(objectname) %(*objectname)"],
        )?;
        let pointed: BTreeSet<&str> = pointed.split_whitespace().collect();
        let mut kept = Vec::new();
        for sha in tips {
            if pointed.contains(sha.as_str()) || kept.contains(&sha) || self.held(project, &sha)? {
                continue;
            }
            // Offered under a name of our own: the agent's ref names are never used.
            let offered = format!("refs/salvage-out/{sha}");
            self.on(dir, &["update-ref", &offered, sha.as_str()])?;
            let target = format!("+{offered}:refs/salvage/{ticket}/{sha}");
            self.fetch_into_bare(project, dir, &target)?;
            kept.push(sha);
        }
        Ok(kept)
    }

    /// True when some ref of the project's repository already holds the commit.
    fn held(&self, project: &ProjectId, sha: &CommitSha) -> Result<bool, AdapterError> {
        if self.repos.resolve(project, sha.as_str())?.is_none() {
            return Ok(false);
        }
        let found = self.repos.on(
            project,
            &["for-each-ref", "--count=1", "--contains", sha.as_str()],
        )?;
        Ok(!found.is_empty())
    }

    /// Moves a workspace git cannot read to `salvage-folders/`, whole.
    fn set_aside(&self, project: &ProjectId, ticket: &TicketId) -> Result<(), AdapterError> {
        let shelf = self.repos.data_root().join("salvage-folders");
        fs::create_dir_all(&shelf).map_err(|e| io_failed("making the folder for leftovers", &e))?;
        let mut number = 1_u32;
        let mut target = shelf.join(format!("{project}.{ticket}"));
        while fs::symlink_metadata(&target).is_ok() {
            number += 1;
            target = shelf.join(format!("{project}.{ticket}.{number}"));
        }
        fs::rename(self.dir(project, ticket), target)
            .map_err(|e| io_failed("keeping a damaged workspace", &e))
    }

    /// Puts the given files, as `commit` has them (mode and all), into the workspace.
    pub fn take_files(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        commit: &CommitSha,
        paths: &[String],
    ) -> Result<(), AdapterError> {
        let dir = self.dir(project, ticket);
        // In groups: a command line has a limit.
        for group in paths.chunks(100) {
            let mut args = vec![
                "--literal-pathspecs",
                "checkout",
                "-q",
                commit.as_str(),
                "--",
            ];
            args.extend(group.iter().map(String::as_str));
            self.on(&dir, &args)?;
        }
        Ok(())
    }

    /// Removes a ticket's workspace. With `salvage`, unpushed commits are kept first; a
    /// workspace too damaged for that is moved aside instead of deleted. Asking again for
    /// one that is gone does nothing. The grace period is the caller's (the domain's).
    pub fn remove(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        salvage: bool,
    ) -> Result<Vec<CommitSha>, AdapterError> {
        let kept = self.discard(project, ticket, salvage)?;
        if self.repos.git_dir(project).is_ok() {
            self.repos
                .on(project, &["update-ref", "-d", &candidate_ref(ticket)])?;
        }
        Ok(kept)
    }

    /// Removes the folder, keeping its unpushed commits first when asked.
    fn discard(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        salvage: bool,
    ) -> Result<Vec<CommitSha>, AdapterError> {
        let dir = self.dir(project, ticket);
        let parent = self.repos.data_root().join("work").join(project.as_str());
        remove_tree(&parent.join(format!(".new-{ticket}")))?;
        let mut kept = Vec::new();
        if salvage && fs::symlink_metadata(&dir).is_ok() {
            match self.salvage(project, ticket, &dir) {
                Ok(found) => kept = found,
                Err(AdapterError::Refused(_)) => self.set_aside(project, ticket)?,
                Err(other) => return Err(other),
            }
        }
        remove_tree(&dir)?;
        Ok(kept)
    }

    /// The workspaces that exist, in order.
    pub fn list(&self) -> Result<Vec<(ProjectId, TicketId)>, AdapterError> {
        let mut found = Vec::new();
        for (project, path) in named_folders(&self.repos.data_root().join("work"))? {
            let Ok(project) = ProjectId::parse(&project) else {
                continue;
            };
            for (ticket, _) in named_folders(&path)? {
                if let Ok(ticket) = TicketId::parse(&ticket) {
                    found.push((project.clone(), ticket));
                }
            }
        }
        found.sort();
        Ok(found)
    }

    /// Gives the workspace to the unprivileged user of the step (ADR 0003 point 4). Links
    /// are not followed.
    #[cfg(unix)]
    pub fn give_to(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        user: u32,
        group: u32,
    ) -> Result<(), AdapterError> {
        give(&self.dir(project, ticket), user, group)
    }
}

#[cfg(unix)]
fn give(path: &Path, user: u32, group: u32) -> Result<(), AdapterError> {
    std::os::unix::fs::lchown(path, Some(user), Some(group))
        .map_err(|e| io_failed("giving the workspace to the step", &e))?;
    if is_real_dir(path) {
        for entry in fs::read_dir(path).map_err(|e| io_failed("reading the workspace", &e))? {
            let entry = entry.map_err(|e| io_failed("reading the workspace", &e))?;
            give(&entry.path(), user, group)?;
        }
    }
    Ok(())
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn named_folders(path: &Path) -> Result<Vec<(String, PathBuf)>, AdapterError> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_failed("reading the workspaces", &e)),
    };
    Ok(entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .collect())
}

/// Removes links, pipes, sockets and lock files below `.git`.
fn remove_odd_files(folder: &Path) -> Result<(), AdapterError> {
    let read = |e| io_failed("reading the history folder", &e);
    for entry in fs::read_dir(folder).map_err(read)? {
        let entry = entry.map_err(read)?;
        let kind = entry.file_type().map_err(read)?;
        let path = entry.path();
        if kind.is_dir() {
            remove_odd_files(&path)?;
        } else if !kind.is_file() || path.extension().is_some_and(|e| e == "lock") {
            fs::remove_file(&path).map_err(|e| io_failed("removing an unexpected file", &e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "t_workspace.rs"]
mod tests;
