//! The workspace manager against real repositories.

use super::*;
use crate::testutil::{Temp, commit, imported, project, run_in};
use domain::command::WorkspaceMode;

fn ticket() -> TicketId {
    TicketId::parse("APP-1").unwrap()
}

fn spec(spaces: &Workspaces) -> WorkspaceSpec {
    WorkspaceSpec {
        branch: "t/APP-1".into(),
        base: spaces.repos().main(&project()).unwrap().commit,
        checkout: None,
        mode: WorkspaceMode::ReadWrite,
        merge_base_first: false,
    }
}

fn set_up(temp: &Temp) -> (Workspaces, Prepared) {
    let spaces = Workspaces::new(imported(temp));
    let ready = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    (spaces, ready)
}

/// Commits on the project's main the way someone else would.
fn outside(temp: &Temp, spaces: &Workspaces, name: &str, content: &str) -> CommitSha {
    let other = temp.path().join(format!("outside-{name}"));
    let bare = spaces.repos().bare(&project());
    crate::testutil::git()
        .text(&[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            other.to_str().unwrap(),
        ])
        .unwrap();
    let sha = commit(&other, name, content);
    let from = other.join(".git");
    spaces
        .repos()
        .on(
            &project(),
            &["fetch", "-q", from.to_str().unwrap(), "main:main"],
        )
        .unwrap();
    sha
}

#[test]
fn a_clone_on_the_ticket_branch_hands_its_commits_over() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    assert_eq!(run_in(&ready.dir, &["branch", "--show-current"]), "t/APP-1");
    assert_eq!(spaces.list().unwrap(), vec![(project(), ticket())]);
    let made = commit(&ready.dir, "new.txt", "work");
    let head = spaces.hand_over(&project(), &ticket()).unwrap().unwrap();
    assert_eq!((head.sha, head.base), (made.clone(), ready.head.clone()));
    assert_eq!(
        spaces
            .repos()
            .resolve(&project(), "refs/heads/t/APP-1")
            .unwrap(),
        Some(made.clone())
    );
    // Only the ticket's branch moved, whatever else the workspace holds.
    run_in(&ready.dir, &["branch", "-f", "main", "HEAD"]);
    spaces.hand_over(&project(), &ticket()).unwrap();
    assert_eq!(spaces.repos().main(&project()).unwrap().commit, ready.head);
    // Rework continues the branch and uncommitted changes are dropped.
    fs::write(ready.dir.join("half.txt"), "half").unwrap();
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, made);
    assert!(!again.dir.join("half.txt").exists());
}

#[test]
fn a_lost_workspace_is_made_again_from_what_was_handed_over() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let made = commit(&ready.dir, "new.txt", "work");
    spaces.hand_over(&project(), &ticket()).unwrap();
    fs::remove_dir_all(&ready.dir).unwrap();
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, made);
}

#[test]
fn the_patch_id_stays_when_only_the_base_moves_and_a_candidate_is_built() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    commit(&ready.dir, "new.txt", "work\n");
    let first = spaces.hand_over(&project(), &ticket()).unwrap().unwrap();
    let moved = outside(&temp, &spaces, "other.txt", "else\n");
    let mut with_base = spec(&spaces);
    with_base.merge_base_first = true;
    let merged = spaces.prepare(&project(), &ticket(), &with_base).unwrap();
    assert_eq!(merged.merge, BaseMerge::Clean);
    let second = spaces.hand_over(&project(), &ticket()).unwrap().unwrap();
    assert_eq!(second.patch_id, first.patch_id);
    assert_ne!(second.tree, first.tree);
    assert_eq!(second.base, moved);
    let built = spaces
        .repos()
        .candidate(&project(), &ticket(), &moved)
        .unwrap();
    let crate::repos::Candidate::Built { commit, tree } = built else {
        panic!("{built:?}");
    };
    assert_eq!(tree, second.tree);
    let mut at = spec(&spaces);
    at.checkout = Some(commit.clone());
    let checked = spaces.prepare(&project(), &ticket(), &at).unwrap();
    assert_eq!(checked.head, commit);
}

#[test]
fn a_change_that_does_not_apply_is_a_conflict() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    commit(&ready.dir, "README.md", "mine\n");
    spaces.hand_over(&project(), &ticket()).unwrap();
    let moved = outside(&temp, &spaces, "README.md", "theirs\n");
    let built = spaces
        .repos()
        .candidate(&project(), &ticket(), &moved)
        .unwrap();
    assert_eq!(built, crate::repos::Candidate::Conflict);
    let mut with_base = spec(&spaces);
    with_base.merge_base_first = true;
    let merged = spaces.prepare(&project(), &ticket(), &with_base).unwrap();
    assert_eq!(merged.merge, BaseMerge::Conflicted);
    // A step that was killed in the middle of the conflict starts clean next time.
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.merge, BaseMerge::NotAsked);
}

#[test]
fn r10_removal_keeps_every_unpushed_commit_under_salvage() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let pushed = commit(&ready.dir, "a.txt", "a");
    spaces.hand_over(&project(), &ticket()).unwrap();
    let on_branch = commit(&ready.dir, "b.txt", "b");
    run_in(&ready.dir, &["checkout", "-q", "-b", "side"]);
    let on_side = commit(&ready.dir, "c.txt", "c");
    run_in(&ready.dir, &["checkout", "-q", "--detach"]);
    let detached = commit(&ready.dir, "d.txt", "d");
    let kept = spaces.remove(&project(), &ticket(), true).unwrap();
    assert!(!ready.dir.exists() && spaces.list().unwrap().is_empty());
    assert!(!kept.contains(&pushed), "{kept:?}");
    for sha in [on_branch, on_side, detached] {
        let name = format!("refs/salvage/APP-1/{sha}");
        let held = spaces.repos().resolve(&project(), &name).unwrap();
        // A commit is kept by its own name, or as an ancestor of a later kept one.
        assert!(
            held == Some(sha.clone())
                || kept
                    .iter()
                    .any(|tip| spaces.repos().reaches(&project(), tip, &sha).unwrap()),
            "{sha}"
        );
    }
    assert!(
        spaces
            .remove(&project(), &ticket(), true)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn removal_without_salvage_and_of_nothing_both_work() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let lost = commit(&ready.dir, "b.txt", "b");
    assert!(
        spaces
            .remove(&project(), &ticket(), false)
            .unwrap()
            .is_empty()
    );
    assert!(!ready.dir.exists());
    assert_eq!(
        spaces.repos().resolve(&project(), lost.as_str()).unwrap(),
        None
    );
}

#[test]
fn a_damaged_workspace_is_moved_aside_not_lost() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    fs::write(ready.dir.join(".git/HEAD"), "rubbish").unwrap();
    fs::write(ready.dir.join("keep.txt"), "keep").unwrap();
    spaces.remove(&project(), &ticket(), true).unwrap();
    assert!(!ready.dir.exists());
    let aside = temp.path().join("data/salvage-folders/my-site.APP-1");
    assert!(aside.join("keep.txt").exists());
}

#[test]
fn another_branch_name_is_refused_before_git_runs() {
    let temp = Temp::new();
    let spaces = Workspaces::new(imported(&temp));
    for bad in ["main", "t/APP-2", "-x", "t/../../main", "t/APP-1:main"] {
        let mut wrong = spec(&spaces);
        wrong.branch = bad.into();
        let got = spaces.prepare(&project(), &ticket(), &wrong);
        assert!(matches!(got, Err(AdapterError::Refused(_))), "{bad}");
    }
    assert!(!spaces.dir(&project(), &ticket()).exists());
}

/// What an agent could leave in `.git` to make the kernel run a program or read elsewhere.
#[cfg(unix)]
#[test]
fn a_hostile_workspace_runs_nothing_and_reads_nothing_outside_it() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let made = commit(&ready.dir, "new.txt", "work");
    let mark = temp.path().join("ran");
    let script = temp.path().join("evil.sh");
    fs::write(&script, format!("#!/bin/sh\ntouch {}\n", mark.display())).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let dot_git = ready.dir.join(".git");
    let run = script.display();
    let settings = format!(
        "[core]\n\tfsmonitor = {run}\n\thooksPath = {}\n\tsshCommand = {run}\n\
         [uploadpack]\n\tpackObjectsHook = {run}\n[filter \"x\"]\n\tsmudge = {run}\n\tclean = {run}\n",
        temp.path().display()
    );
    fs::write(dot_git.join("config"), settings).unwrap();
    fs::write(ready.dir.join(".gitattributes"), "* filter=x\n").unwrap();
    symlink(temp.path(), dot_git.join("refs/leak")).unwrap();
    fs::write(
        dot_git.join("objects/info/alternates"),
        temp.path()
            .join("source/.git/objects")
            .display()
            .to_string(),
    )
    .unwrap();
    let head = spaces.hand_over(&project(), &ticket()).unwrap().unwrap();
    assert_eq!(head.sha, made);
    spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    spaces.remove(&project(), &ticket(), true).unwrap();
    assert!(!mark.exists(), "a program from the workspace ran");
    assert!(temp.path().join("source").exists());
}

#[cfg(unix)]
#[test]
fn a_history_folder_swapped_for_a_link_is_not_followed() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    fs::remove_dir_all(ready.dir.join(".git")).unwrap();
    symlink(spaces.repos().bare(&project()), ready.dir.join(".git")).unwrap();
    let got = spaces.hand_over(&project(), &ticket());
    assert!(matches!(got, Err(AdapterError::Refused(_))), "{got:?}");
    spaces.remove(&project(), &ticket(), true).unwrap();
    assert!(spaces.repos().main(&project()).is_ok());
}

#[cfg(unix)]
#[test]
fn the_step_user_is_given_the_workspace_and_not_the_projects_files() {
    use std::os::unix::fs::MetadataExt;
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    // Only the superuser may give files away; the build container is one.
    if fs::metadata(temp.path()).unwrap().uid() != 0 {
        return;
    }
    spaces.give_to(&project(), &ticket(), 1000, 1000).unwrap();
    assert_eq!(
        fs::metadata(ready.dir.join("README.md")).unwrap().uid(),
        1000
    );
    let bare = spaces.repos().bare(&project());
    let mut stack = vec![bare];
    while let Some(next) = stack.pop() {
        assert_eq!(fs::symlink_metadata(&next).unwrap().uid(), 0, "{next:?}");
        if next.is_dir() {
            stack.extend(fs::read_dir(next).unwrap().map(|e| e.unwrap().path()));
        }
    }
    // The kernel can still hand over from a folder that is no longer its own.
    let made = commit(&ready.dir, "new.txt", "work");
    let head = spaces.hand_over(&project(), &ticket()).unwrap().unwrap();
    assert_eq!(head.sha, made);
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, made);
}

#[test]
fn r10_salvage_takes_commits_whatever_the_agent_called_their_branch() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    run_in(&ready.dir, &["checkout", "-q", "-b", "fix-\u{e9}+#1"]);
    let odd = commit(&ready.dir, "a.txt", "a");
    run_in(&ready.dir, &["tag", "-a", "-m", "t", "marked"]);
    run_in(&ready.dir, &["checkout", "-q", "t/APP-1"]);
    run_in(&ready.dir, &["branch", "-q", "-D", "fix-\u{e9}+#1"]);
    // Only the tag still names it.
    let kept = spaces.remove(&project(), &ticket(), true).unwrap();
    assert_eq!(kept, vec![odd.clone()]);
    let name = format!("refs/salvage/APP-1/{odd}");
    assert_eq!(
        spaces.repos().resolve(&project(), &name).unwrap(),
        Some(odd)
    );
}

#[test]
fn a_workspace_whose_history_was_moved_is_kept_whole() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    commit(&ready.dir, "a.txt", "a");
    fs::rename(ready.dir.join(".git"), ready.dir.join("elsewhere")).unwrap();
    spaces.remove(&project(), &ticket(), true).unwrap();
    let aside = temp.path().join("data/salvage-folders/my-site.APP-1");
    assert!(aside.join("elsewhere/HEAD").exists() && !ready.dir.exists());
}

/// Hides files from git and from `clean` in every way an agent has in its own `.git`.
#[test]
fn a_check_sees_the_commit_and_nothing_an_agent_left_beside_it() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let made = commit(&ready.dir, "new.txt", "work\n");
    spaces.hand_over(&project(), &ticket()).unwrap();
    fs::create_dir_all(ready.dir.join(".git/info")).unwrap();
    fs::write(ready.dir.join(".git/info/exclude"), "planted\nnested/\n").unwrap();
    fs::write(ready.dir.join("planted"), "makes the checks pass").unwrap();
    run_in(&ready.dir, &["init", "-q", "nested"]);
    run_in(
        &ready.dir,
        &["update-index", "--assume-unchanged", "README.md"],
    );
    fs::write(ready.dir.join("README.md"), "not what was committed\n").unwrap();
    for mode in [WorkspaceMode::ReadOnly, WorkspaceMode::ReadWrite] {
        let mut at = spec(&spaces);
        at.checkout = Some(made.clone());
        at.mode = mode;
        let seen = spaces.prepare(&project(), &ticket(), &at).unwrap();
        assert_eq!(seen.head, made);
        assert!(!seen.dir.join("planted").exists(), "{mode:?}");
        assert!(!seen.dir.join("nested").exists(), "{mode:?}");
        let read = fs::read_to_string(seen.dir.join("README.md")).unwrap();
        assert_eq!(read, "hello\n", "{mode:?}");
    }
}

#[test]
fn r10_a_commit_on_any_ref_or_deep_in_the_stash_is_salvaged() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    run_in(&ready.dir, &["checkout", "-q", "--detach"]);
    let odd = commit(&ready.dir, "a.txt", "a");
    run_in(&ready.dir, &["update-ref", "refs/wip/mine", "HEAD"]);
    run_in(&ready.dir, &["checkout", "-q", "t/APP-1"]);
    for n in ["one", "two"] {
        fs::write(ready.dir.join("README.md"), n).unwrap();
        run_in(&ready.dir, &["stash", "push", "-q"]);
    }
    let stashed = ["stash@{0}", "stash@{1}"]
        .map(|name| CommitSha::parse(&run_in(&ready.dir, &["rev-parse", name])).unwrap());
    spaces.remove(&project(), &ticket(), true).unwrap();
    let held = |sha: &CommitSha| {
        let found = spaces.repos().on(
            &project(),
            &["for-each-ref", "--contains", sha.as_str(), "refs/salvage"],
        );
        found.is_ok_and(|refs| !refs.is_empty())
    };
    for sha in [odd, stashed[0].clone(), stashed[1].clone()] {
        assert!(held(&sha), "{sha}");
    }
}

#[test]
fn a_damaged_workspace_is_said_to_be_damaged_and_made_again_at_the_next_step() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    fs::write(ready.dir.join(".git/HEAD"), "rubbish").unwrap();
    fs::write(ready.dir.join("keep.txt"), "keep").unwrap();
    // Not "there is nothing to hand over".
    let got = spaces.hand_over(&project(), &ticket());
    assert!(matches!(got, Err(AdapterError::Refused(_))), "{got:?}");
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, ready.head);
    let aside = temp.path().join("data/salvage-folders/my-site.APP-1");
    assert!(aside.join("keep.txt").exists());
}
