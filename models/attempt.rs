//! Model of the attempt lifecycle (spec 04 sections 3 and 13; spec 09 section 2.9).
//!
//! Models: `crates/core/src/apply/attempts.rs` (claim, heartbeat, report, expiry) and the
//! runner contract in `crates/core/src/state.rs`; the engine's restart in
//! `crates/engine/src/`. The code names this model in its comments.
//!
//! One step, two runners, one kernel. The lease is part of the attempt. The network may
//! lose, duplicate and reorder claim replies, heartbeats and reports. The kernel may crash
//! and restart: its durable state (step, attempts) survives, messages in flight are lost.
//! A runner may crash and forget its assignment, may finish and take a new claim (so a stale
//! claim reply can start work nobody wants), may resend its report, may report failure, and
//! a confused runner may report an attempt that is not its own. A lease may expire at any
//! time (that also covers a renewal that never came).
//!
//! Design assumptions about the code (hold the builders to them):
//! 1. A report, heartbeat or expiry changes an attempt only while it is unfinished, and a
//!    report only if it comes from the attempt's runner. Anything else is refused and
//!    changes nothing (including the step).
//! 2. Finishing an attempt and moving its step (succeeded, requeued, parked) is one `apply`.
//! 3. A requeue and a park are decided by one counter shared by lease expiry and failure
//!    reports; an attempt that is not unfinished can never requeue the step.
//! 4. Only attempts and steps are durable; nothing about messages in flight is, so a
//!    restart must not depend on any.
//!
// enforces: INV1 INV7 INV8
//!
//! Bounds: 3 attempts (so 2 requeues, then the step parks), 2 runners, 1 duplicated
//! message (at most 3 copies of one), 1 resent report, 1 misdirected report, 2 kernel
//! crashes, 1 runner crash. The test prints the number of states and transitions.

#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use testkit::explore::{Failure, Safety, explore};

const RUNNERS: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum StepState {
    Ready,
    Running,
    Succeeded,
    Parked,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Life {
    Leased,
    Running,
    Finished,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Outcome {
    Ok,
    Failed,
    Lost,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Attempt {
    runner: u8,
    life: Life,
    outcome: Option<Outcome>,
    accepted: u8,
    accepted_from: Option<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Runner {
    Idle,
    Got(u8),
    Running(u8),
    Reported(u8, bool),
}

#[derive(Clone, Copy, PartialEq, Eq, Ord, PartialOrd, Hash, Debug)]
enum Msg {
    Claim(u8, u8),
    Heartbeat(u8, u8),
    Report(u8, u8, bool),
}

/// A deliberately broken kernel: each variant is one rule of the real code left out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Bug {
    None,
    AcceptsAnyReport,
    AcceptsAnyRunner,
    HeartbeatRevives,
    ExpiryLosesStep,
    LateFailureRequeues,
    AssignsWhileUnfinished,
    AcceptDoesNotSucceedStep,
}

/// The bounds of one exploration: how many attempts and how many of each fault.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Config {
    attempts: u8,
    dups: u8,
    resends: u8,
    misreports: u8,
    failures: u8,
    kernel_crashes: u8,
    runner_crashes: u8,
    /// A runner that has reported may take another claim.
    reuse: bool,
}

/// Wide: every fault, a single requeue.
const WIDE: Config = Config {
    attempts: 2,
    dups: 1,
    resends: 1,
    misreports: 1,
    failures: 1,
    kernel_crashes: 1,
    runner_crashes: 1,
    reuse: true,
};

/// Deep: the longest requeue chain, with the faults that matter along it.
const DEEP: Config = Config {
    attempts: 3,
    dups: 1,
    resends: 0,
    misreports: 0,
    failures: 1,
    kernel_crashes: 1,
    runner_crashes: 1,
    reuse: false,
};

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct World {
    cfg: Config,
    // durable kernel state
    step: StepState,
    attempts: Vec<Attempt>,
    requeues: u8,
    // volatile
    runners: [Runner; RUNNERS as usize],
    net: BTreeMap<Msg, u8>,
    // fault budgets
    dups: u8,
    resends: u8,
    misreports: u8,
    failures: u8,
    kernel_crashes: u8,
    runner_crashes: u8,
    bug: Bug,
}

fn start(cfg: Config, bug: Bug) -> World {
    World {
        cfg,
        step: StepState::Ready,
        attempts: vec![],
        requeues: 0,
        runners: [Runner::Idle; RUNNERS as usize],
        net: BTreeMap::new(),
        dups: cfg.dups,
        resends: cfg.resends,
        misreports: cfg.misreports,
        failures: cfg.failures,
        kernel_crashes: cfg.kernel_crashes,
        runner_crashes: cfg.runner_crashes,
        bug,
    }
}

type Step = (String, World);

fn send(w: &mut World, m: Msg) {
    *w.net.entry(m).or_insert(0) += 1;
}

fn take(w: &mut World, m: Msg) {
    if let Some(n) = w.net.get_mut(&m) {
        *n -= 1;
        if *n == 0 {
            w.net.remove(&m);
        }
    }
}

/// The kernel assigns the ready step to a runner: creates the attempt and its lease.
fn assign(w: &World, out: &mut Vec<Step>) {
    let open = w.step == StepState::Ready || w.bug == Bug::AssignsWhileUnfinished;
    if !open || w.attempts.len() >= w.cfg.attempts as usize {
        return;
    }
    for r in 0..RUNNERS {
        let mut n = w.clone();
        let a = n.attempts.len() as u8;
        n.attempts.push(Attempt {
            runner: r,
            life: Life::Leased,
            outcome: None,
            accepted: 0,
            accepted_from: None,
        });
        n.step = StepState::Running;
        send(&mut n, Msg::Claim(r, a));
        out.push((format!("assign a{a} to r{r}"), n));
    }
}

/// An attempt ended without a result: the step is requeued, or parked after its bound.
fn requeue_or_park(w: &mut World) {
    if w.requeues + 1 < w.cfg.attempts {
        w.requeues += 1;
        w.step = StepState::Ready;
    } else {
        w.step = StepState::Parked;
    }
}

/// The kernel handles a heartbeat: only the owner of an unfinished attempt moves it on.
fn on_heartbeat(w: &mut World, r: u8, a: u8) {
    let revives = w.bug == Bug::HeartbeatRevives;
    if let Some(att) = w.attempts.get_mut(a as usize) {
        let live = att.life == Life::Leased || (revives && att.life == Life::Finished);
        if att.runner == r && live {
            att.life = Life::Running;
        }
    }
}

/// The kernel handles a report: applied once, from the owner, while the attempt is unfinished;
/// else refused. A success finishes the step; a failure finishes the attempt and requeues.
fn on_report(w: &mut World, r: u8, a: u8, ok: bool) {
    let (any_report, any_runner) = (
        w.bug == Bug::AcceptsAnyReport,
        w.bug == Bug::AcceptsAnyRunner,
    );
    let Some(att) = w.attempts.get_mut(a as usize) else {
        return;
    };
    let was_finished = att.life == Life::Finished;
    if (att.runner != r && !any_runner) || (was_finished && !any_report) {
        if was_finished && !ok && w.bug == Bug::LateFailureRequeues {
            requeue_or_park(w);
        }
        return;
    }
    att.life = Life::Finished;
    if ok {
        att.outcome = Some(Outcome::Ok);
        att.accepted += 1;
        att.accepted_from = Some(r);
        if w.bug != Bug::AcceptDoesNotSucceedStep {
            w.step = StepState::Succeeded;
        }
    } else {
        att.outcome = Some(Outcome::Failed);
        requeue_or_park(w);
    }
}

/// A runner takes a claim reply: only an idle runner starts the attempt.
fn on_claim(w: &mut World, r: u8, a: u8) {
    if w.runners[r as usize] == Runner::Idle {
        w.runners[r as usize] = Runner::Got(a);
    }
}

fn deliveries(w: &World, out: &mut Vec<Step>) {
    for (&m, &copies) in &w.net {
        let mut lost = w.clone();
        take(&mut lost, m);
        out.push((format!("lose {m:?}"), lost));
        let mut got = w.clone();
        take(&mut got, m);
        match m {
            Msg::Claim(r, a) => on_claim(&mut got, r, a),
            Msg::Heartbeat(r, a) => on_heartbeat(&mut got, r, a),
            Msg::Report(r, a, ok) => on_report(&mut got, r, a, ok),
        }
        out.push((format!("deliver {m:?}"), got));
        if w.dups > 0 && copies < 3 {
            let mut dup = w.clone();
            dup.dups -= 1;
            send(&mut dup, m);
            out.push((format!("duplicate {m:?}"), dup));
        }
    }
}

fn runner_steps(w: &World, out: &mut Vec<Step>) {
    for r in 0..RUNNERS {
        let i = r as usize;
        let mut next = |label: String, f: &dyn Fn(&mut World)| {
            let mut n = w.clone();
            f(&mut n);
            out.push((label, n));
        };
        match w.runners[i] {
            Runner::Got(a) => next(format!("r{r} starts a{a} and heartbeats"), &|n| {
                n.runners[i] = Runner::Running(a);
                send(n, Msg::Heartbeat(r, a));
            }),
            Runner::Running(a) => {
                for ok in [true, false] {
                    if !ok && w.failures == 0 {
                        continue;
                    }
                    next(format!("r{r} reports a{a} (ok: {ok})"), &|n| {
                        n.failures -= usize::from(!ok) as u8;
                        n.runners[i] = Runner::Reported(a, ok);
                        send(n, Msg::Report(r, a, ok));
                    });
                }
            }
            Runner::Reported(a, ok) => {
                if w.resends > 0 {
                    next(format!("r{r} resends its report of a{a}"), &|n| {
                        n.resends -= 1;
                        send(n, Msg::Report(r, a, ok));
                    });
                }
                if w.cfg.reuse {
                    next(format!("r{r} is free again"), &|n| {
                        n.runners[i] = Runner::Idle;
                    });
                }
            }
            Runner::Idle => {}
        }
        if w.runner_crashes > 0 && w.runners[i] != Runner::Idle {
            next(format!("r{r} crashes"), &|n| {
                n.runner_crashes -= 1;
                n.runners[i] = Runner::Idle;
            });
        }
    }
}

/// A lease expires: the attempt ends `runner_lost` and the step is requeued or parked.
fn expiries(w: &World, out: &mut Vec<Step>) {
    for (a, att) in w.attempts.iter().enumerate() {
        if att.life == Life::Finished {
            continue;
        }
        let mut n = w.clone();
        n.attempts[a].life = Life::Finished;
        n.attempts[a].outcome = Some(Outcome::Lost);
        if w.bug != Bug::ExpiryLosesStep {
            requeue_or_park(&mut n);
        }
        out.push((format!("lease of a{a} expires"), n));
    }
}

fn faults(w: &World, out: &mut Vec<Step>) {
    if w.kernel_crashes > 0 && !w.net.is_empty() {
        let mut n = w.clone();
        n.kernel_crashes -= 1;
        n.net.clear();
        out.push((
            "kernel crashes and restarts, messages in flight are gone".into(),
            n,
        ));
    }
    if w.misreports > 0 {
        for r in 0..RUNNERS {
            for (a, att) in w.attempts.iter().enumerate() {
                if att.runner != r {
                    let mut n = w.clone();
                    n.misreports -= 1;
                    send(&mut n, Msg::Report(r, a as u8, true));
                    out.push((format!("r{r} reports a{a}, which is not its own"), n));
                }
            }
        }
    }
}

fn successors(w: &World) -> Vec<Step> {
    let mut out = Vec::new();
    assign(w, &mut out);
    deliveries(w, &mut out);
    runner_steps(w, &mut out);
    expiries(w, &mut out);
    faults(w, &mut out);
    out
}

fn unfinished(w: &World) -> usize {
    w.attempts
        .iter()
        .filter(|a| a.life != Life::Finished)
        .count()
}

const AT_MOST_ONE: &str = "at most one accepted result per attempt";
const INV1: &str = "INV1: at most one unfinished attempt per step";
const ACCEPT_SUCCEEDS: &str = "an accepted attempt has outcome ok and the step succeeded";
const RUNNING_ONE: &str = "a running step has exactly one unfinished attempt";
const OWNER: &str = "a result is accepted only from the attempt's own runner";
const ACCOUNTED: &str = "every attempt is accounted for: one per requeue, plus the current one";

fn safety() -> [Safety<World>; 6] {
    [
        Safety {
            name: AT_MOST_ONE,
            holds: |w| w.attempts.iter().all(|a| a.accepted <= 1),
        },
        Safety {
            name: INV1,
            holds: |w| unfinished(w) <= 1,
        },
        Safety {
            name: ACCEPT_SUCCEEDS,
            holds: |w| {
                w.attempts
                    .iter()
                    .all(|a| a.accepted == 0 || a.outcome == Some(Outcome::Ok))
                    && (w.step != StepState::Succeeded)
                        == w.attempts.iter().all(|a| a.accepted == 0)
            },
        },
        Safety {
            name: RUNNING_ONE,
            holds: |w| (w.step == StepState::Running) == (unfinished(w) == 1),
        },
        Safety {
            name: OWNER,
            holds: |w| {
                w.attempts
                    .iter()
                    .all(|a| a.accepted_from.is_none_or(|r| r == a.runner))
            },
        },
        Safety {
            name: ACCOUNTED,
            holds: |w| {
                let current = usize::from(w.step != StepState::Ready);
                w.attempts.len() == w.requeues as usize + current
            },
        },
    ]
}

/// Terminal states: no attempt lost (all have an outcome) and the step succeeded, or parked
/// only after its bounded requeues.
fn accepting(w: &World) -> bool {
    let all_have_outcome = w
        .attempts
        .iter()
        .all(|a| a.life == Life::Finished && a.outcome.is_some());
    let step_ok = match w.step {
        StepState::Succeeded => true,
        StepState::Parked => w.requeues + 1 == w.cfg.attempts,
        StepState::Ready | StepState::Running => false,
    };
    all_have_outcome && step_ok
}

/// Explore with only `property` as the safety property: `bug` must violate it.
fn caught(bug: Bug, property: &'static str) {
    let only: Vec<_> = safety()
        .into_iter()
        .filter(|s| s.name == property)
        .collect();
    assert_eq!(only.len(), 1, "unknown property {property}");
    match explore(start(WIDE, bug), successors, &only, accepting, BOUND) {
        Err(Failure::Safety { name, trace }) => {
            println!("{bug:?}: {name}, in {} steps", trace.steps.len());
        }
        other => panic!("{property:?} must be violated by {bug:?}, got {other:?}"),
    }
}

const BOUND: usize = 4_000_000;

fn check(label: &str, cfg: Config) {
    let started = std::time::Instant::now();
    let got = explore(
        start(cfg, Bug::None),
        successors,
        &safety(),
        accepting,
        BOUND,
    );
    let c = got.unwrap_or_else(|f| panic!("model violated ({label}):\n{}", f.render()));
    println!(
        "attempt model, {label}: {} states, {} transitions, depth {}, {} terminal, {:?}",
        c.states,
        c.transitions,
        c.depth,
        c.terminal,
        started.elapsed()
    );
    assert!(c.states > 1000, "the model should be non-trivial");
}

#[test]
fn inv1_attempt_lifecycle_holds_under_loss_duplication_reordering_and_crashes() {
    check("wide", WIDE);
}

#[test]
fn inv8_a_long_chain_of_requeues_ends_in_success_or_a_bounded_park() {
    check("deep", DEEP);
}

#[test]
fn inv7_a_kernel_that_accepts_a_duplicate_report_is_caught() {
    caught(Bug::AcceptsAnyReport, AT_MOST_ONE);
}

/// Each safety property is violated by some kernel that leaves out one rule, so none is vacuous.
#[test]
fn inv1_every_property_is_violated_by_a_kernel_that_leaves_out_a_rule() {
    caught(Bug::HeartbeatRevives, INV1);
    caught(Bug::AssignsWhileUnfinished, INV1);
    caught(Bug::AcceptDoesNotSucceedStep, ACCEPT_SUCCEEDS);
    caught(Bug::ExpiryLosesStep, RUNNING_ONE);
    caught(Bug::AcceptsAnyRunner, OWNER);
    // A failure report that arrives late must not requeue a step that moved on.
    caught(Bug::LateFailureRequeues, ACCOUNTED);
    caught(Bug::LateFailureRequeues, RUNNING_ONE);
}
