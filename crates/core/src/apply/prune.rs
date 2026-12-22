//! Pruning (spec 03, retention): the four collections that only ever grow, `spend`,
//! `verdicts`, `gate_results` and `eval_cases`, lose their old rows when the engine sends
//! `Command::Prune`. How old is `policy.retention`.
//!
//! A row is kept, however old, while something still needs it:
//! - spend: its ticket is open, its run has not ended, or it lies in the window the budget's
//!   share is measured over (the ledger that is not settled yet);
//! - verdicts and gate results: the head, the candidate or the main of a project, for an open
//!   ticket, or a merge that has not been applied yet, names its tree (a verdict also by patch);
//! - evaluation cases: their ticket is open.
//!
//! The decision reads only the state and `now`, so equal command sequences give equal states.
//! Every removed row is reported through `take_changes` as a removed reference.

use super::Handled;
use crate::command::Reply;
use crate::model::draft::DraftState;
use crate::model::effect::{EffectKind, EffectState};
use crate::model::event::{Actor, EventKind};
use crate::state::{EntityRef, State};
use crate::time::{Span, Time};
use crate::types::{PatchId, TreeHash};
use serde_json::json;
use std::collections::BTreeSet;

/// What unfinished work still points at.
#[derive(Default)]
struct Needed {
    /// Trees of changes, candidates and unsettled merges: their verdicts and gate results.
    trees: BTreeSet<TreeHash>,
    /// The trees main points at: the base that gate results are compared with.
    mains: BTreeSet<TreeHash>,
    patches: BTreeSet<PatchId>,
}

fn needed(state: &State) -> Needed {
    let mut out = Needed::default();
    for change in state.change_all().values() {
        if !is_open(state, &change.ticket) {
            continue;
        }
        out.trees.insert(change.tree.clone());
        out.patches.insert(change.patch_id.clone());
        if let Some(candidate) = &change.candidate {
            out.trees.insert(candidate.tree.clone());
        }
    }
    out.mains.extend(
        state
            .projects()
            .values()
            .filter_map(|p| p.main_tree.clone()),
    );
    for effect in state.effects().values() {
        if let EffectKind::ForgeMerge(request) = &effect.kind
            && effect.state != EffectState::Applied
        {
            out.trees.insert(request.tree().clone());
            out.patches.insert(request.patch_id().clone());
        }
    }
    out
}

fn is_open(state: &State, ticket: &crate::types::TicketId) -> bool {
    state.ticket(ticket).is_some_and(|t| !t.state.is_closed())
}

/// True when the row is young enough to keep: it happened after `now - span`.
fn young(at: Time, now: Time, span: Span) -> bool {
    at > now.minus(span)
}

fn old_spend(state: &State, now: Time) -> Vec<EntityRef> {
    let window = state.policy().budget.window;
    let span = state.policy().retention.spend.max(window);
    state
        .spend()
        .iter()
        .filter(|r| !young(r.at, now, span))
        .filter(|r| !r.ticket.as_ref().is_some_and(|t| is_open(state, t)))
        .filter(|r| {
            let run = state.attempt(&r.attempt).map(|a| a.run);
            !run.and_then(|run| state.run(&run))
                .is_some_and(|run| !run.state.is_terminal())
        })
        .map(|r| EntityRef::Spend(r.attempt))
        .collect()
}

fn old_verdicts(state: &State, need: &Needed, now: Time) -> Vec<EntityRef> {
    let span = state.policy().retention.verdicts;
    state
        .verdicts()
        .iter()
        .filter(|v| !young(v.at, now, span))
        .filter(|v| !need.trees.contains(&v.tree) && !need.patches.contains(&v.patch_id))
        .map(|v| EntityRef::Verdict(v.tree.clone(), v.patch_id.clone(), v.ticket.clone()))
        .collect()
}

fn old_gate_results(state: &State, need: &Needed, now: Time) -> Vec<EntityRef> {
    let span = state.policy().retention.gate_results;
    state
        .gate_results()
        .iter()
        .filter(|r| !young(r.at, now, span))
        .filter(|r| !need.trees.contains(&r.key.tree) && !need.mains.contains(&r.key.tree))
        .map(|r| EntityRef::GateResult(r.key.clone()))
        .collect()
}

fn old_eval_cases(state: &State, now: Time) -> Vec<EntityRef> {
    let span = state.policy().retention.eval_cases;
    state
        .eval_cases()
        .iter()
        .filter(|c| !young(c.at, now, span))
        .filter(|c| !is_open(state, &c.ticket))
        .map(|c| EntityRef::EvalCase(c.ticket.clone(), c.at))
        .collect()
}

/// How long a draft that was started or dropped is kept, and any other one.
const OVER_DRAFTS: Span = Span::from_hours(7 * 24);
const OTHER_DRAFTS: Span = Span::from_hours(30 * 24);

/// A draft still being worked on is kept however old.
fn old_drafts(state: &State, now: Time) -> Vec<EntityRef> {
    state
        .drafts()
        .values()
        .filter(|d| !d.is_drafting())
        .filter(|d| {
            let over = matches!(d.state, DraftState::Started { .. } | DraftState::Dropped);
            let span = if over { OVER_DRAFTS } else { OTHER_DRAFTS };
            !young(d.changed_at, now, span)
        })
        .map(|d| EntityRef::Draft(d.id))
        .collect()
}

pub(super) fn prune(state: &mut State, now: Time) -> Handled {
    let need = needed(state);
    let spend = old_spend(state, now);
    let verdicts = old_verdicts(state, &need, now);
    let gate_results = old_gate_results(state, &need, now);
    let eval_cases = old_eval_cases(state, now);
    let drafts = old_drafts(state, now);
    let counts = json!({
        "drafts": drafts.len(),
        "spend": spend.len(),
        "verdicts": verdicts.len(),
        "gate_results": gate_results.len(),
        "eval_cases": eval_cases.len(),
    });
    let all: Vec<EntityRef> = [spend, verdicts, gate_results, eval_cases, drafts].concat();
    if all.is_empty() {
        return Ok(Reply::Done);
    }
    state.prune_rows(&all);
    state.emit("engine", EventKind::StatePruned, counts, Actor::Kernel, now);
    Ok(Reply::Done)
}
