//! The local forge against real repositories.

use super::*;
use crate::conformance::{ForgeUnderTest, check_forge};
use crate::repos::Candidate;
use crate::testutil::{Temp, imported, project};
use crate::workspace::Workspaces;
use domain::command::{WorkspaceMode, WorkspaceSpec};
use std::sync::Barrier;

/// A commit on top of `base`, made in the bare repository, on no branch.
fn candidate(repos: &Repos, base: &CommitSha, name: &str) -> CommitSha {
    let tree = repos
        .on(&project(), &["rev-parse", &format!("{base}^{{tree}}")])
        .unwrap();
    let made = repos
        .on(
            &project(),
            &["commit-tree", &tree, "-p", base.as_str(), "-m", name],
        )
        .unwrap();
    CommitSha::parse(&made).unwrap()
}

fn merge_request(candidate: &CommitSha, expect: &CommitSha) -> MergeRequest {
    let value = serde_json::json!({
        "project": "my-site", "ticket": "APP-1", "candidate": candidate, "expect_main": expect,
        "tree": "1".repeat(40), "patch_id": "2".repeat(40),
    });
    serde_json::from_value(value).unwrap()
}

#[test]
fn the_local_forge_passes_the_forge_checks() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let forge = LocalForge::new(repos.clone());
    let commit_on = |base: &CommitSha, name: &str| Ok(candidate(&repos, base, name));
    let under = ForgeUnderTest {
        forge: &forge,
        project: project(),
        commit_on: &commit_on,
    };
    check_forge(&under).unwrap();
}

#[test]
fn two_merges_racing_exactly_one_wins() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let forge = LocalForge::new(repos.clone());
    for round in 0..15 {
        let base = repos.main(&project()).unwrap().commit;
        let sides = ["a", "b"].map(|s| candidate(&repos, &base, &format!("{s}{round}")));
        let barrier = Barrier::new(2);
        let answers: Vec<MergeAnswer> = std::thread::scope(|scope| {
            let running: Vec<_> = sides
                .iter()
                .map(|side| {
                    let (forge, barrier, base) = (&forge, &barrier, &base);
                    scope.spawn(move || {
                        barrier.wait();
                        forge.merge(&merge_request(side, base)).unwrap()
                    })
                })
                .collect();
            running.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let won = answers.iter().position(|a| *a == MergeAnswer::Merged);
        assert_eq!(
            answers
                .iter()
                .filter(|a| **a == MergeAnswer::Merged)
                .count(),
            1,
            "round {round}: {answers:?}"
        );
        assert_eq!(repos.main(&project()).unwrap().commit, sides[won.unwrap()]);
    }
}

#[test]
fn main_never_goes_back() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let forge = LocalForge::new(repos.clone());
    let base = repos.main(&project()).unwrap().commit;
    let next = candidate(&repos, &base, "next");
    let side = candidate(&repos, &base, "side");
    forge.merge(&merge_request(&next, &base)).unwrap();
    // `side` is not built on `next`, so swapping to it would drop `next`.
    let got = forge.merge(&merge_request(&side, &next));
    assert!(matches!(got, Err(AdapterError::Refused(_))), "{got:?}");
    assert_eq!(repos.main(&project()).unwrap().commit, next);
}

#[test]
fn the_records_can_be_read_back() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let forge = LocalForge::new(repos.clone());
    let head = repos.main(&project()).unwrap().commit;
    let ticket = TicketId::parse("APP-4").unwrap();
    forge
        .open_change(&project(), &ticket, "t/APP-4", &head, "Title")
        .unwrap();
    forge.close_change(&project(), &ticket, "done").unwrap();
    forge.close_change(&project(), &ticket, "later").unwrap();
    let change = forge.change(&project(), &ticket).unwrap().unwrap();
    assert_eq!(change.closed.as_deref(), Some("done"));
    for name in [&format!("{PRODUCT}/verify"), "../../x"] {
        forge
            .post_status(&project(), &head, name, StatusState::Success, "ok")
            .unwrap();
    }
    assert_eq!(forge.statuses(&project(), &head).unwrap().len(), 2);
    assert!(
        forge
            .open_change(&project(), &ticket, "-x", &head, "Title")
            .is_err()
    );
}

#[test]
fn a_change_goes_from_a_workspace_to_main() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let forge = LocalForge::new(repos.clone());
    let spaces = Workspaces::new(repos.clone());
    let ticket = TicketId::parse("APP-1").unwrap();
    let base = forge.read_main(&project()).unwrap().commit;
    let spec = WorkspaceSpec {
        branch: "t/APP-1".into(),
        base: base.clone(),
        checkout: None,
        mode: WorkspaceMode::ReadWrite,
        merge_base_first: false,
    };
    let ready = spaces.prepare(&project(), &ticket, &spec).unwrap();
    crate::testutil::commit(&ready.dir, "new.txt", "work");
    let head = spaces.hand_over(&project(), &ticket).unwrap().unwrap();
    forge
        .open_change(&project(), &ticket, &spec.branch, &head.sha, "New")
        .unwrap();
    let built = repos.candidate(&project(), &ticket, &base).unwrap();
    let Candidate::Built { commit, tree } = built else {
        panic!("{built:?}");
    };
    let answer = forge.merge(&merge_request(&commit, &base)).unwrap();
    assert_eq!(answer, MergeAnswer::Merged);
    let seen = forge.read_main(&project()).unwrap();
    assert_eq!((seen.commit, seen.tree), (commit, tree));
    // Removing it afterwards finds nothing that is not already kept.
    assert!(spaces.remove(&project(), &ticket, true).unwrap().is_empty());
}

#[test]
fn a_change_built_in_a_workers_copy_is_built_again_here_and_merged() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let spaces = Workspaces::new(repos.clone());
    let ticket = TicketId::parse("APP-1").unwrap();
    let base = repos.main(&project()).unwrap().commit;
    let spec = WorkspaceSpec {
        branch: "t/APP-1".into(),
        base: base.clone(),
        checkout: None,
        mode: WorkspaceMode::ReadWrite,
        merge_base_first: false,
    };
    let ready = spaces.prepare(&project(), &ticket, &spec).unwrap();
    crate::testutil::commit(&ready.dir, "new.txt", "work");
    spaces.hand_over(&project(), &ticket).unwrap().unwrap();
    let other = Repos::new(&temp.path().join("worker"), Duration::from_secs(60));
    let (from, to) = (repos.bare(&project()), other.bare(&project()));
    crate::testutil::git()
        .text(&[
            "clone",
            "-q",
            "--bare",
            "--no-hardlinks",
            from.to_str().unwrap(),
            to.to_str().unwrap(),
        ])
        .unwrap();
    // A commit dated by the clock would differ from here on.
    std::thread::sleep(Duration::from_millis(1100));
    let Candidate::Built { commit, .. } = other.candidate(&project(), &ticket, &base).unwrap()
    else {
        panic!("no candidate");
    };
    assert!(
        repos
            .resolve(&project(), commit.as_str())
            .unwrap()
            .is_none()
    );
    let forge = LocalForge::new(repos.clone());
    let answer = forge.merge(&merge_request(&commit, &base)).unwrap();
    assert_eq!(answer, MergeAnswer::Merged);
    assert_eq!(repos.main(&project()).unwrap().commit, commit);
}
