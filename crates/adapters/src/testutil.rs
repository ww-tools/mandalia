//! Scratch folders and scratch repositories for the tests.

use crate::git::Git;
use crate::repos::{Repos, Source};
use domain::types::{CommitSha, ProjectId};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

pub(crate) struct Temp(pub PathBuf);

impl Temp {
    pub fn new() -> Temp {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("adapters-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn git() -> Git {
    Git::new(Duration::from_secs(60))
}

pub(crate) fn project() -> ProjectId {
    ProjectId::parse("my-site").unwrap()
}

/// Runs git in a folder with a working tree (never one an agent wrote).
pub(crate) fn run_in(dir: &Path, args: &[&str]) -> String {
    let dot_git = format!("--git-dir={}", dir.join(".git").display());
    let tree = format!("--work-tree={}", dir.display());
    let mut all = vec![dot_git.as_str(), tree.as_str()];
    all.extend_from_slice(args);
    git().text(&all).unwrap()
}

/// Writes a file and commits it; returns the commit.
pub(crate) fn commit(dir: &Path, name: &str, content: &str) -> CommitSha {
    if let Some(parent) = dir.join(name).parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(dir.join(name), content).unwrap();
    run_in(dir, &["add", "-A"]);
    run_in(dir, &["commit", "-q", "-m", name]);
    CommitSha::parse(&run_in(dir, &["rev-parse", "HEAD"])).unwrap()
}

/// A folder as a person has it: a repository with one commit on `main`.
pub(crate) fn source(root: &Path) -> PathBuf {
    let dir = root.join("source");
    let dest = dir.display().to_string();
    git()
        .text(&["init", "-q", "--initial-branch=main", "--template=", &dest])
        .unwrap();
    commit(&dir, "README.md", "hello\n");
    dir
}

/// A data root with the project imported.
pub(crate) fn imported(temp: &Temp) -> Repos {
    let from = source(temp.path());
    let repos = Repos::new(&temp.path().join("data"), Duration::from_secs(60));
    repos.import(&project(), &Source::Folder(from)).unwrap();
    repos
}
