//! Model of the upgrade protocol (spec 03 section 11; spec 09 section 2.9).
//!
//! Models: the supervisor in `crates/shell/src/` (and `crates/setup/src/` for the first
//! install): back up, self-test the candidate, drain, stop the old kernel, switch the
//! `current` link, start the candidate (a migration may run on its first start), canary,
//! then promote or roll back. The supervisor records its phase after each action; a crash
//! between the action and the record makes it resume from the recorded phase and do the
//! action again, so every action must be safe to repeat. A candidate that fails (any
//! forward action may fail) is quarantined and never retried.
//!
//! Design assumptions about the code (hold the builders to them):
//! 1. The order is fixed: backup, self-test, drain, stop, switch, start, canary. Rolling
//!    back is: stop the candidate, restore the backup when a migration ran (and only then:
//!    a restore discards what the old kernel wrote after the backup), switch back, start
//!    the old binary.
//! 2. The phase is one durable record; on restart the supervisor resumes from it and starts
//!    no binary by itself first. Every action is idempotent.
//! 3. Switching `current` is one atomic rename of a link, never remove-then-create.
//! 4. The migration is one transaction: it either happened or not; a candidate that failed
//!    to start may or may not have migrated, and the rollback decides from the database
//!    (is it migrated?), not from the candidate's report.
//! 5. The self-test runs against a copy of the database and never opens the real one.
//! 6. A rollback step does not fail; if one does, that is an incident for a person, not a
//!    state this model explores.
//!
// enforces: INV8
//!
//! Bounds: 1 candidate, every forward action may fail, 8 supervisor crashes (each between
//! an action and its record), one write by the old kernel after the backup, checked once
//! with a migration and once without. The test prints the sizes.

#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

use testkit::explore::{Failure, Safety, explore};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Action {
    Backup,
    SelfTest,
    Drain,
    Stop,
    Switch,
    Start,
    Canary,
    StopCandidate,
    Restore,
    SwitchBack,
    StartOld,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Phase {
    /// Moving forward: the next action is `forward_order()[pos]`.
    Forward(u8),
    /// Rolling back: the next action is `back_order()[pos]`.
    Back(u8),
    Promoted,
    RolledBack,
}

/// What an action did.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Out {
    Ok,
    /// Failed with no effect.
    Fail,
    /// The candidate's start failed after its migration had been applied.
    FailAfterMigration,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Ver {
    Old,
    New,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Db {
    Old,
    Migrated,
}

/// A deliberately broken supervisor: each variant is one rule of the real code left out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Bug {
    None,
    SwitchBeforeBackup,
    SkipBackup,
    StopBeforeDrain,
    NonAtomicSwitch,
    RetryAfterFailure,
    NoRestore,
    RestoreAlways,
    RestoreAfterStartingOld,
    SkipSwitchBack,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct World {
    phase: Phase,
    /// An action ran but its phase is not recorded yet.
    acted: Option<Out>,
    /// The `current` link as a set of targets: exactly one must be set.
    link: [bool; 2],
    running: Option<Ver>,
    db: Db,
    backup: bool,
    drained: bool,
    quarantined: bool,
    /// The old kernel wrote after the backup was taken.
    wrote: bool,
    /// A restore discarded a write although no migration had run.
    lost_write: bool,
    crashes: u8,
    needs_migration: bool,
    bug: Bug,
}

fn start(needs_migration: bool, bug: Bug) -> World {
    World {
        phase: Phase::Forward(0),
        acted: None,
        link: [true, false],
        running: Some(Ver::Old),
        db: Db::Old,
        backup: false,
        drained: false,
        quarantined: false,
        wrote: false,
        lost_write: false,
        crashes: 8,
        needs_migration,
        bug,
    }
}

fn forward_order(bug: Bug) -> [Action; 7] {
    use Action::*;
    match bug {
        Bug::SwitchBeforeBackup => [Switch, Backup, SelfTest, Drain, Stop, Start, Canary],
        Bug::StopBeforeDrain => [Backup, SelfTest, Stop, Drain, Switch, Start, Canary],
        Bug::None
        | Bug::SkipBackup
        | Bug::NonAtomicSwitch
        | Bug::RetryAfterFailure
        | Bug::NoRestore
        | Bug::RestoreAlways
        | Bug::RestoreAfterStartingOld
        | Bug::SkipSwitchBack => [Backup, SelfTest, Drain, Stop, Switch, Start, Canary],
    }
}

fn back_order(bug: Bug) -> [Action; 4] {
    use Action::*;
    if bug == Bug::RestoreAfterStartingOld {
        [StopCandidate, SwitchBack, StartOld, Restore]
    } else {
        [StopCandidate, Restore, SwitchBack, StartOld]
    }
}

type Step = (String, World);

/// Perform one action with the given outcome.
fn perform(w: &mut World, action: Action, out: Out) {
    let ok = out == Out::Ok;
    match action {
        Action::Backup => w.backup |= ok && w.bug != Bug::SkipBackup,
        Action::SelfTest | Action::Canary => {}
        Action::Drain => w.drained |= ok,
        Action::Stop => {
            if ok {
                w.running = None;
            }
        }
        Action::Switch if w.bug == Bug::NonAtomicSwitch => w.link = [false, false],
        Action::Switch => {
            if ok {
                w.link = [false, true];
            }
        }
        Action::Start => match out {
            Out::Ok => {
                w.running = Some(Ver::New);
                if w.needs_migration {
                    w.db = Db::Migrated;
                }
            }
            Out::Fail => {}
            Out::FailAfterMigration => w.db = Db::Migrated,
        },
        Action::StopCandidate => w.running = None,
        Action::Restore => restore(w),
        Action::SwitchBack => {
            if w.bug != Bug::SkipSwitchBack {
                w.link = [true, false];
            }
        }
        Action::StartOld => w.running = Some(Ver::Old),
    }
}

/// Restore the backup, when a migration ran (the bugs differ).
fn restore(w: &mut World) {
    let migrated = w.db == Db::Migrated;
    if w.bug == Bug::RestoreAlways {
        w.lost_write |= !migrated && w.wrote;
        w.db = Db::Old;
    } else if w.bug != Bug::NoRestore && migrated && w.backup {
        w.db = Db::Old;
    }
}

fn outcomes(w: &World, action: Action) -> Vec<Out> {
    match action {
        Action::Start if w.needs_migration => vec![Out::Ok, Out::Fail, Out::FailAfterMigration],
        Action::Backup
        | Action::SelfTest
        | Action::Drain
        | Action::Stop
        | Action::Switch
        | Action::Start
        | Action::Canary => vec![Out::Ok, Out::Fail],
        Action::StopCandidate | Action::Restore | Action::SwitchBack | Action::StartOld => {
            vec![Out::Ok]
        }
    }
}

fn action_steps(w: &World, action: Action, out: &mut Vec<Step>) {
    for result in outcomes(w, action) {
        let mut n = w.clone();
        perform(&mut n, action, result);
        n.acted = Some(result);
        out.push((format!("do {action:?} ({result:?})"), n));
    }
}

/// The supervisor records the phase after the action it just did.
fn record(w: &World, result: Out, out: &mut Vec<Step>) {
    let mut n = w.clone();
    n.acted = None;
    match (w.phase, result) {
        (Phase::Forward(_), Out::Fail | Out::FailAfterMigration) => {
            n.quarantined = true;
            n.phase = if w.bug == Bug::RetryAfterFailure {
                Phase::Forward(0)
            } else {
                Phase::Back(0)
            };
        }
        (Phase::Forward(6), Out::Ok) => n.phase = Phase::Promoted,
        (Phase::Forward(pos), Out::Ok) => n.phase = Phase::Forward(pos + 1),
        (Phase::Back(3), _) => n.phase = Phase::RolledBack,
        (Phase::Back(pos), _) => n.phase = Phase::Back(pos + 1),
        (Phase::Promoted | Phase::RolledBack, _) => return,
    }
    out.push(("record the phase".into(), n));
}

fn successors(w: &World) -> Vec<Step> {
    let mut out = Vec::new();
    match (w.acted, w.phase) {
        (Some(result), _) => {
            record(w, result, &mut out);
            if w.crashes > 0 {
                let mut n = w.clone();
                n.crashes -= 1;
                n.acted = None;
                out.push((
                    "the supervisor crashes before recording; it resumes from the recorded phase"
                        .into(),
                    n,
                ));
            }
        }
        (None, Phase::Forward(pos)) => {
            action_steps(w, forward_order(w.bug)[pos as usize], &mut out);
            if w.running == Some(Ver::Old) && w.backup && !w.wrote {
                let mut n = w.clone();
                n.wrote = true;
                out.push(("the old kernel writes after the backup".into(), n));
            }
        }
        (None, Phase::Back(pos)) => action_steps(w, back_order(w.bug)[pos as usize], &mut out),
        (None, Phase::Promoted | Phase::RolledBack) => {}
    }
    out
}

const ONE_CURRENT: &str = "exactly one version is current";
const NOT_UNDER_OLD: &str = "the database is never migrated under the older binary";
const MIGRATED_HAS_BACKUP: &str = "a migrated database always has a backup";
const SWITCH_AFTER_BACKUP: &str = "current is switched only after the backup";
const NEVER_RETRIED: &str = "a quarantined candidate is never retried";
const CLEAN_ROLLBACK: &str = "a rolled back system is back on the old, unmigrated state";
const RUNNING_IS_CURRENT: &str = "the running binary is the one current points at";
const NO_LOST_WRITES: &str = "a restore never discards writes unless a migration ran";
const DRAIN_FIRST: &str = "the old kernel is stopped only after draining";

fn safety() -> [Safety<World>; 9] {
    [
        Safety {
            name: ONE_CURRENT,
            holds: |w| w.link.iter().filter(|l| **l).count() == 1,
        },
        Safety {
            name: NOT_UNDER_OLD,
            holds: |w| !(w.running == Some(Ver::Old) && w.db == Db::Migrated),
        },
        Safety {
            name: MIGRATED_HAS_BACKUP,
            holds: |w| w.db == Db::Old || w.backup,
        },
        Safety {
            name: SWITCH_AFTER_BACKUP,
            holds: |w| !w.link[1] || w.backup,
        },
        Safety {
            name: NEVER_RETRIED,
            holds: |w| !w.quarantined || !matches!(w.phase, Phase::Forward(_)),
        },
        Safety {
            name: CLEAN_ROLLBACK,
            holds: |w| {
                w.phase != Phase::RolledBack
                    || (w.link == [true, false] && w.running == Some(Ver::Old) && w.db == Db::Old)
            },
        },
        Safety {
            name: RUNNING_IS_CURRENT,
            holds: |w| match w.running {
                None => true,
                Some(Ver::Old) => w.link[0],
                Some(Ver::New) => w.link[1],
            },
        },
        Safety {
            name: NO_LOST_WRITES,
            holds: |w| !w.lost_write,
        },
        Safety {
            name: DRAIN_FIRST,
            holds: |w| !matches!(w.phase, Phase::Forward(_)) || w.running.is_some() || w.drained,
        },
    ]
}

/// Terminal: promoted (new current, running, migrated if needed, backed up) or rolled back and
/// quarantined.
fn accepting(w: &World) -> bool {
    match w.phase {
        Phase::Promoted => {
            w.link == [false, true]
                && w.running == Some(Ver::New)
                && (w.db == Db::Migrated) == w.needs_migration
                && w.backup
                && !w.quarantined
        }
        Phase::RolledBack => w.quarantined && w.link == [true, false] && w.db == Db::Old,
        Phase::Forward(_) | Phase::Back(_) => false,
    }
}

const BOUND: usize = 1_000_000;

#[test]
fn inv8_upgrade_ends_promoted_or_rolled_back_whatever_crashes() {
    for needs_migration in [false, true] {
        let started = std::time::Instant::now();
        let got = explore(
            start(needs_migration, Bug::None),
            successors,
            &safety(),
            accepting,
            BOUND,
        );
        let c = got.unwrap_or_else(|f| panic!("model violated:\n{}", f.render()));
        println!(
            "upgrade model (migration: {needs_migration}): {} states, {} transitions, depth {}, {} terminal, {:?}",
            c.states,
            c.transitions,
            c.depth,
            c.terminal,
            started.elapsed()
        );
        assert!(c.states > 50, "the model should be non-trivial");
    }
}

/// Explore with only `property` as the safety property: `bug` must violate it.
fn caught(bug: Bug, property: &'static str) {
    let only: Vec<_> = safety()
        .into_iter()
        .filter(|s| s.name == property)
        .collect();
    assert_eq!(only.len(), 1, "unknown property {property}");
    match explore(start(true, bug), successors, &only, accepting, BOUND) {
        Err(Failure::Safety { name, trace }) => {
            println!("{bug:?}: {name}, in {} steps", trace.steps.len());
        }
        other => panic!("{property:?} must be violated by {bug:?}, got {other:?}"),
    }
}

#[test]
fn inv8_switching_current_before_the_backup_is_caught() {
    caught(Bug::SwitchBeforeBackup, SWITCH_AFTER_BACKUP);
}

/// Each safety property is violated by some supervisor that leaves out one rule, so none is vacuous.
#[test]
fn inv8_every_property_is_violated_by_a_supervisor_that_leaves_out_a_rule() {
    caught(Bug::NonAtomicSwitch, ONE_CURRENT);
    caught(Bug::NoRestore, NOT_UNDER_OLD);
    caught(Bug::RestoreAfterStartingOld, NOT_UNDER_OLD);
    caught(Bug::SkipBackup, MIGRATED_HAS_BACKUP);
    caught(Bug::RetryAfterFailure, NEVER_RETRIED);
    caught(Bug::NoRestore, CLEAN_ROLLBACK);
    caught(Bug::SkipSwitchBack, RUNNING_IS_CURRENT);
    caught(Bug::RestoreAlways, NO_LOST_WRITES);
    caught(Bug::StopBeforeDrain, DRAIN_FIRST);
}
