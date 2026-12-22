//! The workspace manager against real repositories.

use super::*;
use crate::testutil::{Temp, commit, imported, project, run_in};
use domain::command::WorkspaceMode;

fn ticket() -> TicketId {
    TicketId::parse("APP-1").unwrap()
}

fn spec(spaces: &Workspaces) -> WorkspaceSpec {
    WorkspaceSpec {
        branch: Some("t/APP-1".into()),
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

/// An attempt lost after its commit and before its hand-over leaves the commit in the
/// workspace, where the step given out again goes on from it (spec 04 section 3).
#[test]
fn a_repeated_attempt_goes_on_from_the_commits_of_the_lost_one() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let lost = commit(&ready.dir, "new.txt", "work");
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, lost);
    // The same for rework: what is only ahead of the handed-over branch stays.
    spaces.hand_over(&project(), &ticket()).unwrap();
    let lost = commit(&again.dir, "more.txt", "rework");
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, lost);
}

/// The same, but another worker did the step meanwhile and handed its own over. The next
/// step here starts from that, and does not put the lost commit over it.
#[test]
fn a_step_starts_from_what_another_worker_handed_over_not_from_a_lost_commit_here() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let lost = commit(&ready.dir, "lost.txt", "never handed over");
    let other = temp.path().join("other-worker");
    let bare = spaces.repos().bare(&project());
    crate::testutil::git()
        .text(&[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            other.to_str().unwrap(),
        ])
        .unwrap();
    let theirs = commit(&other, "theirs.txt", "handed over");
    let from = other.join(".git");
    spaces
        .repos()
        .on(
            &project(),
            &[
                "fetch",
                "-q",
                from.to_str().unwrap(),
                "HEAD:refs/heads/t/APP-1",
            ],
        )
        .unwrap();
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, theirs);
    let head = spaces.hand_over(&project(), &ticket()).unwrap().unwrap();
    assert_eq!(head.sha, theirs);
    // The lost commit is not thrown away (R10).
    let kept = format!("refs/salvage/APP-1/{lost}");
    assert_eq!(
        spaces.repos().resolve(&project(), &kept).unwrap(),
        Some(lost)
    );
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
        wrong.branch = Some(bad.into());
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
    let damaged = matches!(got, Err(NotHandedOver::Failed(AdapterError::Refused(_))));
    assert!(damaged, "{got:?}");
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
    let damaged = matches!(got, Err(NotHandedOver::Failed(AdapterError::Refused(_))));
    assert!(damaged, "{got:?}");
    let again = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(again.head, ready.head);
    let aside = temp.path().join("data/salvage-folders/my-site.APP-1");
    assert!(aside.join("keep.txt").exists());
}

#[test]
fn a_look_is_one_commit_with_no_branch_and_goes_with_its_attempt() {
    let temp = Temp::new();
    let (spaces, _ready) = set_up(&temp);
    let main = spaces.repos().main(&project()).unwrap().commit;
    let attempt = domain::types::AttemptId::new(7);
    let look = spaces.look(&project(), attempt, &main).unwrap();
    assert_eq!(look.head, main);
    assert!(
        look.dir
            .ends_with(Workspaces::look_relative(&project(), attempt))
    );
    spaces.remove_look(&project(), attempt).unwrap();
    assert!(!look.dir.exists());
}

const KEY: &str = "canary/workspace-key-0123456789";

fn looking(spaces: Workspaces) -> Workspaces {
    spaces.looking_for(std::sync::Arc::new(|| {
        let key = crate::leak::Secret {
            value: KEY.to_string(),
            name: "the key".to_string(),
        };
        crate::leak::Sought::new([key], [])
    }))
}

fn leaks_of(spaces: &Workspaces) -> Vec<Leak> {
    match spaces.hand_over(&project(), &ticket()) {
        Err(NotHandedOver::Leaked(leaks)) => leaks,
        other => panic!("{other:?}"),
    }
}

/// Every object the project's repository has, as one text.
fn objects_of(spaces: &Workspaces) -> String {
    let all = ["cat-file", "--batch-all-objects", "--batch"];
    spaces.repos().on(&project(), &all).unwrap()
}

/// What a step did in its workspace that lets the key out.
type Leaking<'a> = &'a dyn Fn(&Path);

#[test]
fn l08_a_key_in_any_new_commit_keeps_the_whole_branch_from_being_handed_over() {
    let binary = format!("\u{0}\u{1}{KEY}\u{0}");
    // A file of an earlier commit that the last one no longer has, a binary one among
    // them; a message; a file's name, which here spans two folders.
    let cases: [(Leaking<'_>, &str); 4] = [
        (
            &|dir| {
                commit(dir, "data.bin", &binary);
                run_in(dir, &["rm", "-q", "data.bin"]);
                run_in(dir, &["commit", "-q", "-m", "gone again"]);
            },
            "the file data.bin",
        ),
        // Only the merge itself ever had it: neither side, and not the last commit.
        (
            &|dir| {
                run_in(dir, &["checkout", "-q", "-b", "side"]);
                commit(dir, "side.txt", "side");
                run_in(dir, &["checkout", "-q", "t/APP-1"]);
                commit(dir, "own.txt", "own");
                run_in(dir, &["merge", "-q", "--no-commit", "side"]);
                commit(dir, "merged.txt", KEY);
                run_in(dir, &["rm", "-q", "merged.txt"]);
                run_in(dir, &["commit", "-q", "-m", "gone again"]);
            },
            "the file merged.txt",
        ),
        (
            &|dir| {
                commit(dir, "note.txt", "fine");
                run_in(dir, &["commit", "-q", "--allow-empty", "-m", KEY]);
            },
            "the message of a saved change",
        ),
        (
            &|dir| {
                fs::create_dir_all(dir.join("canary")).unwrap();
                commit(dir, KEY, "fine");
            },
            "the name of a file",
        ),
    ];
    for (leak, place) in cases {
        let temp = Temp::new();
        let (spaces, ready) = set_up(&temp);
        let spaces = looking(spaces);
        leak(&ready.dir);
        let leaks = leaks_of(&spaces);
        assert!(
            leaks.iter().any(|l| l.place.starts_with(place)),
            "{place}: {leaks:?}"
        );
        assert!(!format!("{leaks:?}").contains(KEY), "{leaks:?}");
        let branch = spaces.repos().resolve(&project(), "refs/heads/t/APP-1");
        assert_eq!(branch.unwrap(), None, "{place}");
        assert!(!objects_of(&spaces).contains(KEY), "{place}");
        assert!(!ready.dir.exists(), "the workspace goes with it");
        let checks = temp.path().join("data/quarantine");
        assert_eq!(fs::read_dir(checks).unwrap().count(), 0);
        // The next step starts clean and hands over as usual.
        let again = spaces
            .prepare(&project(), &ticket(), &spec(&spaces))
            .unwrap();
        let made = commit(&again.dir, "new.txt", "work");
        let head = spaces.hand_over(&project(), &ticket()).unwrap().unwrap();
        assert_eq!(head.sha, made);
    }
}

#[test]
fn l08_a_key_is_neither_salvaged_nor_given_to_a_later_step() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let spaces = looking(spaces);
    // A stopped step left commits that were never handed over.
    commit(&ready.dir, "leak.txt", KEY);
    let next = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(next.head, ready.head);
    assert!(!next.dir.join("leak.txt").exists());
    let dropped: Vec<_> = next.dropped.iter().map(|l| l.place.as_str()).collect();
    assert_eq!(dropped, ["the file leak.txt"]);
    let clean = commit(&next.dir, "clean.txt", "work");
    run_in(&next.dir, &["checkout", "-q", "--detach"]);
    let bad = commit(&next.dir, "leak.txt", KEY);
    let kept = spaces.remove(&project(), &ticket(), true).unwrap();
    assert_eq!(kept, [clean], "{bad}");
    assert!(!objects_of(&spaces).contains(KEY));
}

#[test]
fn l08_work_that_cannot_be_searched_is_given_to_no_later_step() {
    let temp = Temp::new();
    let (spaces, ready) = set_up(&temp);
    let spaces = looking(spaces);
    commit(&ready.dir, "leak.txt", KEY);
    commit(&ready.dir, "other.txt", "soon gone");
    let gone = run_in(&ready.dir, &["rev-parse", "HEAD:other.txt"]);
    run_in(&ready.dir, &["rm", "-q", "other.txt"]);
    run_in(&ready.dir, &["commit", "-q", "-m", "without it"]);
    // The tip can still be checked out, but not all of its history can be read.
    let (folder, file) = gone.split_at(2);
    fs::remove_file(ready.dir.join(".git/objects").join(folder).join(file)).unwrap();
    let next = spaces
        .prepare(&project(), &ticket(), &spec(&spaces))
        .unwrap();
    assert_eq!(next.head, ready.head);
    assert!(!next.dir.join("leak.txt").exists());
}
