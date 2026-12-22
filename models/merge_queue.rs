//! Model of the merge queue and its effect (spec 04 sections 4, 6 and 13; spec 03 section 11).
//!
//! Models, and each of these names this file:
//! - `crates/core/src/pipeline/merge.rs`: the queue, the repair that goes to the front, the
//!   head that steps aside, the candidate, the rounds, the answer to the `ForgeMerge` effect.
//! - `crates/core/src/pipeline/verify.rs`: the base found broken and its repair ticket.
//! - `crates/core/src/apply/reports.rs`: sorting a failed gate (work, broken base, moved base).
//! - `crates/engine/src/executor.rs`: running the outbox (record the effect, execute it, store
//!   its result, apply it).
//!
//! Two ordinary changes, each right on its own, and the repair of a broken base share one
//! serial queue. The head gets a candidate on the `main` the kernel knows; its gates run (a
//! tree already passed is not run again; the two ordinary changes fail together); a pass on the
//! current `main` records `ForgeMerge { candidate, expect_main }`, and the forge swaps `main`
//! from the base to the candidate. Meanwhile, at any point, `main` can move from outside
//! (harmlessly, broken, or mended), the kernel hears of it later, another ticket's checks find
//! the base broken, the forge refuses, and the answer of a swap is lost (a crash or a time-out
//! between the merge and its record), after which the same effect runs again.
//!
//! A gate that fails on the candidate and on its base is nobody's work: the base is broken if
//! it is still `main` (the repair is filed, goes to the front, and the other head steps aside
//! keeping its place), and otherwise the candidate is built again. For the repair a failing
//! gate is always work.
//!
//! What the forge must do for this to hold: a swap asked again recognises its own finished
//! work by containment (the change is in `main`), not by "`main` equals the candidate",
//! because `main` may have moved on; and it says "refused" only when the change is not in
//! `main`. A change that `main` already holds adds nothing: it applies and fails no gate of
//! its own.
//!
// enforces: INV6 INV7 INV8
//!
//! Bounds: 2 changes and 1 repair, 3 moves of `main` from outside (1 of them breaking), 1
//! refusal, 2 lost answers, 3 rounds (the code's bound is a setting, 5), 1 fault of the
//! repair's own, 1 decision by a person about a parked change. A tree is (generation of
//! outside `main`, set of merged changes, broken). The test prints the sizes.

#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use testkit::explore::{Failure, Safety, explore};

const MAX_ROUNDS: u8 = 3;
const OUTSIDE_MOVES: u8 = 3;
const BOUND: usize = 5_000_000;
/// The repair ticket's change; 0 and 1 are ordinary.
const REPAIR: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
struct Tree {
    generation: u8,
    mask: u8,
    broken: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Ch {
    /// The repair before the base was found broken (or after it was cancelled).
    Unfiled,
    New,
    Queued,
    Merged,
    Rework,
    /// Left the queue with an incident; a person decides.
    Parked,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Res {
    Merged,
    BaseMoved,
    Refused,
}

/// A candidate and the `main` it was built on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Built {
    base: Tree,
    cand: Tree,
}

/// The merge step of the head: its candidate, once built.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Round {
    who: u8,
    built: Option<Built>,
}

/// The recorded effect `ForgeMerge`, and its recorded result.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Effect {
    who: u8,
    built: Built,
    result: Option<Res>,
}

/// A deliberately broken kernel: each variant is one rule of the real code left out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Bug {
    None,
    /// Skip the gates in every round after the first.
    SkipReverify,
    /// The forge recognises a finished merge only when `main` equals the candidate.
    EqualOnly,
    /// Treat a refused effect as merged.
    FailureMeansMerged,
    /// Drop the head of the queue when the base moved.
    DropsOnBaseMoved,
    /// The repair waits its turn like everybody else.
    RepairQueuesBehind,
    /// The head keeps its merge step behind a broken base.
    HeldHeadKeepsStep,
    /// A base that is no longer `main` and fails is charged to the change.
    BlamesMovedBase,
    /// A base that is no longer `main` and fails marks the project broken.
    MarksStaleBase,
    /// A lost answer is charged to the change instead of asking again.
    LostAnswerIsWork,
    /// The head that steps aside goes to the back of the queue.
    HeldHeadGoesBack,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct World {
    ch: [Ch; 3],
    queue: Vec<u8>,
    round: Option<Round>,
    effect: Option<Effect>,
    rounds: u8,
    /// The kernel's mark: `base_broken`.
    marked: bool,
    kmain: Tree,
    fmain: Tree,
    verified: BTreeSet<Tree>,
    outside: u8,
    breaks: u8,
    refusals: u8,
    lost: u8,
    repair_faults: u8,
    decisions: u8,
    double_merge: bool,
    main_ok: bool,
    blamed_for_base: bool,
    marked_a_good_main: bool,
    /// Two ordinary changes that both stayed queued swapped places.
    overtaken: bool,
    bug: Bug,
}

fn start(bug: Bug) -> World {
    let base = Tree {
        generation: 0,
        mask: 0,
        broken: false,
    };
    World {
        ch: [Ch::New, Ch::New, Ch::Unfiled],
        queue: vec![],
        round: None,
        effect: None,
        rounds: 0,
        marked: false,
        kmain: base,
        fmain: base,
        verified: BTreeSet::new(),
        outside: OUTSIDE_MOVES,
        breaks: 1,
        refusals: 1,
        lost: 2,
        repair_faults: 1,
        decisions: 1,
        double_merge: false,
        main_ok: true,
        blamed_for_base: false,
        marked_a_good_main: false,
        overtaken: false,
        bug,
    }
}

type Step = (String, World);

fn bit(c: u8) -> u8 {
    1 << c
}

impl World {
    fn held(&self, c: u8) -> bool {
        self.marked && c != REPAIR
    }

    fn has_turn(&self, c: u8) -> bool {
        self.queue.first() == Some(&c) && !self.held(c)
    }

    fn join(&mut self, c: u8) {
        let ahead = c == REPAIR && self.bug != Bug::RepairQueuesBehind;
        let at = if ahead { 0 } else { self.queue.len() };
        self.queue.insert(at, c);
        self.ch[c as usize] = Ch::Queued;
        if at == 0 {
            self.rounds = 0;
        }
    }

    fn leave(&mut self, c: u8, end: Ch) {
        if self.queue.first() == Some(&c) {
            self.rounds = 0;
        }
        self.queue.retain(|q| *q != c);
        self.round = self.round.filter(|r| r.who != c);
        self.ch[c as usize] = end;
        if c == REPAIR && end == Ch::Merged {
            self.marked = false;
        }
    }

    /// The change's own fault: an ordinary change is done with, the repair is built again.
    fn work_failure(&mut self, c: u8) {
        let again = c == REPAIR && self.repair_faults > 0;
        if again {
            self.repair_faults -= 1;
            self.leave(c, Ch::New);
        } else if c == REPAIR {
            self.leave(c, Ch::Parked);
        } else {
            self.leave(c, Ch::Rework);
        }
    }

    fn mark_broken(&mut self) {
        self.marked_a_good_main |= !self.kmain.broken;
        self.marked = true;
        if self.bug == Bug::HeldHeadGoesBack && self.queue.len() > 1 {
            self.queue.rotate_left(1);
        }
        if self.ch[REPAIR as usize] == Ch::Unfiled {
            self.ch[REPAIR as usize] = Ch::New;
        }
    }

    /// The base moved: another round, bounded. One that has no turn spends none.
    fn rebuild(&mut self, c: u8) {
        if !self.has_turn(c) {
            return;
        }
        self.rounds += 1;
        if self.rounds >= MAX_ROUNDS {
            self.leave(c, Ch::Parked);
        } else {
            self.round = Some(Round {
                who: c,
                built: None,
            });
        }
    }

    /// What `pump` does after every change of the queue: only the change whose turn it is has
    /// a merge step, and only while no merge effect is unanswered.
    fn pump(&mut self) {
        let head = self.queue.first().copied();
        let turn = head.filter(|h| !self.held(*h));
        let keeps = if self.bug == Bug::HeldHeadKeepsStep {
            head
        } else {
            turn
        };
        self.round = self.round.filter(|r| Some(r.who) == keeps);
        if self.round.is_none()
            && self.effect.is_none()
            && let Some(who) = turn
        {
            self.round = Some(Round { who, built: None });
        }
    }
}

fn step(out: &mut Vec<Step>, w: &World, label: String, change: impl FnOnce(&mut World)) {
    let mut n = w.clone();
    change(&mut n);
    n.pump();
    let ordinary = |w: &World| -> Vec<u8> {
        let queued = w.queue.iter().copied();
        queued.filter(|c| *c != REPAIR).collect()
    };
    let (before, after) = (ordinary(w), ordinary(&n));
    n.overtaken |= before.len() == 2 && after.len() == 2 && before != after;
    out.push((label, n));
}

fn ticket_steps(w: &World, out: &mut Vec<Step>) {
    for c in 0..3u8 {
        match w.ch[c as usize] {
            Ch::New => step(out, w, format!("change {c} joins the queue"), |n| n.join(c)),
            Ch::Parked if w.decisions > 0 => {
                step(out, w, format!("a person sends change {c} on"), |n| {
                    n.decisions -= 1;
                    n.join(c);
                });
                if c == REPAIR {
                    step(out, w, "a person cancels the repair".into(), |n| {
                        n.decisions -= 1;
                        n.ch[REPAIR as usize] = Ch::Unfiled;
                        n.marked = false;
                    });
                }
            }
            Ch::Unfiled | Ch::Queued | Ch::Merged | Ch::Rework | Ch::Parked => {}
        }
    }
}

/// The runner builds the candidate on the `main` the kernel knows; it may not apply.
fn build_steps(w: &World, who: u8, out: &mut Vec<Step>) {
    let base = w.kmain;
    let cand = Tree {
        generation: base.generation,
        mask: base.mask | bit(who),
        broken: base.broken && who != REPAIR,
    };
    step(out, w, format!("build {cand:?} on {base:?}"), |n| {
        n.round = Some(Round {
            who,
            built: Some(Built { base, cand }),
        });
    });
    if base.generation > 0 && base.mask & bit(who) == 0 {
        step(out, w, format!("change {who} does not apply"), |n| {
            n.work_failure(who);
        });
    }
}

/// The candidate passed: the effect is recorded if it was built on the current `main`.
fn passed(w: &mut World, who: u8, built: Built) {
    w.round = None;
    if built.base == w.kmain {
        w.effect = Some(Effect {
            who,
            built,
            result: None,
        });
    } else {
        w.rebuild(who);
    }
}

/// The candidate failed. Failing on its base too is not the change's doing, unless it is
/// the repair.
fn failed(w: &mut World, who: u8, built: Built) {
    if who == REPAIR || !built.cand.broken {
        w.work_failure(who);
    } else if built.base == w.kmain || w.bug == Bug::MarksStaleBase {
        w.mark_broken();
        w.round = None;
    } else if w.bug == Bug::BlamesMovedBase {
        w.blamed_for_base = true;
        w.work_failure(who);
    } else {
        w.round = Some(Round { who, built: None });
    }
}

fn gate_steps(w: &World, who: u8, built: Built, out: &mut Vec<Step>) {
    let cand = built.cand;
    let skip = w.bug == Bug::SkipReverify && w.rounds > 0;
    if w.verified.contains(&cand) || skip {
        step(out, w, format!("{cand:?} is not checked again"), |n| {
            passed(n, who, built);
        });
        return;
    }
    let clash = cand.mask & 3 == 3;
    if !cand.broken && !clash {
        step(out, w, format!("the gates pass on {cand:?}"), |n| {
            n.verified.insert(cand);
            passed(n, who, built);
        });
    }
    if cand.broken || clash || built.base.mask & bit(who) == 0 {
        step(out, w, format!("a gate fails on {cand:?}"), |n| {
            failed(n, who, built);
        });
    }
}

/// What the forge does when asked to swap `main` from the base to the candidate.
fn forge_swap(w: &mut World, who: u8, built: Built) -> Res {
    let in_main = w.fmain.mask & bit(who) != 0;
    let recognised = if w.bug == Bug::EqualOnly {
        // A candidate that adds nothing is still a new commit: `main` does not equal it.
        w.fmain == built.cand && built.base != built.cand
    } else {
        in_main
    };
    if recognised {
        Res::Merged
    } else if w.fmain == built.base {
        w.double_merge |= in_main;
        w.main_ok &= w.verified.contains(&built.cand);
        w.fmain = built.cand;
        Res::Merged
    } else {
        Res::BaseMoved
    }
}

fn apply_result(w: &mut World, e: Effect, result: Res) {
    w.effect = None;
    match result {
        Res::Merged => {
            w.kmain = e.built.cand;
            w.leave(e.who, Ch::Merged);
        }
        Res::BaseMoved => {
            // The executor asks where `main` is before the next round.
            w.kmain = w.fmain;
            if w.bug == Bug::DropsOnBaseMoved {
                w.queue.retain(|q| *q != e.who);
                w.round = None;
            } else {
                w.rebuild(e.who);
            }
        }
        // A new merge step for the head (after a pause, which the model does not count).
        Res::Refused if w.bug == Bug::FailureMeansMerged => w.leave(e.who, Ch::Merged),
        Res::Refused => {}
    }
}

fn effect_steps(w: &World, out: &mut Vec<Step>) {
    let Some(e) = w.effect else { return };
    if let Some(result) = e.result {
        step(out, w, format!("apply the recorded {result:?}"), |n| {
            apply_result(n, e, result);
        });
        return;
    }
    let mut asked = w.clone();
    let result = forge_swap(&mut asked, e.who, e.built);
    step(out, &asked, format!("the forge answers {result:?}"), |n| {
        n.effect = Some(Effect {
            result: Some(result),
            ..e
        });
    });
    if w.lost > 0 && asked.fmain != w.fmain {
        step(
            out,
            &asked,
            "the forge merges and the answer is lost before it is recorded".into(),
            |n| {
                n.lost -= 1;
                if n.bug == Bug::LostAnswerIsWork {
                    n.effect = None;
                    n.leave(e.who, Ch::Rework);
                }
            },
        );
    }
    if w.refusals > 0 && w.fmain.mask & bit(e.who) == 0 {
        step(out, w, "the forge refuses".into(), |n| {
            n.refusals -= 1;
            n.effect = Some(Effect {
                result: Some(Res::Refused),
                ..e
            });
        });
    }
}

fn outside_steps(w: &World, out: &mut Vec<Step>) {
    if w.kmain != w.fmain {
        step(out, w, "the kernel hears where main is".into(), |n| {
            n.kmain = n.fmain;
        });
    }
    if w.kmain.broken && !w.marked {
        step(out, w, "another ticket finds the base broken".into(), |n| {
            n.mark_broken();
        });
    }
    if w.outside == 0 || (w.queue.is_empty() && !w.ch.contains(&Ch::New)) {
        return;
    }
    let moved = |n: &mut World| {
        n.outside -= 1;
        n.fmain.generation += 1;
    };
    step(out, w, "main moves from outside".into(), moved);
    if w.fmain.broken {
        step(out, w, "main is mended from outside".into(), |n| {
            moved(n);
            n.fmain.broken = false;
        });
    } else if w.breaks > 0 {
        step(out, w, "main breaks from outside".into(), |n| {
            moved(n);
            n.breaks -= 1;
            n.fmain.broken = true;
        });
    }
}

fn successors(w: &World) -> Vec<Step> {
    let mut out = Vec::new();
    ticket_steps(w, &mut out);
    match w.round {
        Some(Round { who, built: None }) => build_steps(w, who, &mut out),
        Some(Round {
            who,
            built: Some(built),
        }) => gate_steps(w, who, built, &mut out),
        None => {}
    }
    effect_steps(w, &mut out);
    outside_steps(w, &mut out);
    out
}

const INV6: &str = "INV6: main only points at a verified tree";
const ONCE: &str = "no change is merged twice";
const MERGED_IS_IN_MAIN: &str = "a change the kernel calls merged is in main";
const REWORK_NOT_IN_MAIN: &str = "a change sent back to rework is not in main";
const QUEUE_IS_QUEUED: &str = "the queue holds exactly the queued changes";
const REPAIR_AHEAD: &str = "a repair is at the front of the queue";
const NO_STEP_WHEN_HELD: &str = "no merge step waits behind a broken base";
const BASE_IS_NOBODYS_WORK: &str = "no change is charged with a broken base";
const MARK_IS_TRUE: &str = "the base is marked broken only when main is";
const PLACE_KEPT: &str = "a change that steps aside keeps its place";

fn safety() -> [Safety<World>; 10] {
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
                (0..3u8).all(|c| w.ch[c as usize] != Ch::Merged || w.fmain.mask & bit(c) != 0)
            },
        },
        Safety {
            name: REWORK_NOT_IN_MAIN,
            holds: |w| {
                (0..3u8).all(|c| w.ch[c as usize] != Ch::Rework || w.fmain.mask & bit(c) == 0)
            },
        },
        Safety {
            name: QUEUE_IS_QUEUED,
            holds: |w| {
                let queued = |c: u8| w.ch[c as usize] == Ch::Queued;
                (0..3u8).all(|c| queued(c) == w.queue.contains(&c)) && w.queue.len() <= 3
            },
        },
        Safety {
            name: REPAIR_AHEAD,
            holds: |w| !w.queue.contains(&REPAIR) || w.queue.first() == Some(&REPAIR),
        },
        Safety {
            name: NO_STEP_WHEN_HELD,
            holds: |w| w.round.is_none_or(|r| !w.held(r.who)),
        },
        Safety {
            name: BASE_IS_NOBODYS_WORK,
            holds: |w| !w.blamed_for_base,
        },
        Safety {
            name: MARK_IS_TRUE,
            holds: |w| !w.marked_a_good_main,
        },
        Safety {
            name: PLACE_KEPT,
            holds: |w| !w.overtaken,
        },
    ]
}

/// Terminal: nothing in flight and every change merged, in rework or parked for a person.
/// Changes may still be queued only behind a repair that a person has to decide about.
fn accepting(w: &World) -> bool {
    let waiting_for_a_person = w.marked && w.ch[REPAIR as usize] == Ch::Parked;
    let ended = |c: u8| match w.ch[c as usize] {
        Ch::Merged => w.fmain.mask & bit(c) != 0,
        Ch::Rework => w.fmain.mask & bit(c) == 0,
        Ch::Parked => true,
        Ch::Unfiled => c == REPAIR && !w.marked,
        Ch::Queued => waiting_for_a_person && c != REPAIR,
        Ch::New => false,
    };
    w.round.is_none() && w.effect.is_none() && (0..3u8).all(ended)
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
    assert!(c.states > 1000, "the model should be non-trivial");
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

/// Each safety property is violated by some kernel that leaves out one rule, so none is vacuous.
#[test]
fn inv6_every_property_is_violated_by_a_kernel_that_leaves_out_a_rule() {
    caught(Bug::SkipReverify, INV6);
    caught(Bug::EqualOnly, ONCE);
    caught(Bug::LostAnswerIsWork, REWORK_NOT_IN_MAIN);
    caught(Bug::FailureMeansMerged, MERGED_IS_IN_MAIN);
    caught(Bug::DropsOnBaseMoved, QUEUE_IS_QUEUED);
    caught(Bug::RepairQueuesBehind, REPAIR_AHEAD);
    caught(Bug::HeldHeadKeepsStep, NO_STEP_WHEN_HELD);
    caught(Bug::BlamesMovedBase, BASE_IS_NOBODYS_WORK);
    caught(Bug::MarksStaleBase, MARK_IS_TRUE);
    caught(Bug::HeldHeadGoesBack, PLACE_KEPT);
}

/// A repair that queues behind the change its own breakage holds is never merged.
#[test]
fn l21_a_repair_that_waits_its_turn_is_a_bad_terminal_state() {
    let got = explore(
        start(Bug::RepairQueuesBehind),
        successors,
        &[],
        accepting,
        BOUND,
    );
    assert!(matches!(got, Err(Failure::BadTerminal { .. })), "{got:?}");
}

/// The head of this model names files, and they name it back.
#[test]
fn the_merge_queue_model_and_the_code_it_models_name_each_other() {
    let own = include_str!("merge_queue.rs");
    for (path, text) in [
        (
            "crates/core/src/pipeline/merge.rs",
            include_str!("../crates/core/src/pipeline/merge.rs"),
        ),
        (
            "crates/core/src/pipeline/verify.rs",
            include_str!("../crates/core/src/pipeline/verify.rs"),
        ),
        (
            "crates/core/src/apply/reports.rs",
            include_str!("../crates/core/src/apply/reports.rs"),
        ),
        (
            "crates/engine/src/executor.rs",
            include_str!("../crates/engine/src/executor.rs"),
        ),
    ] {
        assert!(own.contains(path), "the model does not name {path}");
        assert!(
            text.contains("models/merge_queue.rs"),
            "{path} does not name its model"
        );
    }
}
