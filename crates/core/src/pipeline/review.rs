//! `review`: the reviewer reports findings, the kernel computes the verdict and stores it
//! against the head's tree and patch id (spec 04 section 7; L17). A blocking finding
//! without evidence has already been counted as a note by `Finding::blocks`. The finding
//! registry lives here too: the second sighting of a class within 30 days files one
//! "Add a check for <class>" ticket.

use super::verify::filed;
use super::{Facts, append, current_profile, escalate, merge, succeed_step};
use crate::command::{NewTicket, Report};
use crate::model::event::{Actor, EventKind};
use crate::model::gate::Verdict;
use crate::model::registry::{EvalCase, EvalOutcome, FindingClass, finding_class};
use crate::model::run::{Step, StepSpec};
use crate::output::{AgentOutput, Criterion, Finding, ReviewOutput};
use crate::policy::MergeMode;
use crate::state::State;
use crate::time::Time;
use crate::types::{Priority, ProjectId, RunId, StepId, TicketId, TreeHash};
use serde_json::json;
use std::collections::BTreeSet;

/// The review a finished reviewer step carries.
fn review_of(facts: &Facts) -> Option<&ReviewOutput> {
    match &facts.report {
        Some(Report::Agent(agent)) => match &agent.result {
            Some(AgentOutput::Review(review)) => Some(review),
            Some(_) | None => None,
        },
        Some(_) | None => None,
    }
}

/// Computes the verdict from the findings alone and stores it against the head. Returns the
/// blocking findings.
fn store_verdict(
    state: &mut State,
    ticket: &TicketId,
    review: &ReviewOutput,
    facts: &Facts,
    now: Time,
) -> Vec<Finding> {
    let Some(change) = state.change(ticket) else {
        return Vec::new();
    };
    let verdict = Verdict::from_review(
        change.tree.clone(),
        change.patch_id.clone(),
        review,
        facts.attempt,
        now,
    );
    let blocking = verdict.blocking.clone();
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::ReviewVerdict,
        json!({ "pass": verdict.pass, "blocking": blocking.len() }),
        Actor::Kernel,
        now,
    );
    if verdict.downgraded > 0 {
        state.emit(
            &format!("ticket/{ticket}"),
            EventKind::ReviewFindingDowngraded,
            json!({ "count": verdict.downgraded }),
            Actor::Kernel,
            now,
        );
    }
    state.put_verdict(verdict);
    blocking
}

/// A passing verdict: a change that failed review before is kept as an evaluation case, and
/// the change goes to the merge queue (after an approval when the policy asks for one).
pub(super) fn passed(state: &mut State, step: &Step, ticket: &TicketId, facts: &Facts, now: Time) {
    succeed_step(state, &step.id);
    if let Some(review) = review_of(facts) {
        store_verdict(state, ticket, review, facts, now);
    }
    keep_eval_case(state, ticket, now);
    after_review(state, &step.run, ticket, step.id, now);
}

/// A task's reviewer found nothing blocking: the files it read are published.
pub(super) fn task_passed(state: &mut State, step: &Step, ticket: &TicketId, now: Time) {
    succeed_step(state, &step.id);
    let outputs = state
        .run_artifacts(&step.run)
        .iter()
        .map(|a| a.name.clone())
        .collect();
    let profile = current_profile(state, ticket);
    append(
        state,
        &step.run,
        StepSpec::Publish { outputs },
        profile,
        vec![step.id],
        now,
    );
}

/// A task's reviewer blocked: the worker does the task again with the findings. No verdict
/// is stored, because there is no tree or patch for it to cover.
pub(super) fn task_failed(
    state: &mut State,
    step: &Step,
    ticket: &TicketId,
    facts: &Facts,
    now: Time,
) {
    let blocking: Vec<Finding> = review_of(facts)
        .map(|r| r.findings.iter().filter(|f| f.blocks()).cloned().collect())
        .unwrap_or_default();
    if blocking.is_empty() {
        escalate::work_failed(state, step, ticket, None, escalate::Redo::Same, now);
    } else {
        escalate::work_failed(
            state,
            step,
            ticket,
            Some(blocking),
            escalate::Redo::Implement,
            now,
        );
    }
}

/// A change that failed review and then passed is an evaluation case (spec 04 section 7).
fn keep_eval_case(state: &mut State, ticket: &TicketId, now: Time) {
    let Some(t) = state.ticket(ticket) else {
        return;
    };
    if t.review_findings.is_empty() {
        return;
    }
    let case = EvalCase {
        ticket: ticket.clone(),
        project: t.project.clone(),
        base: state.change(ticket).map(|c| c.base.clone()),
        title: t.title.clone(),
        body: t.body.clone(),
        criteria: t.criteria.clone(),
        findings: t.review_findings.clone(),
        outcome: EvalOutcome::FailedReviewThenPassed,
        at: now,
    };
    state.push_eval_case(case);
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::EvalCaseKept,
        json!({ "outcome": "failed_review_then_passed" }),
        Actor::Kernel,
        now,
    );
    if let Some(t) = state.ticket_mut(ticket) {
        t.review_findings.clear();
    }
}

/// What follows a passed review (or a verdict carried to a new head): the queue, or an
/// approval first.
pub(super) fn after_review(
    state: &mut State,
    run: &RunId,
    ticket: &TicketId,
    after: StepId,
    now: Time,
) {
    match state.policy().merge {
        MergeMode::Auto => merge::enqueue(state, ticket, now),
        MergeMode::Approval => {
            let within = state.policy().timeouts.approval_wait;
            let profile = current_profile(state, ticket);
            append(
                state,
                run,
                StepSpec::Approval {
                    default_approved: false,
                    within,
                },
                profile,
                vec![after],
                now,
            );
        }
    }
}

/// The review failed. With findings: the verdict is stored, the classes are counted and the
/// findings go to the rework. With no usable findings the reviewer simply runs again.
pub(super) fn failed(state: &mut State, step: &Step, ticket: &TicketId, facts: &Facts, now: Time) {
    let Some(review) = review_of(facts) else {
        escalate::work_failed(state, step, ticket, None, escalate::Redo::Same, now);
        return;
    };
    let blocking = store_verdict(state, ticket, review, facts, now);
    let project = state.ticket(ticket).map(|t| t.project.clone());
    let tree = state.change(ticket).map(|c| c.tree.clone());
    if let (Some(project), Some(tree)) = (project, tree) {
        count_sightings(state, &project, &tree, &blocking, now);
    }
    if let Some(t) = state.ticket_mut(ticket) {
        t.review_findings = blocking.clone();
    }
    // No blocking finding means the reviewer produced nothing the kernel could use.
    if blocking.is_empty() {
        escalate::work_failed(state, step, ticket, None, escalate::Redo::Same, now);
    } else {
        escalate::work_failed(
            state,
            step,
            ticket,
            Some(blocking),
            escalate::Redo::Implement,
            now,
        );
    }
}

/// Counts each class of blocking finding once per review. The second sighting within the
/// window files one change ticket, once per class (spec 04 section 7).
fn count_sightings(
    state: &mut State,
    project: &ProjectId,
    tree: &TreeHash,
    blocking: &[Finding],
    now: Time,
) {
    let window = state.policy().finding_class_window;
    let mut seen = BTreeSet::new();
    for finding in blocking {
        let class = finding_class(finding);
        if !seen.insert(class.clone()) {
            continue;
        }
        let mut entry = state
            .finding_classes()
            .iter()
            .find(|c| &c.project == project && c.class == class)
            .cloned()
            .unwrap_or_else(|| {
                FindingClass::new(project.clone(), class.clone(), finding.kind, tree.clone())
            });
        entry.sightings.push(now);
        if entry.should_file(now, window) {
            entry.ticket = file_check_ticket(state, project, &entry, finding, now);
            state.emit(
                &format!("project/{project}"),
                EventKind::FindingClassFiled,
                json!({ "class": class.as_str() }),
                Actor::Kernel,
                now,
            );
        }
        state.put_finding_class(entry);
    }
}

/// "Add a check for <class>": its criteria name the tree of the first sighting, where the
/// new rule or test must fail, and current main, where it must pass.
fn file_check_ticket(
    state: &mut State,
    project: &ProjectId,
    entry: &FindingClass,
    finding: &Finding,
    now: Time,
) -> Option<TicketId> {
    let claim: String = finding.claim.chars().take(80).collect();
    let short = entry.class.as_str().get(..12).unwrap_or_default();
    let says = format!(
        "the new check fails on tree {} (the first sighting) and passes on current main",
        entry.first_tree
    );
    let criteria = vec![
        Criterion::Test {
            selector: format!("check_for_{short}"),
            says,
        },
        Criterion::Judgement {
            text: format!("The check catches this class of finding: {claim}"),
        },
    ];
    let mut new = NewTicket::change(
        project.clone(),
        &format!("Add a check for {claim}"),
        criteria,
    );
    new.priority = Priority::P2;
    new.body = format!(
        "A reviewer reported this class of defect twice: {claim}. A tool should decide it, not a reviewer."
    );
    filed(state, new, now)
}
