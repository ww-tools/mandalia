//! A toy repository for the fake forge and the fake runner: a commit is a map from path to
//! content, a tree hash is the hash of that content, and a gate is a function of the files.
//! That is enough for the things the kernel must get right: two changes that pass alone and
//! fail together, a change that conflicts with a moved `main`, a new test that fails now and
//! then, a gate that is red on the base.
//!
//! The rules a file's lines can carry (one rule per line):
//! - `FAIL <gate> <test>`: the gate fails on this tree, naming that test.
//! - `FLAKY <gate> <test>`: the gate fails the first time it runs on the tree and passes when
//!   run again on its own. The truth (`green`) ignores it.
//! - `CLASH <name>`: the `integration` gate fails when two files on one tree carry one.
//! - `FAILCMD <command>`: a criterion that runs that command fails.

use domain::types::{CommitSha, PatchId, TreeHash, sha256_hex};
use std::collections::{BTreeMap, BTreeSet};

pub type Files = BTreeMap<String, String>;

fn hash_files(tag: &str, files: &Files) -> String {
    let mut text = String::from(tag);
    for (path, content) in files {
        text.push('\0');
        text.push_str(path);
        text.push('\0');
        text.push_str(content);
    }
    sha256_hex(text.as_bytes())
}

pub fn tree_hash(files: &Files) -> TreeHash {
    TreeHash::parse(&hash_files("tree", files)).expect("a hash of the right length")
}

/// The same for the same writes whatever they were written on top of (spec 04 section 6).
pub fn patch_id(writes: &Files) -> PatchId {
    PatchId::parse(&hash_files("patch", writes)).expect("a hash of the right length")
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub parent: Option<CommitSha>,
    pub files: Files,
    pub tree: TreeHash,
}

/// One project's repository on the fake forge.
#[derive(Clone, Debug)]
pub struct Repo {
    commits: BTreeMap<CommitSha, Commit>,
    pub main: CommitSha,
    made: u64,
    /// Candidates `main` was moved to by a merge, so that a merge asked for twice is one.
    pub merged: BTreeSet<CommitSha>,
}

impl Default for Repo {
    fn default() -> Repo {
        Repo::new()
    }
}

impl Repo {
    /// An empty repository: the zero commit, with no files, is `main`.
    pub fn new() -> Repo {
        let zero = CommitSha::zero();
        let mut commits = BTreeMap::new();
        commits.insert(
            zero.clone(),
            Commit {
                parent: None,
                files: Files::new(),
                tree: tree_hash(&Files::new()),
            },
        );
        Repo {
            commits,
            main: zero,
            made: 0,
            merged: BTreeSet::new(),
        }
    }

    pub fn commit(&mut self, parent: &CommitSha, files: Files) -> CommitSha {
        self.made += 1;
        let tree = tree_hash(&files);
        let text = format!("commit {parent} {tree} {}", self.made);
        let sha = CommitSha::parse(&sha256_hex(text.as_bytes())).expect("a hash");
        self.commits.insert(
            sha.clone(),
            Commit {
                parent: Some(parent.clone()),
                files,
                tree,
            },
        );
        sha
    }

    pub fn has(&self, sha: &CommitSha) -> bool {
        self.commits.contains_key(sha)
    }

    pub fn files(&self, sha: &CommitSha) -> Files {
        self.commits
            .get(sha)
            .map(|c| c.files.clone())
            .unwrap_or_default()
    }

    pub fn tree(&self, sha: &CommitSha) -> TreeHash {
        self.commits
            .get(sha)
            .map_or_else(|| tree_hash(&Files::new()), |c| c.tree.clone())
    }

    /// Someone outside the kernel pushes to `main`: a new commit on top of it.
    pub fn push_outside(&mut self, path: &str, content: &str) -> CommitSha {
        let mut files = self.files(&self.main.clone());
        files.insert(path.to_string(), content.to_string());
        let main = self.main.clone();
        let sha = self.commit(&main, files);
        self.main = sha.clone();
        sha
    }
}

/// How a gate came out on a tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateOutcome {
    pub pass: bool,
    pub failing: Vec<String>,
}

fn rule_lines(files: &Files) -> impl Iterator<Item = Vec<&str>> {
    files
        .values()
        .flat_map(|content| content.lines())
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
}

/// Runs a gate on a tree. `flaky_fails` says whether the lines that fail now and then fail
/// this time.
pub fn run_gate(files: &Files, gate: &str, flaky_fails: bool) -> GateOutcome {
    let mut failing = Vec::new();
    for words in rule_lines(files) {
        match words.as_slice() {
            ["FAIL", g, test] if *g == gate => failing.push((*test).to_string()),
            ["FLAKY", g, test] if *g == gate && flaky_fails => failing.push((*test).to_string()),
            _ => {}
        }
    }
    if gate == "integration" {
        let clashes = rule_lines(files)
            .filter(|w| w.first() == Some(&"CLASH"))
            .count();
        if clashes >= 2 {
            failing.push("suite::together".to_string());
        }
    }
    failing.sort();
    failing.dedup();
    GateOutcome {
        pass: failing.is_empty(),
        failing,
    }
}

/// True when no gate of the list fails on the tree, however lucky the flaky ones were.
pub fn green(files: &Files, gates: &[&str]) -> bool {
    gates.iter().all(|g| run_gate(files, g, false).pass)
}

/// True when the command a criterion runs passes on the tree.
pub fn command_passes(files: &Files, command: &str) -> bool {
    !rule_lines(files).any(|w| w.first() == Some(&"FAILCMD") && w[1..].join(" ") == command)
}

/// The paths whose content differs between two trees.
pub fn changed_paths(base: &Files, head: &Files) -> Vec<String> {
    let mut paths: BTreeSet<&String> = base.keys().collect();
    paths.extend(head.keys());
    paths
        .into_iter()
        .filter(|p| base.get(*p) != head.get(*p))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Files {
        list.iter()
            .map(|(p, c)| ((*p).to_string(), (*c).to_string()))
            .collect()
    }

    #[test]
    fn a_tree_hash_follows_the_content_and_a_patch_id_ignores_the_base() {
        let a = files(&[("a", "1")]);
        let b = files(&[("a", "2")]);
        assert_ne!(tree_hash(&a), tree_hash(&b));
        assert_eq!(tree_hash(&a), tree_hash(&a.clone()));
        let mut repo = Repo::new();
        let one = repo.commit(&CommitSha::zero(), a.clone());
        assert_eq!(repo.files(&one), a);
        assert_eq!(patch_id(&b), patch_id(&b.clone()));
    }

    #[test]
    fn gates_are_functions_of_the_files() {
        let clean = files(&[("a", "hello")]);
        assert!(run_gate(&clean, "tests", true).pass);
        let bad = files(&[("a", "FAIL tests suite::x\nFLAKY lint suite::y")]);
        assert_eq!(run_gate(&bad, "tests", false).failing, vec!["suite::x"]);
        assert!(run_gate(&bad, "lint", false).pass);
        assert!(!run_gate(&bad, "lint", true).pass);
        let one = files(&[("a", "CLASH a")]);
        let two = files(&[("a", "CLASH a"), ("b", "CLASH b")]);
        assert!(run_gate(&one, "integration", false).pass);
        assert!(!run_gate(&two, "integration", false).pass);
        assert!(green(&one, &["lint", "tests", "integration"]));
        assert!(!command_passes(
            &files(&[("a", "FAILCMD make it")]),
            "make it"
        ));
    }

    #[test]
    fn an_outside_push_moves_main_and_the_diff_names_the_paths() {
        let mut repo = Repo::new();
        let before = repo.files(&repo.main.clone());
        let sha = repo.push_outside("notes", "x");
        assert_eq!(repo.main, sha);
        assert_eq!(changed_paths(&before, &repo.files(&sha)), vec!["notes"]);
    }
}
