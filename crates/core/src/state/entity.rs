//! One stored thing, and the way in and out of a `State` for the store (ADR 0001): the store
//! writes what `take_changes` names, as `Entity` values, and builds the state again on start
//! from the same values. The state never has to be rebuilt from events (B4), and the store
//! needs no knowledge of how a `State` keeps its parts.

use super::{EntityRef, Meta, State};
use crate::model::account::{Account, SpendRow};
use crate::model::attempt::Attempt;
use crate::model::credential::{Credential, CredentialCheck, TermsAccepted};
use crate::model::draft::{Draft, Onboarding};
use crate::model::effect::Effect;
use crate::model::gate::{Change, GateResult, Verdict};
use crate::model::infra::{Artifact, Incident, Project, Runner};
use crate::model::registry::{EvalCase, FindingClass, Flake};
use crate::model::run::{Run, Step};
use crate::model::service::{Schedule, Service};
use crate::model::ticket::Ticket;
use crate::model::wait::Wait;
use crate::policy::Policy;
use serde::{Deserialize, Serialize};

/// The engine's own small facts: the policy in force, counters, the pause flag, holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetaBody {
    pub policy: Policy,
    pub meta: Meta,
}

/// The body of one stored row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entity {
    Meta(Box<MetaBody>),
    Project(Box<Project>),
    Ticket(Box<Ticket>),
    Run(Box<Run>),
    Step(Box<Step>),
    Attempt(Box<Attempt>),
    Runner(Box<Runner>),
    Account(Box<Account>),
    Credential(Box<Credential>),
    Terms(Box<TermsAccepted>),
    Check(Box<CredentialCheck>),
    Wait(Box<Wait>),
    Incident(Box<Incident>),
    Effect(Box<Effect>),
    Service(Box<Service>),
    Schedule(Box<Schedule>),
    Artifact(Box<Artifact>),
    GateResult(Box<GateResult>),
    Verdict(Box<Verdict>),
    Flake(Box<Flake>),
    FindingClass(Box<FindingClass>),
    EvalCase(Box<EvalCase>),
    Spend(Box<SpendRow>),
    Change(Box<Change>),
    Draft(Box<Draft>),
    Onboarding(Box<Onboarding>),
}

impl State {
    /// The row a reference names, as it is now; `None` when there is no such thing (it was
    /// removed, or never was).
    pub fn entity(&self, what: &EntityRef) -> Option<Entity> {
        Some(match what {
            EntityRef::Meta => Entity::Meta(Box::new(MetaBody {
                policy: self.policy.clone(),
                meta: self.meta.clone(),
            })),
            EntityRef::Project(id) => Entity::Project(Box::new(self.projects.get(id)?.clone())),
            EntityRef::Ticket(id) => Entity::Ticket(Box::new(self.tickets.get(id)?.clone())),
            EntityRef::Run(id) => Entity::Run(Box::new(self.runs.get(id)?.clone())),
            EntityRef::Step(id) => Entity::Step(Box::new(self.steps.get(id)?.clone())),
            EntityRef::Attempt(id) => Entity::Attempt(Box::new(self.attempts.get(id)?.clone())),
            EntityRef::Runner(id) => Entity::Runner(Box::new(self.runners.get(id)?.clone())),
            EntityRef::Account(id) => Entity::Account(Box::new(self.accounts.get(id)?.clone())),
            EntityRef::Credential(name) => {
                Entity::Credential(Box::new(self.credentials.get(name)?.clone()))
            }
            EntityRef::Terms(key) => Entity::Terms(Box::new(self.terms.get(key)?.clone())),
            EntityRef::Check(subject) => Entity::Check(Box::new(self.checks.get(subject)?.clone())),
            EntityRef::Wait(id) => Entity::Wait(Box::new(self.waits.get(id)?.clone())),
            EntityRef::Incident(id) => Entity::Incident(Box::new(self.incidents.get(id)?.clone())),
            EntityRef::Effect(id) => Entity::Effect(Box::new(self.effects.get(id)?.clone())),
            EntityRef::Service(id) => Entity::Service(Box::new(self.services.get(id)?.clone())),
            EntityRef::Schedule(id) => Entity::Schedule(Box::new(self.schedules.get(id)?.clone())),
            EntityRef::Artifact(id) => Entity::Artifact(Box::new(self.artifacts.get(id)?.clone())),
            EntityRef::Change(id) => Entity::Change(Box::new(self.changes.get(id)?.clone())),
            EntityRef::Draft(id) => Entity::Draft(Box::new(self.drafts.get(id)?.clone())),
            EntityRef::Onboarding(id) => {
                Entity::Onboarding(Box::new(self.onboardings.get(id)?.clone()))
            }
            EntityRef::GateResult(key) => Entity::GateResult(Box::new(
                self.gate_results.iter().find(|r| &r.key == key)?.clone(),
            )),
            EntityRef::Verdict(tree, patch, ticket) => Entity::Verdict(Box::new(
                self.verdicts
                    .iter()
                    .find(|v| &v.tree == tree && &v.patch_id == patch && &v.ticket == ticket)?
                    .clone(),
            )),
            EntityRef::Flake(project, test) => Entity::Flake(Box::new(
                self.flakes
                    .iter()
                    .find(|f| &f.project == project && &f.test == test)?
                    .clone(),
            )),
            EntityRef::FindingClass(project, class) => Entity::FindingClass(Box::new(
                self.finding_classes
                    .iter()
                    .find(|c| &c.project == project && &c.class == class)?
                    .clone(),
            )),
            EntityRef::EvalCase(ticket, at) => Entity::EvalCase(Box::new(
                self.eval_cases
                    .iter()
                    .find(|c| &c.ticket == ticket && c.at == *at)?
                    .clone(),
            )),
            EntityRef::Spend(attempt) => Entity::Spend(Box::new(
                self.spend.iter().find(|r| &r.attempt == attempt)?.clone(),
            )),
        })
    }

    /// A reference to every row of the state, the ones kept in order (`gate results`,
    /// `verdicts`, `flakes`, `finding classes`, `evaluation cases`, `spend`) in the order
    /// they were made: a store that keeps that order loads back an equal state.
    pub fn entity_refs(&self) -> Vec<EntityRef> {
        let mut out = vec![EntityRef::Meta];
        out.extend(self.projects.keys().cloned().map(EntityRef::Project));
        out.extend(self.tickets.keys().cloned().map(EntityRef::Ticket));
        out.extend(self.runs.keys().copied().map(EntityRef::Run));
        out.extend(self.steps.keys().copied().map(EntityRef::Step));
        out.extend(self.attempts.keys().copied().map(EntityRef::Attempt));
        out.extend(self.runners.keys().cloned().map(EntityRef::Runner));
        out.extend(self.accounts.keys().cloned().map(EntityRef::Account));
        out.extend(self.credentials.keys().cloned().map(EntityRef::Credential));
        out.extend(self.terms.keys().cloned().map(EntityRef::Terms));
        out.extend(self.checks.keys().cloned().map(EntityRef::Check));
        out.extend(self.waits.keys().copied().map(EntityRef::Wait));
        out.extend(self.incidents.keys().copied().map(EntityRef::Incident));
        out.extend(self.effects.keys().copied().map(EntityRef::Effect));
        out.extend(self.services.keys().cloned().map(EntityRef::Service));
        out.extend(self.schedules.keys().cloned().map(EntityRef::Schedule));
        out.extend(self.artifacts.keys().copied().map(EntityRef::Artifact));
        out.extend(self.changes.keys().cloned().map(EntityRef::Change));
        out.extend(self.drafts.keys().copied().map(EntityRef::Draft));
        out.extend(self.onboardings.keys().cloned().map(EntityRef::Onboarding));
        out.extend(
            self.gate_results
                .iter()
                .map(|r| EntityRef::GateResult(r.key.clone())),
        );
        out.extend(
            self.verdicts
                .iter()
                .map(|v| EntityRef::Verdict(v.tree.clone(), v.patch_id.clone(), v.ticket.clone())),
        );
        out.extend(
            self.flakes
                .iter()
                .map(|f| EntityRef::Flake(f.project.clone(), f.test.clone())),
        );
        out.extend(
            self.finding_classes
                .iter()
                .map(|c| EntityRef::FindingClass(c.project.clone(), c.class.clone())),
        );
        out.extend(
            self.eval_cases
                .iter()
                .map(|c| EntityRef::EvalCase(c.ticket.clone(), c.at)),
        );
        out.extend(self.spend.iter().map(|r| EntityRef::Spend(r.attempt)));
        out
    }

    /// Puts a stored row into the state without recording it as a change: the store loads
    /// with this. A row of a kept-in-order kind that is already there is replaced in place.
    pub fn restore(&mut self, row: Entity) {
        match row {
            Entity::Meta(body) => {
                self.policy = body.policy;
                self.meta = body.meta;
            }
            Entity::Project(x) => {
                self.projects.insert(x.id.clone(), *x);
            }
            Entity::Ticket(x) => {
                self.tickets.insert(x.id.clone(), *x);
            }
            Entity::Run(x) => {
                self.runs.insert(x.id, *x);
            }
            Entity::Step(x) => {
                self.steps.insert(x.id, *x);
            }
            Entity::Attempt(x) => {
                self.attempts.insert(x.id, *x);
            }
            Entity::Runner(x) => {
                self.runners.insert(x.id.clone(), *x);
            }
            Entity::Account(x) => {
                self.accounts.insert(x.id.clone(), *x);
            }
            Entity::Credential(x) => {
                self.credentials.insert(x.name.clone(), *x);
            }
            Entity::Terms(x) => {
                self.terms.insert(format!("{}@{}", x.option, x.digest), *x);
            }
            Entity::Check(x) => {
                self.checks.insert(x.subject.clone(), *x);
            }
            Entity::Wait(x) => {
                self.waits.insert(x.id(), *x);
            }
            Entity::Incident(x) => {
                self.incidents.insert(x.id, *x);
            }
            Entity::Effect(x) => {
                self.effects.insert(x.id, *x);
            }
            Entity::Service(x) => {
                self.services.insert(x.id.clone(), *x);
            }
            Entity::Schedule(x) => {
                self.schedules.insert(x.id.clone(), *x);
            }
            Entity::Artifact(x) => {
                self.artifacts.insert(x.id, *x);
            }
            Entity::Change(x) => {
                self.changes.insert(x.ticket.clone(), *x);
            }
            Entity::Draft(x) => {
                self.drafts.insert(x.id, *x);
            }
            Entity::Onboarding(x) => {
                self.onboardings.insert(x.project.clone(), *x);
            }
            Entity::GateResult(x) => keep(&mut self.gate_results, *x, |a, b| a.key == b.key),
            Entity::Verdict(x) => keep(&mut self.verdicts, *x, |a, b| {
                a.ticket == b.ticket && a.tree == b.tree && a.patch_id == b.patch_id
            }),
            Entity::Flake(x) => keep(&mut self.flakes, *x, |a, b| {
                a.project == b.project && a.test == b.test
            }),
            Entity::FindingClass(x) => keep(&mut self.finding_classes, *x, |a, b| {
                a.project == b.project && a.class == b.class
            }),
            Entity::EvalCase(x) => keep(&mut self.eval_cases, *x, |a, b| {
                a.ticket == b.ticket && a.at == b.at
            }),
            Entity::Spend(x) => keep(&mut self.spend, *x, |a, b| a.attempt == b.attempt),
        }
    }

    /// Takes a row out, as the store deleted it. Nothing is recorded as a change.
    pub fn forget(&mut self, what: &EntityRef) {
        match what {
            EntityRef::Meta => {}
            EntityRef::Project(id) => drop(self.projects.remove(id)),
            EntityRef::Ticket(id) => drop(self.tickets.remove(id)),
            EntityRef::Run(id) => drop(self.runs.remove(id)),
            EntityRef::Step(id) => drop(self.steps.remove(id)),
            EntityRef::Attempt(id) => drop(self.attempts.remove(id)),
            EntityRef::Runner(id) => drop(self.runners.remove(id)),
            EntityRef::Account(id) => drop(self.accounts.remove(id)),
            EntityRef::Credential(name) => drop(self.credentials.remove(name)),
            EntityRef::Terms(key) => drop(self.terms.remove(key)),
            EntityRef::Check(subject) => drop(self.checks.remove(subject)),
            EntityRef::Wait(id) => drop(self.waits.remove(id)),
            EntityRef::Incident(id) => drop(self.incidents.remove(id)),
            EntityRef::Effect(id) => drop(self.effects.remove(id)),
            EntityRef::Service(id) => drop(self.services.remove(id)),
            EntityRef::Schedule(id) => drop(self.schedules.remove(id)),
            EntityRef::Artifact(id) => drop(self.artifacts.remove(id)),
            EntityRef::Change(id) => drop(self.changes.remove(id)),
            EntityRef::Draft(id) => drop(self.drafts.remove(id)),
            EntityRef::Onboarding(id) => drop(self.onboardings.remove(id)),
            EntityRef::GateResult(key) => self.gate_results.retain(|r| &r.key != key),
            EntityRef::Verdict(tree, patch, ticket) => self
                .verdicts
                .retain(|v| &v.tree != tree || &v.patch_id != patch || &v.ticket != ticket),
            EntityRef::Flake(project, test) => self
                .flakes
                .retain(|f| &f.project != project || &f.test != test),
            EntityRef::FindingClass(project, class) => self
                .finding_classes
                .retain(|c| &c.project != project || &c.class != class),
            EntityRef::EvalCase(ticket, at) => self
                .eval_cases
                .retain(|c| &c.ticket != ticket || c.at != *at),
            EntityRef::Spend(attempt) => self.spend.retain(|r| &r.attempt != attempt),
        }
    }

    /// The state the stored rows describe. It knows nothing of changes made before it was
    /// loaded, so the work-failure ledger of invariant 3 starts empty and incomplete.
    pub fn load(rows: impl IntoIterator<Item = Entity>) -> State {
        let mut state = State::default();
        for row in rows {
            state.restore(row);
        }
        state
    }
}

/// Replaces the row `same` says is this one, in place, or adds it at the end.
fn keep<T>(rows: &mut Vec<T>, row: T, same: impl Fn(&T, &T) -> bool) {
    match rows.iter_mut().find(|r| same(r, &row)) {
        Some(slot) => *slot = row,
        None => rows.push(row),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::World;
    use crate::time::Money;

    /// A world that has had some of everything happen to it.
    fn busy() -> World {
        let mut w = World::new();
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 8);
        w.ticket(&p, "one");
        w.ticket(&p, "two");
        w.run_to_quiet(&r, 60);
        w.usage("scripted", 50, w.now.plus(crate::time::Span::from_hours(1)));
        let _ = Money::ZERO;
        w
    }

    #[test]
    fn every_row_of_a_state_loads_back_to_an_equal_state() {
        let w = busy();
        let rows: Vec<Entity> = w
            .state
            .entity_refs()
            .iter()
            .filter_map(|r| w.state.entity(r))
            .collect();
        assert_eq!(
            rows.len(),
            w.state.entity_refs().len(),
            "every ref has a row"
        );
        let loaded = State::load(rows);
        assert_eq!(loaded, w.state);
        assert!(!loaded.ledger_complete(), "a loaded state has no history");
    }

    #[test]
    fn rows_survive_json_as_the_store_will_keep_them() {
        let w = busy();
        let rows: Vec<Entity> = w
            .state
            .entity_refs()
            .iter()
            .filter_map(|r| w.state.entity(r))
            .map(|row| serde_json::from_str(&serde_json::to_string(&row).unwrap()).unwrap())
            .collect();
        assert_eq!(State::load(rows), w.state);
    }

    #[test]
    fn what_take_changes_names_is_all_the_store_needs_to_keep() {
        let mut w = World::new();
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 8);
        w.ticket(&p, "one");
        let mut shadow = State::default();
        for _ in 0..40 {
            w.tick();
            for a in w.claim(&r) {
                let report = w.ok_report(&a.work, Money::ZERO);
                w.report(&r, a.attempt, report);
            }
            w.settle_effects();
            let changes = w.state.take_changes();
            for gone in &changes.removed {
                shadow.forget(gone);
            }
            for what in &changes.touched {
                if let Some(row) = w.state.entity(what) {
                    shadow.restore(row);
                }
            }
            shadow.set_clock(w.state.clock());
            assert_eq!(
                shadow, w.state,
                "after every command the store holds the state"
            );
        }
    }
}
