//! Model of the merge queue and its effect (spec 04 sections 6 and 13; spec 03 section 11).
//!
//! Models: `crates/core/src/apply/merge.rs` (queue, candidate, verification, applying the
//! result of the `ForgeMerge` effect) and `crates/engine/src/` (running the outbox: record
//! the effect, execute it, store its result, apply it). The code names this model.
//!
//! Two changes, each verified alone on the same base, enter a serial queue in either order
//! (and may be enqueued while the other is in flight). The head gets a candidate (the main
//! the forge reports now, plus the change); if main already contains the change it is merged
//! without an effect; the candidate may not apply (conflict, back to rework); its tree is
//! verified unless already verified (and verification may fail); then the effect
//! `ForgeMerge { candidate, expect_main }` is recorded, executed (a compare-and-swap of main
//! from the base to the candidate) and its result applied. Combining both changes fails
//! verification. Main can move from outside at any time, the forge can fail (before acting,
//! or after acting with an error answer), and the kernel can crash after the forge acted
//! but before the result was recorded; the effect is then executed again. A person can clear
//! an incident, which queues the change again.
//!
//! Design assumptions about the code (hold the builders to them):
//! 1. A re-executed `ForgeMerge` recognises its own finished swap by containment (the change
//!    is in main's history), not by "main equals the candidate": main may have moved on.
//! 2. Before building a candidate the kernel reads main from the forge and, if the change is
//!    already in main, records it merged and queues no effect. Clearing an incident therefore
//!    never merges a change twice.
//! 3. The queue is durable and the head leaves it only with a final state (merged, back to
//!    rework, incident); an applied `BaseMoved` rebuilds, never drops.
//! 4. Every candidate tree that is not already verified is verified before the effect is
//!    recorded, in every round, whatever happened before.
//! 5. An effect result of "failed" is not "merged": the retry decides, the second failure of
//!    one effect is an incident (which may then hold a change the forge already merged).
//!
// enforces: INV6 INV7 INV8
//!
//! Bounds: 2 changes, 5 moves of main from outside, 3 forge failures (the second failure of
//! one effect is an incident), 2 kernel crashes, 5 rounds per change (the code's bound), 2
//! incidents cleared; trees are (generation of outside base, set of merged changes). The
//! test prints the sizes.

#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use testkit::explore::{Failure, Safety, explore};

const MAX_ROUNDS: u8 = 5;
const OUTSIDE_MOVES: u8 = 5;
const MAX_TRIES: u8 = 2;
const BOUND: usize = 5_000_000;

/// A tree: which outside commit it sits on and which of our changes it contains (bit set).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
struct Tree {
    generation: u8,
    mask: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Ch {
    New,
    Queued,
    Merged,
    Rework,
    Incident,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Res {
    Merged,
    BaseMoved(Tree),
    Failed,
}

/// The recorded effect `ForgeMerge { candidate, expect_main }` and how often it was tried.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Job {
    base: Tree,
    cand: Tree,
    tries: u8,
}

/// The head of the queue, durable: where its merge round has got to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Phase {
    Idle,
    Build,
    Built(Tree),
    Ready(Job),
    Pending(Job),
    Done(Job, Res),
}

/// A deliberately broken kernel: each variant is one rule of the real code left out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Bug {
    None,
    /// Skip verification in every round after the first.
    SkipReverify,
    /// Recognise a finished merge only when main equals the candidate (spec wording).
    EqualOnly,
    /// Treat a failed effect as merged.
    FailureMeansMerged,
    /// Drop the head of the queue when the base moved.
    DropsOnBaseMoved,
    /// Do not look for the change in main before building a candidate.
    NoContainmentCheck,
    /// Both gaps at once: equality recognition and no containment check at build time.
    EqualOnlyAndNoCheck,
}

impl Bug {
    fn equality_only(self) -> bool {
        matches!(self, Bug::EqualOnly | Bug::EqualOnlyAndNoCheck)
    }

    fn skips_containment_check(self) -> bool {
        matches!(self, Bug::NoContainmentCheck | Bug::EqualOnlyAndNoCheck)
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct World {
    ch: [Ch; 2],
    queue: Vec<u8>,
    phase: Phase,
    rounds: [u8; 2],
    kmain: Tree,
    verified: BTreeSet<Tree>,
    fmain: Tree,
    forge_fails: u8,
    outside: u8,
    crashes: u8,
    clears: u8,
    double_merge: bool,
    main_ok: bool,
    bug: Bug,
}

fn start(bug: Bug) -> World {
    let base = Tree {
        generation: 0,
        mask: 0,
    };
    let alone = [1u8, 2].map(|mask| Tree {
        generation: 0,
        mask,
    });
    World {
        ch: [Ch::New; 2],
        queue: vec![],
        phase: Phase::Idle,
        rounds: [0; 2],
        kmain: base,
        verified: alone.into_iter().collect(),
        fmain: base,
        forge_fails: 3,
        outside: OUTSIDE_MOVES,
        crashes: 2,
        clears: 2,
        double_merge: false,
        main_ok: true,
        bug,
    }
}

type Step = (String, World);

fn bit(c: u8) -> u8 {
    1 << c
}

fn is_final(c: Ch) -> bool {
    matches!(c, Ch::Merged | Ch::Rework | Ch::Incident)
}

/// The head leaves the queue with the given end state; the round is over.
fn finish(w: &mut World, c: Ch) {
    let head = w.queue.remove(0);
    w.ch[head as usize] = c;
    w.phase = Phase::Idle;
}

fn queue_steps(w: &World, out: &mut Vec<Step>) {
    for c in 0..2u8 {
        if w.ch[c as usize] == Ch::New {
            let mut n = w.clone();
            n.ch[c as usize] = Ch::Queued;
            n.queue.push(c);
            out.push((format!("enqueue change {c}"), n));
        }
        if w.ch[c as usize] == Ch::Incident && w.clears > 0 {
            let mut n = w.clone();
            n.clears -= 1;
            n.ch[c as usize] = Ch::Queued;
            n.rounds[c as usize] = 0;
            n.queue.push(c);
            out.push((format!("a person clears the incident of change {c}"), n));
        }
    }
    if w.phase == Phase::Idle && !w.queue.is_empty() {
        out.push((
            "take the head of the queue".into(),
            World {
                phase: Phase::Build,
                ..w.clone()
            },
        ));
    }
}

/// Read main from the forge; stop if the change is in it; build the candidate on it, which
/// may not apply.
fn build_steps(w: &World, head: u8, out: &mut Vec<Step>) {
    let main = w.fmain;
    let mut n = w.clone();
    n.kmain = main;
    if main.mask & bit(head) != 0 && !w.bug.skips_containment_check() {
        finish(&mut n, Ch::Merged);
        out.push((
            format!("change {head} is already in main {main:?}: merged"),
            n,
        ));
        return;
    }
    let cand = Tree {
        generation: main.generation,
        mask: main.mask | bit(head),
    };
    let mut ok = n.clone();
    ok.phase = Phase::Built(cand);
    out.push((format!("build candidate {cand:?} on {main:?}"), ok));
    if main.generation > 0 {
        finish(&mut n, Ch::Rework);
        out.push((
            format!("the candidate on {main:?} does not apply: conflict"),
            n,
        ));
    }
}

/// Verify the candidate (unless its tree is already verified), then record the effect.
fn candidate_steps(w: &World, out: &mut Vec<Step>) {
    let Some(&head) = w.queue.first() else { return };
    let mut n = w.clone();
    match w.phase {
        Phase::Build => build_steps(w, head, out),
        Phase::Built(cand) => {
            let job = Job {
                base: w.kmain,
                cand,
                tries: 0,
            };
            let skip = w.bug == Bug::SkipReverify && w.rounds[head as usize] > 0;
            if w.verified.contains(&cand) || skip {
                n.phase = Phase::Ready(job);
                out.push((format!("{cand:?} needs no verification"), n));
                return;
            }
            let mut fail = n.clone();
            finish(&mut fail, Ch::Rework);
            out.push((format!("verification of {cand:?} fails: rework"), fail));
            if cand.mask != 3 {
                n.verified.insert(cand);
                n.phase = Phase::Ready(job);
                out.push((format!("verification of {cand:?} passes"), n));
            }
        }
        Phase::Ready(job) => {
            n.phase = Phase::Pending(job);
            out.push(("record the effect ForgeMerge".into(), n));
        }
        Phase::Idle | Phase::Pending(_) | Phase::Done(..) => {}
    }
}

/// What the forge does when asked to swap main from `base` to `cand` for the head.
fn forge_cas(w: &mut World, head: u8, job: Job) -> Res {
    let in_main = w.fmain.mask & bit(head) != 0;
    let recognised = if w.bug.equality_only() {
        w.fmain == job.cand
    } else {
        in_main
    };
    if w.fmain == job.base {
        w.double_merge |= in_main;
        w.main_ok &= w.verified.contains(&job.cand);
        w.fmain = job.cand;
        Res::Merged
    } else if recognised {
        Res::Merged
    } else {
        Res::BaseMoved(w.fmain)
    }
}

fn effect_steps(w: &World, out: &mut Vec<Step>) {
    let (Some(&head), Phase::Pending(job)) = (w.queue.first(), w.phase) else {
        return;
    };
    if w.forge_fails > 0 {
        let n = World {
            forge_fails: w.forge_fails - 1,
            phase: Phase::Done(job, Res::Failed),
            ..w.clone()
        };
        out.push(("the forge fails before acting; recorded".into(), n));
        // The forge acts and then answers with an error (a timeout after the swap).
        let mut late = n_after(w, head, job);
        if late.fmain != w.fmain {
            late.forge_fails -= 1;
            late.phase = Phase::Done(job, Res::Failed);
            out.push((
                "the forge merges and then answers with an error".into(),
                late,
            ));
        }
    }
    let mut done = w.clone();
    let res = forge_cas(&mut done, head, job);
    let crashed = World {
        crashes: w.crashes.saturating_sub(1),
        ..done.clone()
    };
    done.phase = Phase::Done(job, res);
    out.push((format!("execute the effect: {res:?}; recorded"), done));
    if w.crashes > 0 {
        out.push((
            format!("execute the effect: {res:?}; the kernel crashes before recording"),
            crashed,
        ));
    }
}

fn n_after(w: &World, head: u8, job: Job) -> World {
    let mut n = w.clone();
    forge_cas(&mut n, head, job);
    n
}

fn apply_steps(w: &World, out: &mut Vec<Step>) {
    let (Some(&head), Phase::Done(job, res)) = (w.queue.first(), w.phase) else {
        return;
    };
    let mut n = w.clone();
    match res {
        Res::Merged => {
            n.kmain = job.cand;
            finish(&mut n, Ch::Merged);
        }
        Res::BaseMoved(actual) => {
            n.kmain = actual;
            n.rounds[head as usize] += 1;
            if w.bug == Bug::DropsOnBaseMoved {
                n.queue.remove(0);
                n.phase = Phase::Idle;
            } else if n.rounds[head as usize] >= MAX_ROUNDS {
                finish(&mut n, Ch::Incident);
            } else {
                n.phase = Phase::Build;
            }
        }
        Res::Failed if w.bug == Bug::FailureMeansMerged => finish(&mut n, Ch::Merged),
        Res::Failed if job.tries + 1 >= MAX_TRIES => finish(&mut n, Ch::Incident),
        Res::Failed => {
            n.phase = Phase::Pending(Job {
                tries: job.tries + 1,
                ..job
            })
        }
    }
    out.push((format!("apply the recorded result {res:?}"), n));
}

fn world_steps(w: &World, out: &mut Vec<Step>) {
    if w.outside > 0 && (!w.ch.iter().all(|c| is_final(*c)) || w.clears > 0) {
        let mut n = World {
            outside: w.outside - 1,
            ..w.clone()
        };
        n.fmain.generation += 1;
        out.push(("main moves from outside".into(), n));
    }
}

fn successors(w: &World) -> Vec<Step> {
    let mut out = Vec::new();
    queue_steps(w, &mut out);
    candidate_steps(w, &mut out);
    effect_steps(w, &mut out);
    apply_steps(w, &mut out);
    world_steps(w, &mut out);
    out
}

const INV6: &str = "INV6: main only points at a verified tree";
const ONCE: &str = "no change is merged twice";
const MERGED_IS_IN_MAIN: &str = "a change the kernel calls merged is in main";
const REWORK_NOT_IN_MAIN: &str = "a change sent back to rework is not in main";
const QUEUE_IS_QUEUED: &str = "the queue holds exactly the queued changes";

fn safety() -> [Safety<World>; 5] {
    [
        Safety {
            name: INV6,
            holds: |w| w.main_ok,
        },
        Safety {
            name: ONCE,
            holds: |w| !w.double_merge,
        },
        Safety {
            name: MERGED_IS_IN_MAIN,
            holds: |w| {
                (0..2u8).all(|c| w.ch[c as usize] != Ch::Merged || w.fmain.mask & bit(c) != 0)
            },
        },
        Safety {
            name: REWORK_NOT_IN_MAIN,
            holds: |w| {
                (0..2u8).all(|c| w.ch[c as usize] != Ch::Rework || w.fmain.mask & bit(c) == 0)
            },
        },
        Safety {
            name: QUEUE_IS_QUEUED,
            holds: |w| {
                (0..2u8).all(|c| (w.ch[c as usize] == Ch::Queued) == w.queue.contains(&c))
                    && w.queue.len() <= 2
            },
        },
    ]
}

/// Terminal: every change merged, in rework or in an incident. A change that is in main is
/// merged for the kernel too, or else in an open incident (a forge failing after a crash
/// leaves the truth for the person; clearing it merges nothing twice).
fn accepting(w: &World) -> bool {
    let consistent = |c: u8| match w.ch[c as usize] {
        Ch::Merged => w.fmain.mask & bit(c) != 0,
        Ch::Incident => true,
        Ch::Rework => w.fmain.mask & bit(c) == 0,
        Ch::New | Ch::Queued => false,
    };
    w.queue.is_empty() && w.phase == Phase::Idle && (0..2u8).all(consistent)
}

#[test]
fn inv6_merge_queue_never_moves_main_to_an_unverified_tree_or_merges_twice() {
    let started = std::time::Instant::now();
    let got = explore(start(Bug::None), successors, &safety(), accepting, BOUND);
    let c = got.unwrap_or_else(|f| panic!("model violated:\n{}", f.render()));
    println!(
        "merge queue model: {} states, {} transitions, depth {}, {} terminal, {:?}",
        c.states,
        c.transitions,
        c.depth,
        c.terminal,
        started.elapsed()
    );
    assert!(c.states > 100, "the model should be non-trivial");
}

/// Explore with only `property` as the safety property: `bug` must violate it.
fn caught(bug: Bug, property: &'static str) {
    let only: Vec<_> = safety()
        .into_iter()
        .filter(|s| s.name == property)
        .collect();
    assert_eq!(only.len(), 1, "unknown property {property}");
    match explore(start(bug), successors, &only, accepting, BOUND) {
        Err(Failure::Safety { name, trace }) => {
            println!("{bug:?}: {name}, in {} steps", trace.steps.len());
        }
        other => panic!("{property:?} must be violated by {bug:?}, got {other:?}"),
    }
}

#[test]
fn inv6_merging_without_reverifying_after_the_base_moved_is_caught() {
    caught(Bug::SkipReverify, INV6);
}

#[test]
fn inv7_recognising_a_finished_merge_only_by_equality_is_caught() {
    // The spec says a re-executed merge "finds main equal to the candidate". If main moved
    // on from outside after the swap, equality fails and the effect answers "base moved".
    // Alone that is survivable only because the rebuild finds the change already in main
    // (assumption 2); with both gaps the change is merged twice.
    caught(Bug::EqualOnlyAndNoCheck, ONCE);
    let alone = explore(
        start(Bug::EqualOnly),
        successors,
        &safety(),
        accepting,
        BOUND,
    );
    assert!(
        alone.is_ok(),
        "the build-time check must cover equality: {alone:?}"
    );
}

/// Each safety property is violated by some kernel that leaves out one rule, so none is vacuous.
#[test]
fn inv6_every_property_is_violated_by_a_kernel_that_leaves_out_a_rule() {
    caught(Bug::FailureMeansMerged, MERGED_IS_IN_MAIN);
    caught(Bug::NoContainmentCheck, ONCE);
    caught(Bug::NoContainmentCheck, REWORK_NOT_IN_MAIN);
    caught(Bug::DropsOnBaseMoved, QUEUE_IS_QUEUED);
}

/// A kernel that drops a change when the base moves leaves a terminal state the explorer rejects.
#[test]
fn inv6_a_dropped_change_is_a_bad_terminal_state() {
    let got = explore(
        start(Bug::DropsOnBaseMoved),
        successors,
        &[],
        accepting,
        BOUND,
    );
    assert!(matches!(got, Err(Failure::BadTerminal { .. })), "{got:?}");
}
