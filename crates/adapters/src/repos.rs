//! The bare repository of each project under the data root (`repos/<project>.git`). Only the
//! kernel writes here: an agent has its own clone (ADR 0003). `main` is whatever branch the
//! repository's `HEAD` names.

use crate::git::{self, Git, refused, safe_ref, unavailable};
use domain::manifest::MANIFEST_MAX;
use domain::types::{CommitSha, ProjectId, TicketId, TreeHash};
use engine::RepoFile;
use engine::{AdapterError, MainSeen};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The tree of a repository that has no commit yet.
pub(crate) const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Where a project comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A folder on this computer that holds a git repository.
    Folder(PathBuf),
    /// An `https://` address with no name, password, query or fragment in it.
    Address(String),
}

/// What building the change on top of `main` gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Candidate {
    Built {
        commit: CommitSha,
        tree: TreeHash,
    },
    /// The change does not apply.
    Conflict,
}

#[derive(Clone, Debug)]
pub struct Repos {
    root: PathBuf,
    pub(crate) git: Git,
}

pub(crate) fn ticket_branch(ticket: &TicketId) -> String {
    format!("t/{ticket}")
}

/// The name a kept commit goes by.
pub(crate) fn kept_ref(commit: &CommitSha) -> String {
    format!("refs/kept/{commit}")
}

pub(crate) fn candidate_ref(ticket: &TicketId) -> String {
    format!("refs/candidates/{ticket}")
}

pub(crate) fn io_failed(what: &str, error: &std::io::Error) -> AdapterError {
    unavailable(format!("{what} did not work: {error}"))
}

pub(crate) fn path_text(path: &Path) -> Result<&str, AdapterError> {
    path.to_str()
        .ok_or_else(|| refused("a folder name is not readable text"))
}

fn check_address(address: &str) -> Result<(), AdapterError> {
    let bad = || {
        refused(
            "an address must start with https:// and hold no name, password, spaces, ? or # in it",
        )
    };
    let rest = address.strip_prefix("https://").ok_or_else(bad)?;
    let host = rest.split('/').next().unwrap_or_default();
    let spaced = address.chars().any(|c| c.is_whitespace() || c.is_control());
    if host.is_empty() || host.starts_with('-') || host.contains('@') || spaced
        // What follows these is where access keys get pasted, and messages show addresses.
        || address.contains(['?', '#'])
    {
        return Err(bad());
    }
    Ok(())
}

impl Repos {
    /// `limit` is the longest one run of git may take.
    pub fn new(data_root: &Path, limit: Duration) -> Repos {
        Repos {
            root: data_root.to_path_buf(),
            git: Git::new(limit),
        }
    }

    pub fn data_root(&self) -> &Path {
        &self.root
    }

    /// The folder of the project's bare repository, whether or not it exists.
    pub fn bare(&self, project: &ProjectId) -> PathBuf {
        self.root.join("repos").join(format!("{project}.git"))
    }

    /// `--git-dir=…` of an existing project.
    pub(crate) fn git_dir(&self, project: &ProjectId) -> Result<String, AdapterError> {
        let bare = self.bare(project);
        if !bare.join("HEAD").is_file() {
            return Err(refused(format!(
                "there is no saved code for the project {project}"
            )));
        }
        Ok(format!("--git-dir={}", path_text(&bare)?))
    }

    /// Runs git on the project's repository.
    pub(crate) fn on(&self, project: &ProjectId, args: &[&str]) -> Result<String, AdapterError> {
        let dir = self.git_dir(project)?;
        let mut all = vec![dir.as_str()];
        all.extend_from_slice(args);
        self.git.text(&all)
    }

    /// The commit a name points at, when it points at one.
    pub(crate) fn resolve(
        &self,
        project: &ProjectId,
        name: &str,
    ) -> Result<Option<CommitSha>, AdapterError> {
        let dir = self.git_dir(project)?;
        let spec = format!("{name}^{{commit}}");
        let done = self
            .git
            .any(&[&dir, "rev-parse", "-q", "--verify", &spec], Vec::new())?;
        match done.code {
            Some(0) => git::parse_commit(&String::from_utf8_lossy(&done.stdout)).map(Some),
            Some(1) => Ok(None),
            Some(_) | None => Err(git::failed(&done)),
        }
    }

    /// True when `commit` is `tip` or one of its ancestors.
    pub(crate) fn reaches(
        &self,
        project: &ProjectId,
        tip: &CommitSha,
        commit: &CommitSha,
    ) -> Result<bool, AdapterError> {
        let dir = self.git_dir(project)?;
        let args = [
            dir.as_str(),
            "merge-base",
            "--is-ancestor",
            commit.as_str(),
            tip.as_str(),
        ];
        let done = self.git.any(&args, Vec::new())?;
        match done.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            Some(_) | None => Err(git::failed(&done)),
        }
    }

    /// The full name of the branch that is `main` for this project.
    pub(crate) fn main_ref(&self, project: &ProjectId) -> Result<String, AdapterError> {
        let name = self.on(project, &["symbolic-ref", "HEAD"])?;
        if safe_ref(&name) && name.starts_with("refs/heads/") {
            Ok(name)
        } else {
            Err(refused("the main branch has a name that is not usable"))
        }
    }

    /// Where `main` is. An empty repository is at the zero commit.
    pub fn main(&self, project: &ProjectId) -> Result<MainSeen, AdapterError> {
        let branch = self.main_ref(project)?;
        let Some(commit) = self.resolve(project, &branch)? else {
            return Ok(MainSeen {
                commit: CommitSha::zero(),
                tree: git::parse_tree(EMPTY_TREE)?,
            });
        };
        let tree = self.on(project, &["rev-parse", &format!("{commit}^{{tree}}")])?;
        Ok(MainSeen {
            commit,
            tree: git::parse_tree(&tree)?,
        })
    }

    /// Copies a repository into the project's bare repository. The source is not changed.
    /// The copy appears whole or not at all.
    pub fn import(&self, project: &ProjectId, source: &Source) -> Result<MainSeen, AdapterError> {
        let from = match source {
            Source::Folder(folder) => {
                let repository = folder.join(".git").exists() || folder.join("HEAD").is_file();
                if !folder.is_absolute() || !repository {
                    return Err(refused(
                        "that folder has no saved history yet, so it cannot be added",
                    ));
                }
                path_text(folder)?.to_string()
            }
            Source::Address(address) => {
                check_address(address)?;
                address.clone()
            }
        };
        let bare = self.bare(project);
        if bare.exists() {
            return Err(refused(format!(
                "the project {project} already has saved code"
            )));
        }
        let parent = self.root.join("repos");
        fs::create_dir_all(&parent).map_err(|e| io_failed("making the folder for code", &e))?;
        let incoming = parent.join(format!(".incoming-{project}"));
        remove_tree(&incoming)?;
        let args = [
            "clone",
            "--quiet",
            "--bare",
            "--no-hardlinks",
            "--template=",
            git::UPLOAD_PACK,
            "--",
            &from,
            path_text(&incoming)?,
        ];
        let cloned = self.git.bytes(&args, Vec::new());
        if let Err(error) = cloned {
            remove_tree(&incoming)?;
            // An address that did not answer may answer later; a folder will not change.
            return Err(match (source, error) {
                (Source::Address(_), AdapterError::Refused(why)) => unavailable(why),
                (_, other) => other,
            });
        }
        fs::rename(&incoming, &bare).map_err(|e| io_failed("keeping the copy of the code", &e))?;
        // A source left on a commit instead of a branch has no `HEAD` branch to follow.
        if self.main_ref(project).is_err() {
            self.on(project, &["symbolic-ref", "HEAD", "refs/heads/main"])?;
        }
        self.main(project)
    }

    /// What differs between two commits, as a patch. A zero `from` is the empty tree.
    pub fn patch(
        &self,
        project: &ProjectId,
        from: &CommitSha,
        to: &CommitSha,
    ) -> Result<Vec<u8>, AdapterError> {
        self.diff(project, from, to, &["-p", "--binary"])
    }

    /// The files that differ between two commits: (`A`, `M` or `D`, path).
    pub fn changed(
        &self,
        project: &ProjectId,
        from: &CommitSha,
        to: &CommitSha,
    ) -> Result<Vec<(char, String)>, AdapterError> {
        let listed = self.diff(project, from, to, &["--name-status", "-z"])?;
        let text = String::from_utf8_lossy(&listed);
        let mut parts = text.split('\0');
        let mut found = Vec::new();
        while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
            found.push((status.chars().next().unwrap_or('M'), path.to_string()));
        }
        Ok(found)
    }

    fn diff(
        &self,
        project: &ProjectId,
        from: &CommitSha,
        to: &CommitSha,
        how: &[&str],
    ) -> Result<Vec<u8>, AdapterError> {
        let dir = self.git_dir(project)?;
        let zero = *from == CommitSha::zero();
        let from = if zero { EMPTY_TREE } else { from.as_str() };
        let mut args = vec![dir.as_str(), "diff-tree", "-r", "--no-renames"];
        args.extend_from_slice(how);
        args.extend(["--no-ext-diff", "--no-textconv", from, to.as_str()]);
        self.git.bytes(&args, Vec::new())
    }

    /// The content of one file at a commit; `None` when the commit has no such file.
    pub fn file_at(&self, project: &ProjectId, commit: &CommitSha, path: &str) -> Option<Vec<u8>> {
        let dir = self.git_dir(project).ok()?;
        let name = format!("{commit}:{path}");
        self.git
            .bytes(&[&dir, "cat-file", "blob", &name], Vec::new())
            .ok()
    }

    /// What a commit has at `path`, looked at part by part so that a link is never followed.
    pub(crate) fn entry(
        &self,
        project: &ProjectId,
        commit: &CommitSha,
        path: &str,
    ) -> Result<RepoFile, AdapterError> {
        let parts: Vec<&str> = path.split('/').collect();
        let mut walked = String::new();
        for (at, part) in parts.iter().enumerate() {
            walked.push_str(part);
            let line = self.on(project, &["ls-tree", "-l", commit.as_str(), "--", &walked])?;
            // "<mode> <type> <object> <size>\t<name>"
            let mut words = line.split_whitespace();
            let (Some(mode), Some(kind), Some(object), Some(size)) =
                (words.next(), words.next(), words.next(), words.next())
            else {
                return Ok(RepoFile::Missing);
            };
            if mode == "120000" {
                return Ok(RepoFile::Link);
            }
            let last = at + 1 == parts.len();
            if last && kind == "blob" {
                if size.parse::<u64>().map_or(true, |size| size > MANIFEST_MAX) {
                    return Ok(RepoFile::TooLarge);
                }
                let dir = self.git_dir(project)?;
                let content = self
                    .git
                    .bytes(&[&dir, "cat-file", "blob", object], Vec::new())?;
                return Ok(RepoFile::File(content));
            }
            if last || kind != "tree" {
                return Ok(RepoFile::Folder);
            }
            walked.push('/');
        }
        Ok(RepoFile::Missing)
    }

    /// Removes lock files a killed kernel left behind. Call it once at start, before
    /// anything else uses the repositories.
    pub fn clear_stale_locks(&self) -> Result<(), AdapterError> {
        let repos = self.root.join("repos");
        let Ok(entries) = fs::read_dir(&repos) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let bare = entry.path();
            for name in ["HEAD.lock", "packed-refs.lock", "config.lock"] {
                let _ = fs::remove_file(bare.join(name));
            }
            remove_locks(&bare.join("refs"))?;
        }
        Ok(())
    }

    /// The change on the ticket's branch on top of `onto`, as a merge commit kept under
    /// `refs/candidates/<ticket>`. No working tree is involved. The commit is dated by its
    /// parents, so a copy of this repository on another computer builds the very same one.
    pub fn candidate(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        onto: &CommitSha,
    ) -> Result<Candidate, AdapterError> {
        let branch = format!("refs/heads/{}", ticket_branch(ticket));
        let head = self
            .resolve(project, &branch)?
            .ok_or_else(|| refused(format!("the branch of {ticket} has not been handed over")))?;
        let dir = self.git_dir(project)?;
        let args = [
            dir.as_str(),
            "merge-tree",
            "--write-tree",
            "--no-messages",
            onto.as_str(),
            head.as_str(),
        ];
        let done = self.git.any(&args, Vec::new())?;
        match done.code {
            Some(0) => {}
            Some(1) => return Ok(Candidate::Conflict),
            Some(_) | None => return Err(git::failed(&done)),
        }
        let printed = String::from_utf8_lossy(&done.stdout);
        let tree = git::parse_tree(printed.lines().next().unwrap_or_default())?;
        let message = format!("Merge {ticket}");
        let dated = self.on(
            project,
            &["show", "-s", "--format=%ct", onto.as_str(), head.as_str()],
        )?;
        let newest = dated
            .split_whitespace()
            .filter_map(|t| t.parse().ok())
            .max();
        let args = [
            dir.as_str(),
            "commit-tree",
            tree.as_str(),
            "-p",
            onto.as_str(),
            "-p",
            head.as_str(),
            "-m",
            &message,
        ];
        let commit = self.git.text_dated(&args, newest.unwrap_or(0))?;
        let commit = git::parse_commit(&commit)?;
        self.on(
            project,
            &["update-ref", &candidate_ref(ticket), commit.as_str()],
        )?;
        Ok(Candidate::Built { commit, tree })
    }
}

/// Removes a folder and all in it, without following links; a missing one is fine.
pub(crate) fn remove_tree(path: &Path) -> Result<(), AdapterError> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_failed("removing a folder", &e)),
    }
}

fn remove_locks(folder: &Path) -> Result<(), AdapterError> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            remove_locks(&path)?;
        } else if path.extension().is_some_and(|e| e == "lock") {
            fs::remove_file(&path).map_err(|e| io_failed("removing a lock file", &e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Temp, commit, imported, project, source};

    #[test]
    fn a_folder_is_copied_and_main_is_read() {
        let temp = Temp::new();
        let from = source(temp.path());
        let head = commit(&from, "a.txt", "a");
        let repos = Repos::new(&temp.path().join("data"), Duration::from_secs(60));
        let seen = repos
            .import(&project(), &Source::Folder(from.clone()))
            .unwrap();
        assert_eq!(seen.commit, head);
        assert_eq!(repos.main(&project()).unwrap(), seen);
        assert_eq!(repos.main_ref(&project()).unwrap(), "refs/heads/main");
        let again = repos.import(&project(), &Source::Folder(from));
        assert!(matches!(again, Err(AdapterError::Refused(_))));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_belongs_to_another_user_can_be_added() {
        use std::os::unix::fs::{MetadataExt, chown};
        let temp = Temp::new();
        let from = source(temp.path());
        // Only the superuser may give files away; the build container is one.
        if fs::metadata(&from).unwrap().uid() != 0 {
            return;
        }
        for path in [from.clone(), from.join(".git")] {
            chown(path, Some(1000), Some(1000)).unwrap();
        }
        let repos = Repos::new(&temp.path().join("data"), Duration::from_secs(60));
        repos.import(&project(), &Source::Folder(from)).unwrap();
    }

    #[test]
    fn an_empty_repository_is_at_the_zero_commit() {
        let temp = Temp::new();
        let from = temp.path().join("empty");
        crate::testutil::git()
            .text(&[
                "init",
                "-q",
                "--initial-branch=trunk",
                from.to_str().unwrap(),
            ])
            .unwrap();
        let repos = Repos::new(&temp.path().join("data"), Duration::from_secs(60));
        let seen = repos.import(&project(), &Source::Folder(from)).unwrap();
        assert_eq!(seen.commit, CommitSha::zero());
        assert_eq!(repos.main_ref(&project()).unwrap(), "refs/heads/trunk");
    }

    #[test]
    fn what_could_escape_or_leak_is_refused_before_git() {
        let temp = Temp::new();
        let repos = Repos::new(temp.path(), Duration::from_secs(60));
        for address in [
            "http://host.test/x.git",
            "ext::sh -c id",
            "--upload-pack=id",
            "ssh://host.test/x",
            "https://me:canary@host.test/x.git",
            "https://-oProxy/x",
            "https://host.test/a b",
            "https://host.test/x.git?access=canary",
            "https://host.test/x.git#canary",
        ] {
            let got = repos.import(&project(), &Source::Address(address.to_string()));
            let Err(AdapterError::Refused(why)) = got else {
                panic!("{address}: {got:?}");
            };
            assert!(!why.contains("canary"), "{why}");
        }
        for folder in [PathBuf::from("relative"), temp.path().join("missing")] {
            let got = repos.import(&project(), &Source::Folder(folder));
            assert!(matches!(got, Err(AdapterError::Refused(_))), "{got:?}");
        }
        assert!(!repos.bare(&project()).exists());
    }

    #[test]
    fn an_address_that_does_not_answer_is_unavailable_and_leaves_nothing() {
        let temp = Temp::new();
        let repos = Repos::new(temp.path(), Duration::from_secs(60));
        let got = repos.import(
            &project(),
            &Source::Address("https://127.0.0.1:1/x.git".into()),
        );
        assert!(matches!(got, Err(AdapterError::Unavailable(_))), "{got:?}");
        assert_eq!(fs::read_dir(temp.path().join("repos")).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_read_at_a_commit_and_a_link_folder_or_too_large_one_is_named() {
        let temp = Temp::new();
        let from = source(temp.path());
        fs::create_dir_all(from.join("d/sub")).unwrap();
        fs::write(from.join("d/sub/inner"), "x").unwrap();
        fs::write(from.join("d/big"), vec![b'a'; MANIFEST_MAX as usize + 1]).unwrap();
        fs::write(from.join("d/full"), vec![b'a'; MANIFEST_MAX as usize]).unwrap();
        std::os::unix::fs::symlink("full", from.join("d/link")).unwrap();
        std::os::unix::fs::symlink("d", from.join("way")).unwrap();
        let head = commit(&from, "d/file", "content\n");
        let repos = Repos::new(&temp.path().join("data"), Duration::from_secs(60));
        repos.import(&project(), &Source::Folder(from)).unwrap();
        let at = |path: &str| repos.entry(&project(), &head, path).unwrap();
        assert_eq!(at("d/file"), RepoFile::File(b"content\n".to_vec()));
        assert!(matches!(at("d/full"), RepoFile::File(_)));
        assert_eq!(at("d/big"), RepoFile::TooLarge);
        assert_eq!(at("d/link"), RepoFile::Link);
        assert_eq!(at("way/file"), RepoFile::Link);
        assert_eq!(at("d/sub"), RepoFile::Folder);
        assert_eq!(at("d/file/under"), RepoFile::Folder);
        assert_eq!(at("d/none"), RepoFile::Missing);
        assert_eq!(at("none/file"), RepoFile::Missing);
    }

    #[test]
    fn locks_left_by_a_killed_kernel_are_cleared() {
        let temp = Temp::new();
        let repos = imported(&temp);
        let lock = repos.bare(&project()).join("refs/heads/main.lock");
        fs::create_dir_all(lock.parent().unwrap()).unwrap();
        fs::write(&lock, "").unwrap();
        repos.clear_stale_locks().unwrap();
        assert!(!lock.exists());
    }
}
