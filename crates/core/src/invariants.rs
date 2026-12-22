//! The invariants of spec 04 section 13 that are properties of one state, each as its own
//! function named for its number. Used three ways: asserted in property tests, after every
//! step of every simulation, and in phase 8 of the production tick, where a violation is
//! one incident. 7 and 8 are properties of runs over time and are tested in `testkit`.

use crate::apply::scheduling::held_by_broken_base;
use crate::model::attempt::OutcomeClass;
use crate::model::effect::{EffectKind, EffectState};
use crate::model::run::{Step, StepSpec, StepState};
use crate::model::ticket::Ticket;
use crate::model::ticket::{TicketKind, TicketState};
use crate::model::wait::WaitSubject;
use crate::state::State;
use crate::time::{Money, Span, Time};
use crate::types::{Priority, TicketId};
use std::collections::BTreeMap;

/// One broken invariant: its number, what it is about, and a sentence a person can read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub invariant: u8,
    pub subject: String,
    pub message: String,
}

fn broke(invariant: u8, subject: impl Into<String>, message: impl Into<String>) -> Violation {
    Violation {
        invariant,
        subject: subject.into(),
        message: message.into(),
    }
}

/// Every violation in a state; empty when the state is sound.
pub fn check(state: &State) -> Vec<Violation> {
    let mut out = Vec::new();
    out.extend(inv1_one_live_attempt_per_step(state));
    out.extend(inv2_weight_within_capacity(state));
    out.extend(inv3_work_failures_change_only_on_work(state));
    out.extend(inv4_every_wait_ends(state));
    out.extend(inv5_done_has_its_result(state));
    out.extend(inv6_merges_have_a_permit(state));
    out.extend(inv9_cancelled_tickets_hold_nothing(state));
    out.extend(inv10_self_work_stays_in_its_share(state));
    out.extend(l03_nothing_running_is_stuck(state));
    out
}

/// The number the L3 liveness check reports under: it is not one of the spec's ten, which
/// are all properties of one thing, but the property the spec's stall invariant exists for.
pub(crate) const LIVENESS: u8 = 11;

/// L3, beyond the spec's ten: nothing that is running can be stuck without a recorded,
/// bounded way out. An active ticket has a run that is not over; a run that is not over has a
/// step that can still move (or its ticket waits on others, or sits in a merge queue); a
/// `leased` or `running` step has its live attempt, and a running approval its wait; and no
/// run outlives the ticket it works for.
pub(crate) fn l03_nothing_running_is_stuck(state: &State) -> Vec<Violation> {
    let mut out = Vec::new();
    for t in state.tickets().values().filter(|t| {
        t.state == TicketState::Active
            && matches!(t.kind, TicketKind::Change | TicketKind::Task { .. })
    }) {
        let run = t.run.and_then(|r| state.run(&r));
        if !run.is_some_and(|r| !r.state.is_terminal()) {
            out.push(broke(
                LIVENESS,
                format!("ticket/{}", t.id),
                "active, but it has no run that is still going",
            ));
        }
    }
    for run in state.runs().values().filter(|r| !r.state.is_terminal()) {
        let subject = format!("run/{}", run.id);
        let ticket = run.ticket.as_ref().and_then(|t| state.ticket(t));
        if ticket.is_some_and(|t| t.state != TicketState::Active) {
            out.push(broke(LIVENESS, subject, "the run outlives its ticket"));
            continue;
        }
        let steps: Vec<&Step> = run.steps.iter().filter_map(|s| state.step(s)).collect();
        for s in &steps {
            out.extend(step_without_support(state, s));
        }
        let can_move = steps.iter().any(|s| match s.state {
            StepState::Ready | StepState::Leased | StepState::Running => true,
            StepState::Pending => s.needs.iter().all(|n| {
                state.step(n).is_some_and(|d| {
                    !matches!(
                        d.state,
                        StepState::Failed | StepState::Skipped | StepState::Cancelled
                    )
                })
            }),
            StepState::Succeeded
            | StepState::Failed
            | StepState::Skipped
            | StepState::Cancelled => false,
        });
        if !can_move && !ticket.is_some_and(|t| waits_on_others(state, t)) {
            out.push(broke(
                LIVENESS,
                subject,
                "the run has no step that can still run, and its ticket waits on nothing",
            ));
        }
    }
    out.extend(merge_behind_a_broken_base(state));
    out.extend(nobody_waits_for_nothing(state));
    out
}

/// No merge step is held for ever behind a broken base: a change that may not merge now has
/// no merge step, so that the repair behind it in the queue can have one.
fn merge_behind_a_broken_base(state: &State) -> Vec<Violation> {
    state
        .steps()
        .values()
        .filter(|s| matches!(s.spec, StepSpec::Merge) && !s.state.is_terminal())
        .filter_map(|s| {
            let run = state.run(&s.run).filter(|r| !r.state.is_terminal())?;
            let ticket = run.ticket.as_ref().and_then(|t| state.ticket(t))?;
            let project = state.project(&run.project)?;
            held_by_broken_base(project, ticket).then(|| {
                broke(
                    LIVENESS,
                    format!("step/{}", s.id),
                    "a merge step that the broken base holds",
                )
            })
        })
        .collect()
}

/// A draft being worked on, or a project being read, has a run that still goes on: each one
/// ends, or waits for something that has a deadline.
fn nobody_waits_for_nothing(state: &State) -> Vec<Violation> {
    let goes_on = |run| state.run(run).is_some_and(|r| !r.state.is_terminal());
    let drafts = state
        .drafts()
        .values()
        .filter(|d| d.is_drafting() && !goes_on(&d.run))
        .map(|d| format!("draft/{}", d.id));
    let readings = state
        .onboardings()
        .values()
        .filter(|o| o.is_reading() && !goes_on(&o.run))
        .map(|o| format!("project/{}", o.project));
    drafts
        .chain(readings)
        .map(|subject| broke(LIVENESS, subject, "being worked on, but no run does it"))
        .collect()
}

/// A step the kernel says is with a runner has the attempt; one waiting for a person has the
/// wait that ends it.
fn step_without_support(state: &State, step: &Step) -> Option<Violation> {
    let subject = format!("step/{}", step.id);
    let approval = matches!(step.spec, StepSpec::Approval { .. });
    match step.state {
        StepState::Leased | StepState::Running if !approval => state
            .live_attempt_of(&step.id)
            .is_none()
            .then(|| broke(LIVENESS, subject, "with a runner, but no live attempt")),
        StepState::Running if approval => state
            .wait_for(&WaitSubject::Approval(step.id))
            .is_none()
            .then(|| {
                broke(
                    LIVENESS,
                    subject,
                    "waiting for an approval that has no wait",
                )
            }),
        StepState::Pending
        | StepState::Ready
        | StepState::Leased
        | StepState::Running
        | StepState::Succeeded
        | StepState::Failed
        | StepState::Skipped
        | StepState::Cancelled => None,
    }
}

/// The ticket is blocked on others (a question, its children: those have their own waits),
/// holds a bounded wait of its own (an incident wait),
/// queued to merge, or has its merge in flight.
fn waits_on_others(state: &State, ticket: &Ticket) -> bool {
    let queued = state
        .project(&ticket.project)
        .is_some_and(|p| p.merge_queue.contains(&ticket.id));
    let merging = state.effects().values().any(|e| {
        matches!(&e.kind, EffectKind::ForgeMerge(r) if r.ticket() == &ticket.id)
            && e.state != EffectState::Applied
    });
    let waiting = state
        .wait_for(&WaitSubject::Ticket(ticket.id.clone()))
        .is_some();
    queued || merging || waiting || state.is_blocked(ticket)
}

/// Invariant 1: A step has at most one live lease.
pub(crate) fn inv1_one_live_attempt_per_step(state: &State) -> Vec<Violation> {
    let mut live: BTreeMap<_, u32> = BTreeMap::new();
    for a in state.attempts().values().filter(|a| a.is_live()) {
        *live.entry(a.step).or_insert(0) += 1;
    }
    live.into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(step, n)| broke(1, format!("step/{step}"), format!("{n} live attempts")))
        .collect()
}

/// Invariant 2: Assigned weight on a runner never exceeds its capacity.
pub(crate) fn inv2_weight_within_capacity(state: &State) -> Vec<Violation> {
    state
        .runners()
        .values()
        .filter(|r| state.runner_load(&r.id) > r.capacity)
        .map(|r| {
            broke(
                2,
                format!("runner/{}", r.id),
                format!(
                    "load {} over capacity {}",
                    state.runner_load(&r.id),
                    r.capacity
                ),
            )
        })
        .collect()
}

/// Invariant 3: `work_failures` changes only on a `work` outcome. Every change is in the ledger: it
/// must be one more, caused by a work outcome, or a reset to zero; and a ticket's count is
/// where its last change left it.
pub(crate) fn inv3_work_failures_change_only_on_work(state: &State) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut last: BTreeMap<&TicketId, u32> = BTreeMap::new();
    for change in state.ledger() {
        let sound = match change.because {
            Some(class) => {
                class == OutcomeClass::Work && change.to == change.from.saturating_add(1)
            }
            None => change.to == 0,
        };
        if !sound {
            out.push(broke(
                3,
                format!("ticket/{}", change.ticket),
                format!(
                    "work_failures went {} to {} because of {:?}",
                    change.from, change.to, change.because
                ),
            ));
        }
        last.insert(&change.ticket, change.to);
    }
    for (id, to) in &last {
        match state.ticket(id) {
            Some(t) if t.work_failures() != *to => out.push(broke(
                3,
                format!("ticket/{id}"),
                format!(
                    "work_failures is {} but its last recorded change left {to}",
                    t.work_failures()
                ),
            )),
            Some(_) | None => {}
        }
    }
    if state.ledger_complete() {
        for t in state
            .tickets()
            .values()
            .filter(|t| t.work_failures() != 0 && !last.contains_key(&t.id))
        {
            out.push(broke(
                3,
                format!("ticket/{}", t.id),
                "work_failures is not zero but nothing recorded a change".to_string(),
            ));
        }
    }
    out
}

/// Longest a wait may run from now: a question's own deadline is the person's to set.
const WAIT_HORIZON: Span = crate::policy::MAX_WAIT;

/// Invariant 4: Every wait has a deadline and a timeout action. The type makes both impossible to omit;
/// the check is that the deadline is a real, near-enough time and the wait is about
/// something that exists.
pub(crate) fn inv4_every_wait_ends(state: &State) -> Vec<Violation> {
    use crate::model::wait::WaitSubject as S;
    let mut out = Vec::new();
    for w in state.waits().values() {
        let exists = match w.subject() {
            S::Step(id) | S::Approval(id) => state.step(id).is_some(),
            S::Ticket(id) | S::Question(id) => state.ticket(id).is_some(),
            S::Account(_) => true,
            S::Credential(subject) => state.check(subject).is_some_and(|c| c.refused),
            S::Project(id) => state.project(id).is_some(),
        };
        if !exists {
            out.push(broke(
                4,
                format!("wait/{}", w.id()),
                "waits for something that does not exist",
            ));
        }
        if w.deadline() > state.clock().plus(WAIT_HORIZON) {
            out.push(broke(
                4,
                format!("wait/{}", w.id()),
                "its deadline is further away than any wait may be",
            ));
        }
    }
    for check in state.checks().values().filter(|c| c.refused) {
        let waits = WaitSubject::Credential(check.subject.clone());
        if state.wait_for(&waits).is_none() {
            out.push(broke(
                4,
                format!("check/{:?}", check.subject),
                "a refused sign-in is held with no wait",
            ));
        }
    }
    out
}

/// Invariant 5: No ticket is `done` without a merged commit (change) or a published artifact (task).
pub(crate) fn inv5_done_has_its_result(state: &State) -> Vec<Violation> {
    state
        .tickets()
        .values()
        .filter(|t| t.state == TicketState::Done)
        .filter_map(|t| match &t.kind {
            // A split change is done by its children, all of which must be done.
            TicketKind::Change
                if t.merged_commit.is_none()
                    && (t.children.is_empty()
                        || t.children.iter().any(|c| {
                            state.ticket(c).map(|c| c.state) != Some(TicketState::Done)
                        })) =>
            {
                Some(broke(
                    5,
                    format!("ticket/{}", t.id),
                    "done with no merged commit",
                ))
            }
            TicketKind::Task { .. }
                if t.artifacts.is_empty()
                    && (t.children.is_empty()
                        || t.children.iter().any(|c| {
                            state.ticket(c).map(|c| c.state) != Some(TicketState::Done)
                        })) =>
            {
                Some(broke(
                    5,
                    format!("ticket/{}", t.id),
                    "done with no published artifact",
                ))
            }
            TicketKind::Change
            | TicketKind::Task { .. }
            | TicketKind::Question(_)
            | TicketKind::Todo => None,
        })
        .collect()
}

/// Invariant 6: No merge happens on a tree without a passing gate result and a passing verdict for its
/// patch id. A merge effect can only be built from a permit (a type); this checks the state
/// agrees: for every merge effect, each gate of the merge stage passed on that tree and a
/// passing verdict covers the patch. The gates are those of the manifest the ticket's run
/// was started with, as the permit's were: the project's may have changed since.
pub(crate) fn inv6_merges_have_a_permit(state: &State) -> Vec<Violation> {
    let mut out = Vec::new();
    // A run without a ticket (drafting, setting up, a project pipeline) never merges.
    for run in state.runs().values().filter(|r| r.ticket.is_none()) {
        let merges = run
            .steps
            .iter()
            .filter_map(|s| state.step(s))
            .any(|s| matches!(s.spec, StepSpec::Merge));
        if merges {
            out.push(broke(
                6,
                format!("run/{}", run.id),
                "a run without a ticket holds a merge",
            ));
        }
    }
    for effect in state.effects().values() {
        let EffectKind::ForgeMerge(request) = &effect.kind else {
            continue;
        };
        // A merge whose result was applied is history: its evidence ages out under the
        // retention (`Command::Prune`). It had its permit when it was made.
        if effect.state == crate::model::effect::EffectState::Applied {
            continue;
        }
        let run = state
            .runs()
            .values()
            .rfind(|r| r.ticket.as_ref() == Some(request.ticket()));
        let gates = run
            .map(|r| &r.manifest)
            .or_else(|| state.project(request.project()).map(|p| &p.manifest))
            .map(|m| m.stage_gates(crate::types::GateStage::Merge))
            .unwrap_or_default();
        for gate in gates {
            let passed = state
                .gate_results()
                .iter()
                .any(|r| &r.key.tree == request.tree() && r.key.gate == gate.id && r.pass);
            if !passed {
                out.push(broke(
                    6,
                    format!("effect/{}", effect.id),
                    format!(
                        "merge of {} without a passing {} on its tree",
                        request.ticket(),
                        gate.id
                    ),
                ));
            }
        }
        let verdict = state.verdicts().iter().any(|v| {
            &v.ticket == request.ticket()
                && &v.tree == request.tree()
                && v.carries_to(request.patch_id())
                && v.pass
        });
        if !verdict {
            out.push(broke(
                6,
                format!("effect/{}", effect.id),
                format!("merge of {} without a passing verdict", request.ticket()),
            ));
        }
    }
    out
}

/// Invariant 9: A cancelled ticket has no running attempt and no open change request after the grace
/// ticks (the change request is closed by a queued effect).
pub(crate) fn inv9_cancelled_tickets_hold_nothing(state: &State) -> Vec<Violation> {
    let grace = u64::from(state.policy().cancel_grace_ticks);
    let mut out = Vec::new();
    for (ticket, at) in &state.meta().cancelled_at {
        if state.tick_number().saturating_sub(*at) <= grace {
            continue;
        }
        if state
            .attempts()
            .values()
            .any(|a| a.is_live() && a.ticket.as_ref() == Some(ticket))
        {
            out.push(broke(
                9,
                format!("ticket/{ticket}"),
                "cancelled, but an attempt still runs",
            ));
        }
        let closed = state.effects().values().any(
            |e| matches!(&e.kind, EffectKind::ForgeCloseChange { ticket: t, .. } if t == ticket),
        );
        if state.change(ticket).is_some() && !closed {
            out.push(broke(
                9,
                format!("ticket/{ticket}"),
                "cancelled, but its change request was never asked to close",
            ));
        }
    }
    out
}

/// Invariant 10: Agent spend on the kernel project never exceeds the configured share by more than one
/// in-flight attempt: the spend of attempts that were not p0 and not in a sprint, less the
/// largest single attempt, is within the cap.
pub(crate) fn inv10_self_work_stays_in_its_share(state: &State) -> Vec<Violation> {
    let b = &state.policy().budget;
    let now = state.clock();
    if b.self_work_sprint_until.is_some_and(|t| t > now) {
        return Vec::new();
    }
    let from = now.minus(b.window);
    let sprint_end = b.self_work_sprint_until.unwrap_or(Time::EPOCH);
    let rows: Vec<Money> = state
        .spend()
        .iter()
        .filter(|r| r.account.is_some() && r.at > from && r.at <= now && r.at >= sprint_end)
        .filter(|r| state.project(&r.project).is_some_and(|p| p.kernel_project))
        .filter(|r| {
            !r.ticket
                .as_ref()
                .and_then(|t| state.ticket(t))
                .is_some_and(|t| t.priority == Priority::P0)
        })
        .map(|r| r.cost)
        .collect();
    let spent = rows.iter().fold(Money::ZERO, |sum, c| sum.plus(*c));
    let largest = rows.iter().fold(Money::ZERO, |max, c| max.max(*c));
    let cap = crate::apply::budget::self_work_cap(state, now);
    if spent.minus(largest) > cap {
        return vec![broke(
            10,
            "project/kernel",
            format!("kernel agent spend {spent} is over its cap {cap} by more than one attempt"),
        )];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::model::attempt::{Attempt, NewAttempt, Outcome, WorkDetail};
    use crate::model::effect::{EffectKind, MergeRequest};
    use crate::model::gate::{MergePermit, Verdict};
    use crate::model::run::StepState;
    use crate::model::wait::{OnTimeout, WaitSubject};
    use crate::output::ReviewOutput;
    use crate::sim::World;
    use crate::types::{CommitSha, PatchId, StepId, TreeHash};

    /// The numbers of the spec's ten invariants that are broken (the liveness check is
    /// tested on its own, below).
    fn numbers(state: &State) -> Vec<u8> {
        check(state)
            .iter()
            .map(|v| v.invariant)
            .filter(|n| *n != LIVENESS)
            .collect()
    }

    fn liveness(state: &State) -> Vec<String> {
        l03_nothing_running_is_stuck(state)
            .into_iter()
            .map(|v| v.message)
            .collect()
    }

    /// A world with one ticket whose first attempt is leased.
    fn leased() -> (
        World,
        crate::command::Assignment,
        crate::types::RunnerId,
        TicketId,
    ) {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        let r = w.runner("r1", 8);
        let t = w.ticket(&p, "x");
        w.tick();
        let a = w.claim(&r).remove(0);
        (w, a, r, t)
    }

    #[test]
    fn a_sound_state_has_no_violation() {
        let (w, ..) = leased();
        assert!(check(&w.state).is_empty());
    }

    #[test]
    fn inv1_finds_two_live_attempts_on_one_step() {
        let (mut w, a, r, t) = leased();
        let id = w.state.meta_mut().counters.take_attempt();
        let project = w.state.ticket(&t).unwrap().project.clone();
        let twin = Attempt::lease(NewAttempt {
            id,
            step: a.step,
            run: a.run,
            ticket: Some(t),
            project,
            runner: r,
            account: None,
            profile: None,
            role: None,
            brief: String::new(),
            kernel_version: "test".into(),
            now: w.now,
            lease_ttl: Span::from_secs(60),
            hard_timeout: Span::from_hours(1),
            no_progress_timeout: Span::from_minutes(10),
        });
        w.state.put_attempt(id, twin);
        assert!(numbers(&w.state).contains(&1));
    }

    #[test]
    fn inv2_finds_a_runner_over_its_capacity() {
        let (mut w, _, r, _) = leased();
        w.state.runner_mut(&r).unwrap().capacity = 1;
        assert_eq!(numbers(&w.state), vec![2]);
    }

    #[test]
    fn inv3_finds_a_count_that_moved_without_a_work_outcome() {
        let (mut w, _, _, t) = leased();
        // The only way to count is `State::count_outcome`; going around it leaves no ledger entry.
        w.state
            .ticket_mut(&t)
            .unwrap()
            .record_outcome(&Outcome::Work(WorkDetail::GateFailed));
        assert_eq!(numbers(&w.state), vec![3]);
    }

    #[test]
    fn inv3_accepts_every_counted_work_failure_and_a_reset() {
        let (mut w, _, _, t) = leased();
        w.state
            .count_outcome(&t, &Outcome::Work(WorkDetail::GateFailed));
        w.state.count_outcome(
            &t,
            &Outcome::Environment(crate::model::attempt::EnvDetail::Flaky),
        );
        w.state.count_outcome(&t, &Outcome::Ok);
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
        w.state.reset_failures(&t);
        assert!(check(&w.state).is_empty());
        assert_eq!(w.state.ledger().len(), 2);
    }

    #[test]
    fn inv4_finds_a_wait_about_nothing_or_too_far_away() {
        let (mut w, ..) = leased();
        w.state.add_wait(
            WaitSubject::Step(StepId::new(999)),
            "gone",
            w.now,
            OnTimeout::Requeue,
        );
        w.state.add_wait(
            WaitSubject::Account(crate::types::AccountId::scripted()),
            "forever",
            w.now.plus(Span::from_days(4000)),
            OnTimeout::Park,
        );
        assert_eq!(numbers(&w.state), vec![4, 4]);
    }

    #[test]
    fn inv5_finds_a_done_change_with_no_commit_and_a_done_task_with_no_artifact() {
        let (mut w, _, _, t) = leased();
        let project = w.state.ticket(&t).unwrap().project.clone();
        let task = w.task(&project, "t", "out");
        w.state.ticket_mut(&t).unwrap().state = TicketState::Done;
        assert_eq!(numbers(&w.state), vec![5]);
        w.state.ticket_mut(&task).unwrap().state = TicketState::Done;
        assert_eq!(numbers(&w.state), vec![5, 5]);
    }

    #[test]
    fn inv6_finds_a_merge_effect_with_no_passing_verdict() {
        let (mut w, _, _, t) = leased();
        let tree = TreeHash::parse(&crate::sim::hex(1)).unwrap();
        let patch = PatchId::parse(&crate::sim::hex(2)).unwrap();
        let verdict = Verdict::from_review(
            t.clone(),
            tree.clone(),
            patch.clone(),
            &ReviewOutput {
                findings: Vec::new(),
            },
            None,
            w.now,
        );
        let permit = MergePermit::grant(&tree, &patch, &[], &[], &verdict).unwrap();
        let project = w.state.ticket(&t).unwrap().project.clone();
        let request = MergeRequest::new(
            permit,
            project,
            t,
            CommitSha::parse(&crate::sim::hex(3)).unwrap(),
            CommitSha::parse(&crate::sim::hex(4)).unwrap(),
        );
        w.state.queue_effect(EffectKind::ForgeMerge(request), w.now);
        assert_eq!(
            numbers(&w.state),
            vec![6],
            "the permit was spent but the state holds no verdict for it"
        );
        w.state.put_verdict(verdict);
        assert!(check(&w.state).is_empty());
    }

    #[test]
    fn inv9_finds_a_cancelled_ticket_that_still_runs_after_the_grace_ticks() {
        let (mut w, a, r, t) = leased();
        crate::apply::apply(
            &mut w.state,
            Command::CancelTicket { ticket: t.clone() },
            w.now,
        );
        assert!(check(&w.state).is_empty());
        // A runner is (wrongly) still given a live attempt for the cancelled ticket.
        let id = w.state.meta_mut().counters.take_attempt();
        let project = w.state.ticket(&t).unwrap().project.clone();
        let stray = Attempt::lease(NewAttempt {
            id,
            step: a.step,
            run: a.run,
            ticket: Some(t),
            project,
            runner: r,
            account: None,
            profile: None,
            role: None,
            brief: String::new(),
            kernel_version: "test".into(),
            now: w.now,
            lease_ttl: Span::from_secs(60),
            hard_timeout: Span::from_hours(1),
            no_progress_timeout: Span::from_minutes(10),
        });
        w.state.put_attempt(id, stray);
        for _ in 0..3 {
            w.now = w.now.plus(Span::from_secs(5));
            crate::apply::apply(&mut w.state, Command::Tick, w.now);
        }
        assert!(numbers(&w.state).contains(&9));
    }

    #[test]
    fn inv10_finds_kernel_spend_over_its_cap_by_more_than_one_attempt() {
        use crate::model::account::SpendRow;
        use crate::model::attempt::OutcomeClass;
        let mut w = World::new();
        let k = w.project("factory", "FAC", true);
        let t = w.ticket(&k, "k");
        let row = |n: u64, cost: i64| SpendRow {
            attempt: crate::types::AttemptId::new(n),
            ticket: Some(t.clone()),
            project: k.clone(),
            step_kind: "implement".into(),
            profile: None,
            account: Some(crate::types::AccountId::scripted()),
            brief: String::new(),
            cost: Money::from_units(cost),
            tokens_in: 0,
            cost_known: true,
            tokens_out: 0,
            outcome: OutcomeClass::Ok,
            at: w.now,
        };
        // The cap is 20% of the $100 floor: $20. Spend of 20 + 15 is within one attempt of it.
        w.state.push_spend(row(1, 20));
        w.state.push_spend(row(2, 15));
        assert!(check(&w.state).is_empty());
        w.state.push_spend(row(3, 15));
        assert_eq!(numbers(&w.state), vec![10]);
    }

    #[test]
    fn l03_a_merge_step_behind_a_broken_base_is_found() {
        let mut w = World::new();
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 8);
        let t = w.ticket(&p, "x");
        w.play_until(&r, "merge");
        assert!(liveness(&w.state).is_empty());
        let fix = w.ticket(&p, "the repair");
        assert_ne!(fix, t);
        w.state.project_mut(&p).unwrap().base_broken = Some(fix);
        assert_eq!(
            liveness(&w.state),
            vec!["a merge step that the broken base holds".to_string()]
        );
    }

    #[test]
    fn l03_a_sound_world_is_never_stuck() {
        let (w, ..) = leased();
        assert!(liveness(&w.state).is_empty());
    }

    #[test]
    fn l03_an_active_ticket_with_no_run_is_stuck() {
        let (mut w, _, _, t) = leased();
        w.state.ticket_mut(&t).unwrap().run = None;
        assert!(
            liveness(&w.state)
                .iter()
                .any(|m| m.contains("no run that is still going"))
        );
    }

    #[test]
    fn l03_a_step_with_a_runner_and_no_attempt_is_stuck() {
        let (mut w, a, _, _) = leased();
        w.state.attempt_mut(&a.attempt).unwrap().state =
            crate::model::attempt::AttemptState::Finished(crate::model::attempt::Finished {
                at: w.now,
                outcome: crate::model::attempt::Outcome::Ok,
            });
        assert!(
            liveness(&w.state)
                .iter()
                .any(|m| m.contains("no live attempt"))
        );
    }

    #[test]
    fn l03_a_run_whose_steps_are_all_over_with_a_waiting_ticket_is_stuck_unless_it_waits() {
        let (mut w, a, _, t) = leased();
        let step = a.step;
        w.state.attempt_mut(&a.attempt).unwrap().cancel = true;
        w.state.step_mut(&step).unwrap().state = StepState::Failed;
        w.state.attempt_mut(&a.attempt).unwrap().state =
            crate::model::attempt::AttemptState::Finished(crate::model::attempt::Finished {
                at: w.now,
                outcome: crate::model::attempt::Outcome::Ok,
            });
        assert!(
            liveness(&w.state)
                .iter()
                .any(|m| m.contains("no step that can still run"))
        );
        // A bounded wait of the ticket's own is a recorded way out.
        w.state.add_wait(
            WaitSubject::Ticket(t),
            "waiting for a person",
            w.now.plus(Span::from_hours(1)),
            OnTimeout::Park,
        );
        assert!(liveness(&w.state).is_empty());
    }

    #[test]
    fn l03_a_run_outliving_its_parked_ticket_is_found() {
        let (mut w, _, _, t) = leased();
        w.state.ticket_mut(&t).unwrap().state = TicketState::Parked;
        assert!(
            liveness(&w.state)
                .iter()
                .any(|m| m.contains("outlives its ticket"))
        );
    }

    #[test]
    fn inv6_and_l03_see_a_broken_run_without_a_ticket() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        let reply = w.send(Command::CreateDraft {
            project: p.clone(),
            text: "show the total".to_string(),
        });
        let crate::command::Reply::Drafted(id) = reply else {
            panic!("expected a draft, got {reply:?}");
        };
        w.send(Command::StartOnboard { project: p });
        assert!(numbers(&w.state).is_empty() && liveness(&w.state).is_empty());

        let run = w.state.draft(&id).map(|d| d.run).unwrap();
        let mut merging = w.state.clone();
        let step = merging.run(&run).unwrap().steps[0];
        merging.step_mut(&step).unwrap().spec = crate::model::run::StepSpec::Merge;
        assert_eq!(numbers(&merging), vec![6]);

        for run in w.state.runs().keys().copied().collect::<Vec<_>>() {
            w.state.run_mut(&run).unwrap().state = crate::model::run::RunState::Failed;
        }
        let nobody = liveness(&w.state);
        let said = nobody.iter().filter(|m| m.contains("no run does it"));
        assert_eq!(said.count(), 2, "{nobody:?}");
    }
}
