//! `verify` and the candidate's gate stage: what the kernel does with the raw facts a runner
//! reports (spec 04 sections 2 and 4; L15, L17, L18). The runner follows `VerifyPlan` and
//! reports what it saw; `classify` sorts it here, in one place, for `verify` and for the
//! merge candidate alike.
//!
//! Modelled, for the merge queue, in `models/merge_queue.rs` (ADR 0004).

use super::{Facts, append, current_profile, escalate, review, succeed_step};
use crate::apply::reports::base_is_main;
use crate::apply::tickets::{Created, create_ticket};
use crate::command::{CriterionResult, MergeReport, NewTicket, Report};
use crate::model::attempt::{EnvDetail, WorkDetail};
use crate::model::event::{Actor, EventKind};
use crate::model::gate::{GateKey, GateResult, Verdict};
use crate::model::run::{Step, StepSpec};
use crate::model::ticket::Ticket;
use crate::output::{Criterion, Finding, FindingKind};
use crate::state::State;
use crate::time::Time;
use crate::types::{
    AttemptId, CommitSha, Fingerprint, GateId, Priority, ProjectId, RunId, StepId, TestName,
    TicketId, TreeHash,
};
use crate::verify_plan::{GateFacts, VerifyClass, VerifyFacts, classify};
use serde_json::json;

/// How many times a ticket for one broken base or flaky test is filed again before the
/// kernel gives up.
const REFILE_ROUNDS: u32 = 50;
/// How often a fixed flaky test must pass in a row.
const FLAKE_PASSES: u32 = 20;

/// The tree the facts are about: the head for `verify`, the candidate for the merge stage.
fn tree_of(state: &State, step: &Step, ticket: &TicketId, facts: &Facts) -> Option<TreeHash> {
    match (&step.spec, &facts.report) {
        (StepSpec::Merge, Some(Report::MergeCandidate(MergeReport::Candidate { tree, .. }))) => {
            Some(tree.clone())
        }
        (StepSpec::Merge, _) => None,
        (
            StepSpec::Gates { .. }
            | StepSpec::Agent { .. }
            | StepSpec::Review
            | StepSpec::Command { .. }
            | StepSpec::Approval { .. }
            | StepSpec::Publish { .. }
            | StepSpec::Probe { .. },
            _,
        ) => state.change(ticket).map(|c| c.tree.clone()),
    }
}

/// The result to store for the head: a pass, or a failure that stood on a second run. A gate
/// that failed once and passed again is flaky and says nothing about the tree.
fn head_result(gate: &GateFacts) -> Option<(bool, Vec<TestName>)> {
    if gate.first.pass {
        return Some((true, Vec::new()));
    }
    match &gate.rerun {
        Some(rerun) if rerun.pass => None,
        Some(_) | None => Some((false, gate.first.failing_tests.clone())),
    }
}

/// The commit the base runs of a step were on: the candidate's base, or the one the change
/// is built on.
fn base_of(
    state: &State,
    step: &Step,
    ticket: &TicketId,
    report: Option<&Report>,
) -> Option<CommitSha> {
    match report {
        Some(Report::MergeCandidate(MergeReport::Candidate { base, .. })) => Some(base.clone()),
        Some(_) | None => match step.spec {
            StepSpec::Merge | StepSpec::Probe { .. } => None,
            StepSpec::Gates { .. }
            | StepSpec::Agent { .. }
            | StepSpec::Review
            | StepSpec::Command { .. }
            | StepSpec::Approval { .. }
            | StepSpec::Publish { .. } => state.change(ticket).map(|c| c.base.clone()),
        },
    }
}

/// Stores every gate result the facts hold, keyed by (tree, gate, config) so the same tree
/// is never checked twice (L17). A base run is stored only when its base is still main, the
/// one base whose tree the kernel knows.
pub(super) fn record_results(
    state: &mut State,
    run_id: &RunId,
    tree: &TreeHash,
    base: Option<&CommitSha>,
    facts: &VerifyFacts,
    attempt: Option<AttemptId>,
    now: Time,
) {
    let Some(run) = state.run(run_id) else {
        return;
    };
    let manifest = run.manifest.clone();
    let base_tree = state
        .project(&run.project)
        .and_then(|p| p.main_tree.clone())
        .filter(|_| base_is_main(state, run_id, base));
    for gate in &facts.gates {
        let Some(config) = manifest.config_hash(&gate.gate) else {
            continue;
        };
        let mut store = |tree: &TreeHash, excused: bool, pass: bool, failing: Vec<TestName>| {
            state.put_gate_result(GateResult {
                key: GateKey {
                    tree: tree.clone(),
                    gate: gate.gate.clone(),
                    config: config.clone(),
                },
                pass,
                failing_tests: failing,
                at: now,
                attempt,
                excused,
            });
        };
        if let Some((pass, failing)) = head_result(gate) {
            store(tree, gate.excused, pass, failing);
        }
        if let (Some(base), Some(base_tree)) = (&gate.base, &base_tree)
            && !base.reused
        {
            store(base_tree, false, base.pass, base.failing_tests.clone());
        }
        state.emit(
            &format!("run/{run_id}"),
            EventKind::VerifyGateResult,
            json!({ "gate": gate.gate.as_str(), "pass": gate.first.pass }),
            Actor::Kernel,
            now,
        );
    }
}

fn criteria_results(facts: &VerifyFacts) -> Vec<CriterionResult> {
    facts
        .criteria
        .iter()
        .map(|c| {
            let on_head = c.on_head.as_ref();
            let base_passes = c.on_base.as_ref().is_some_and(|b| b.pass);
            CriterionResult {
                index: c.index,
                passed: on_head.is_some_and(|h| h.pass) && !base_passes,
                detail: on_head.map(|h| h.detail.clone()).unwrap_or_default(),
            }
        })
        .collect()
}

/// `verify` passed: review is dispatched, but only now, on a tree that passed (L15). A head
/// whose patch already has a passing verdict (only the base moved) carries it instead (L17).
pub(super) fn passed(state: &mut State, step: &Step, ticket: &TicketId, facts: &Facts, now: Time) {
    succeed_step(state, &step.id);
    if let (Some(vf), Some(tree)) = (facts.verification(), tree_of(state, step, ticket, facts)) {
        let base = base_of(state, step, ticket, facts.report.as_ref());
        record_results(
            state,
            &step.run,
            &tree,
            base.as_ref(),
            vf,
            facts.attempt,
            now,
        );
        if let Some(t) = state.ticket_mut(ticket) {
            t.criteria_results = criteria_results(vf);
        }
    }
    if let Some(change) = state.change_mut(ticket) {
        change.verified = true;
        change.behind = false;
    }
    if carry_verdict(state, ticket) {
        review::after_review(state, &step.run, ticket, step.id, now);
        return;
    }
    let profile = current_profile(state, ticket);
    append(
        state,
        &step.run,
        StepSpec::Review,
        profile,
        vec![step.id],
        now,
    );
}

/// A passing verdict for the head's patch id covers the head's tree too.
fn carry_verdict(state: &mut State, ticket: &TicketId) -> bool {
    let Some(change) = state.change(ticket) else {
        return false;
    };
    let (tree, patch) = (change.tree.clone(), change.patch_id.clone());
    let found = state
        .verdicts()
        .iter()
        .find(|v| v.pass && &v.ticket == ticket && v.carries_to(&patch))
        .cloned();
    match found {
        Some(v) => {
            state.put_verdict(Verdict { tree, ..v });
            true
        }
        None => false,
    }
}

fn finding_of(detail: WorkDetail, reason: String) -> Finding {
    let kind = match detail {
        WorkDetail::CriteriaUnmet => FindingKind::CriterionUnmet,
        WorkDetail::GateFailed
        | WorkDetail::ReviewFailed
        | WorkDetail::NoResult
        | WorkDetail::AgentFailed => FindingKind::Defect,
    };
    Finding {
        kind,
        blocking: true,
        file: None,
        line: None,
        claim: reason.clone(),
        evidence: reason,
        class: None,
    }
}

/// A failure that is the change's own: the reasons go to the rework (L18). At the merge
/// candidate it is sorted the same way, and the ticket returns to rework (R15).
pub(super) fn failed(state: &mut State, step: &Step, ticket: &TicketId, facts: &Facts, now: Time) {
    if let (Some(vf), Some(tree)) = (facts.verification(), tree_of(state, step, ticket, facts)) {
        let base = base_of(state, step, ticket, facts.report.as_ref());
        record_results(
            state,
            &step.run,
            &tree,
            base.as_ref(),
            vf,
            facts.attempt,
            now,
        );
    }
    let findings = match facts.verification().map(classify) {
        Some(VerifyClass::Work { detail, findings }) => findings
            .into_iter()
            .map(|reason| finding_of(detail, reason))
            .collect(),
        Some(VerifyClass::Pass | VerifyClass::Flaky { .. } | VerifyClass::BaseBroken { .. })
        | None => Vec::new(),
    };
    escalate::work_failed(
        state,
        step,
        ticket,
        Some(findings),
        escalate::Redo::Implement,
        now,
    );
}

/// An environment outcome of a verification: the facts are stored (a pass or a base run is
/// still true), a flaky gate adds sightings, a broken base is marked and filed once.
pub(super) fn sort_environment(
    state: &mut State,
    step_id: &StepId,
    detail: EnvDetail,
    facts: &Facts,
    now: Time,
) {
    let Some(vf) = facts.verification() else {
        return;
    };
    let Some(step) = state.step(step_id).cloned() else {
        return;
    };
    let Some(run) = state.run(&step.run).cloned() else {
        return;
    };
    let Some(ticket) = run.ticket.clone() else {
        return;
    };
    if let Some(tree) = tree_of(state, &step, &ticket, facts) {
        let base = base_of(state, &step, &ticket, facts.report.as_ref());
        record_results(
            state,
            &step.run,
            &tree,
            base.as_ref(),
            vf,
            facts.attempt,
            now,
        );
    }
    let class = classify(vf);
    if detail == EnvDetail::BaseMoved
        && matches!(step.spec, StepSpec::Gates { .. })
        && let Some(change) = state.change_mut(&ticket)
    {
        change.behind = true;
    }
    if let (EnvDetail::Flaky, VerifyClass::Flaky { gate, tests }) = (detail, &class) {
        flaky(state, &run.project, gate, tests, vf, now);
    }
    if let (EnvDetail::BaseBroken, VerifyClass::BaseBroken { gate, tests }) = (detail, &class) {
        base_broken(state, &run.project, gate, tests, now);
    }
}

/// A sighting for each test that exists on the base; a ticket once per test at the
/// threshold; quarantine when the manifest allows it (spec 04 section 4).
fn flaky(
    state: &mut State,
    project: &ProjectId,
    gate: &GateId,
    tests: &[TestName],
    facts: &VerifyFacts,
    now: Time,
) {
    let changed = facts
        .diff
        .as_ref()
        .map(|d| d.changed_tests.clone())
        .unwrap_or_default();
    let (window, threshold) = (state.policy().flake_window, state.policy().flake_sightings);
    let quarantine = state
        .project(project)
        .is_some_and(|p| p.manifest.verify.quarantine_flaky);
    for test in tests.iter().filter(|t| !changed.contains(t)) {
        let file = {
            let entry = state.flake_entry(project, test);
            entry.sightings.push(now);
            entry.should_file(now, window, threshold)
        };
        state.emit(
            &format!("project/{project}"),
            EventKind::FlakeSighting,
            json!({ "test": test.as_str() }),
            Actor::Kernel,
            now,
        );
        if !file {
            continue;
        }
        let criterion = Criterion::Command {
            run: repeated(&gate_command(state, project, gate)),
            says: format!("the test {test} passes {FLAKE_PASSES} times in a row"),
        };
        let make = |title: String| {
            let mut new = NewTicket::change(project.clone(), &title, vec![criterion.clone()]);
            new.body =
                format!("{test} failed and then passed {threshold} times within the window.");
            new
        };
        let id = filed_open(state, &format!("Fix the flaky test {test}"), make, now);
        let entry = state.flake_entry(project, test);
        entry.ticket = id;
        entry.quarantined = quarantine;
        state.emit(
            &format!("project/{project}"),
            EventKind::FlakeTicketFiled,
            json!({ "test": test.as_str(), "quarantined": quarantine }),
            Actor::Kernel,
            now,
        );
    }
}

fn gate_command(state: &State, project: &ProjectId, gate: &GateId) -> String {
    state
        .project(project)
        .and_then(|p| p.manifest.gate(gate))
        .map(|g| g.run.clone())
        .unwrap_or_default()
}

/// The shell command that passes only when `command` passes every time of `FLAKE_PASSES`.
fn repeated(command: &str) -> String {
    // On lines of its own: a comment at the end of the command must not take the bracket.
    format!("i=0; while [ $i -lt {FLAKE_PASSES} ]; do (\n{command}\n) || exit 1; i=$((i+1)); done")
}

/// Files a ticket that can still be worked on. An earlier one of the same title that is
/// closed (done, or cancelled) did not hold: it is filed again under a new title, as often
/// as it takes. `None` when no open one can be had.
fn filed_open(
    state: &mut State,
    title: &str,
    make: impl Fn(String) -> NewTicket,
    now: Time,
) -> Option<TicketId> {
    let closed = |state: &State, id: &Option<TicketId>| {
        id.as_ref()
            .and_then(|i| state.ticket(i))
            .is_some_and(|t: &Ticket| t.state.is_closed())
    };
    let mut id = filed(state, make(title.to_string()), now);
    let mut round = 1_u32;
    while closed(state, &id) && round < REFILE_ROUNDS {
        round += 1;
        id = filed(state, make(format!("{title} (again {round})")), now);
    }
    let unusable = closed(state, &id);
    id.filter(|_| !unusable)
}

/// Files a ticket, or finds the one that already is: its id either way.
pub(super) fn filed(state: &mut State, new: NewTicket, now: Time) -> Option<TicketId> {
    match create_ticket(state, new, now) {
        Ok(Created::New(id) | Created::Duplicate(id)) => Some(id),
        Err(_) => None,
    }
}

/// The base fails the gate too: the project is marked, change work stops except the fix, and
/// one p0 repair ticket exists per fingerprint (spec 04 section 4).
fn base_broken(
    state: &mut State,
    project: &ProjectId,
    gate: &GateId,
    tests: &[TestName],
    now: Time,
) {
    let mut names: Vec<&str> = tests.iter().map(TestName::as_str).collect();
    names.sort_unstable();
    let fingerprint = Fingerprint::of(format!("{gate}|{}", names.join("|")).as_bytes());
    let short = fingerprint
        .as_str()
        .get(..8)
        .unwrap_or_default()
        .to_string();
    let command = gate_command(state, project, gate);
    let make = |title: String| {
        let criterion = Criterion::Command {
            run: command.clone(),
            says: format!("the {gate} gate passes on main"),
        };
        let mut new = NewTicket::change(project.clone(), &title, vec![criterion]);
        new.priority = Priority::P0;
        new.repair = true;
        new.body = format!(
            "The {gate} gate fails on main itself. Failing: {}",
            names.join(", ")
        );
        new
    };
    let title = format!("Fix the broken base: {gate} fails on main [{short}]");
    // The project is never marked broken for a ticket that can no longer close.
    let Some(id) = filed_open(state, &title, make, now) else {
        return;
    };
    if state
        .project(project)
        .is_some_and(|p| p.base_broken.is_none())
    {
        if let Some(p) = state.project_mut(project) {
            p.base_broken = Some(id.clone());
        }
        state.emit(
            &format!("project/{project}"),
            EventKind::ProjectBaseBroken,
            json!({ "fix": id.to_string() }),
            Actor::Kernel,
            now,
        );
    }
    state.open_incident(
        crate::model::infra::IncidentKind::BaseBroken,
        &format!("base-broken:{project}:{short}"),
        &format!("the {gate} gate fails on the base of {project}"),
        vec![format!("project/{project}"), format!("ticket/{id}")],
        now,
    );
    state.emit(
        &format!("project/{project}"),
        EventKind::VerifyBaseBroken,
        json!({ "gate": gate.as_str() }),
        Actor::Kernel,
        now,
    );
}
