//! The figures about the work, counted from the attempt records: how often a finished request
//! passed at the first try, how often a try failed on its work, what a finished request took
//! and cost, and how often each input file was opened.

use crate::error::Result;
use crate::store::Store;
use domain::model::attempt::{Attempt, Outcome};
use domain::model::ticket::{Ticket, TicketKind, TicketState};
use domain::time::Money;
use domain::types::{Role, TicketId};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, BTreeSet};

/// One group of attempts. A request is a change or a task; only a done one is finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FigureLine {
    pub key: String,
    /// Ended attempts, and how many of them failed on their work.
    pub attempts: u64,
    pub work_failures: u64,
    /// Finished requests the group worked on, and how many of those never failed on their
    /// work in any step.
    pub requests: u64,
    pub first_pass: u64,
    /// The group's attempts on finished requests, and what they cost.
    pub request_attempts: u64,
    pub request_cost: Money,
    /// False when one of those attempts did not say what it cost.
    pub cost_known: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputUse {
    pub role: Role,
    pub name: String,
    /// Attempts that were given the file and showed what they opened.
    pub given: u64,
    pub opened: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figures {
    pub all: FigureLine,
    pub by_role: Vec<FigureLine>,
    /// Keyed `<role> <brief mark>`.
    pub by_brief: Vec<FigureLine>,
    pub by_profile: Vec<FigureLine>,
    pub inputs: Vec<InputUse>,
}

#[derive(Default)]
struct Tally {
    attempts: u64,
    work_failures: u64,
    requests: BTreeSet<TicketId>,
    request_attempts: u64,
    request_micros: i64,
    cost_unknown: bool,
}

impl Tally {
    fn add(&mut self, attempt: &Attempt, finished: Option<&TicketId>) {
        self.attempts += 1;
        self.work_failures += u64::from(failed(attempt));
        if let Some(ticket) = finished {
            self.requests.insert(ticket.clone());
            self.request_attempts += 1;
            self.request_micros = self.request_micros.saturating_add(attempt.cost.micros());
            self.cost_unknown |= !attempt.cost_known;
        }
    }

    fn line(&self, key: String, failed: &BTreeSet<TicketId>) -> FigureLine {
        FigureLine {
            key,
            attempts: self.attempts,
            work_failures: self.work_failures,
            requests: self.requests.len() as u64,
            first_pass: self.requests.difference(failed).count() as u64,
            request_attempts: self.request_attempts,
            request_cost: Money::from_micros(self.request_micros),
            cost_known: !self.cost_unknown,
        }
    }
}

/// A try that counts as failed: a handed-back result is asked for again and is not counted.
fn failed(attempt: &Attempt) -> bool {
    !attempt.handed_back && matches!(attempt.outcome(), Some(Outcome::Work(_)))
}

fn role_name(role: Role) -> String {
    format!("{role:?}").to_lowercase()
}

fn lines(groups: &BTreeMap<String, Tally>, failed: &BTreeSet<TicketId>) -> Vec<FigureLine> {
    groups
        .iter()
        .map(|(key, tally)| tally.line(key.clone(), failed))
        .collect()
}

impl Store {
    fn bodies<T: DeserializeOwned>(&self, table: &str) -> Result<Vec<T>> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!("SELECT body FROM {table} ORDER BY seq"))?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(out)
    }

    pub fn figures(&self) -> Result<Figures> {
        let tickets = self.bodies::<Ticket>("tickets")?;
        let attempts = self.bodies::<Attempt>("attempts")?;
        Ok(count(&tickets, &attempts))
    }
}

fn count(tickets: &[Ticket], attempts: &[Attempt]) -> Figures {
    let done: BTreeSet<TicketId> = tickets
        .iter()
        .filter(|t| t.state == TicketState::Done)
        .filter(|t| matches!(t.kind, TicketKind::Change | TicketKind::Task { .. }))
        .map(|t| t.id.clone())
        .collect();
    let failures: BTreeSet<TicketId> = attempts
        .iter()
        .filter(|a| failed(a))
        .filter_map(|a| a.ticket.clone())
        .collect();
    let mut all = Tally::default();
    let mut by_role: BTreeMap<String, Tally> = BTreeMap::new();
    let mut by_brief: BTreeMap<String, Tally> = BTreeMap::new();
    let mut by_profile: BTreeMap<String, Tally> = BTreeMap::new();
    let mut inputs: BTreeMap<(String, String), InputUse> = BTreeMap::new();
    for attempt in attempts.iter().filter(|a| !a.is_live()) {
        let finished = attempt.ticket.as_ref().filter(|t| done.contains(t));
        all.add(attempt, finished);
        if let Some(profile) = attempt.profile {
            let key = format!("{profile:?}").to_lowercase();
            by_profile.entry(key).or_default().add(attempt, finished);
        }
        let Some(role) = attempt.role else {
            continue;
        };
        by_role
            .entry(role_name(role))
            .or_default()
            .add(attempt, finished);
        let brief = format!("{} {}", role_name(role), attempt.brief);
        by_brief.entry(brief).or_default().add(attempt, finished);
        if attempt.inputs_opened.is_empty() {
            continue;
        }
        for name in &attempt.inputs_offered {
            let used = inputs
                .entry((role_name(role), name.clone()))
                .or_insert_with(|| InputUse {
                    role,
                    name: name.clone(),
                    given: 0,
                    opened: 0,
                });
            used.given += 1;
            used.opened += u64::from(attempt.inputs_opened.contains(name));
        }
    }
    Figures {
        all: all.line("all".to_string(), &failures),
        by_role: lines(&by_role, &failures),
        by_brief: lines(&by_brief, &failures),
        by_profile: lines(&by_profile, &failures),
        inputs: inputs.into_values().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::model::attempt::{NewAttempt, WorkDetail};
    use domain::time::{Span, Time};
    use domain::types::{AttemptId, ProjectId, RunId, RunnerId, StepId};

    fn ticket(id: &str, state: TicketState) -> Ticket {
        let mut t = Ticket::new(
            TicketId::parse(id).unwrap(),
            ProjectId::parse("app").unwrap(),
            TicketKind::Change,
            id,
            Time::EPOCH,
        );
        t.state = state;
        t
    }

    fn attempt(n: u64, ticket: &str, outcome: Outcome, micros: i64) -> Attempt {
        let mut a = Attempt::lease(NewAttempt {
            id: AttemptId::new(n),
            step: StepId::new(n),
            run: RunId::new(n),
            ticket: Some(TicketId::parse(ticket).unwrap()),
            project: ProjectId::parse("app").unwrap(),
            runner: RunnerId::parse("builtin").unwrap(),
            account: None,
            profile: None,
            role: Some(Role::Implement),
            brief: "abc".to_string(),
            kernel_version: "1".to_string(),
            now: Time::EPOCH,
            lease_ttl: Span::from_secs(1),
            hard_timeout: Span::from_secs(1),
            no_progress_timeout: Span::from_secs(1),
        });
        a.cost = Money::from_micros(micros);
        a.inputs_offered = vec!["brief.md".into(), "history.json".into()];
        a.inputs_opened = vec!["brief.md".into()];
        a.finish(Time::EPOCH, outcome).unwrap();
        a
    }

    #[test]
    fn a_parked_request_is_not_finished_and_a_handed_back_try_is_not_a_failure() {
        let tickets = [
            ticket("APP-1", TicketState::Done),
            ticket("APP-2", TicketState::Done),
            ticket("APP-3", TicketState::Parked),
        ];
        let failed = Outcome::Work(WorkDetail::NoResult);
        let mut handed_back = attempt(1, "APP-1", failed, 10);
        handed_back.handed_back = true;
        let mut unknown = attempt(4, "APP-2", Outcome::Ok, 0);
        unknown.cost_known = false;
        let attempts = [
            handed_back,
            attempt(2, "APP-1", Outcome::Ok, 30),
            attempt(3, "APP-2", failed, 20),
            unknown,
            attempt(5, "APP-3", failed, 500),
        ];
        let figures = count(&tickets, &attempts);
        let all = &figures.all;
        assert_eq!((all.attempts, all.work_failures), (5, 2));
        assert_eq!((all.requests, all.first_pass), (2, 1));
        assert_eq!(all.request_attempts, 4);
        assert_eq!(all.request_cost, Money::from_micros(60));
        assert!(!all.cost_known);
        assert_eq!(figures.by_brief[0].key, "implement abc");
        let history = figures.inputs.iter().find(|i| i.name == "history.json");
        assert_eq!(history.map(|i| (i.given, i.opened)), Some((5, 0)));
    }

    #[test]
    fn nothing_recorded_gives_empty_figures() {
        let figures = count(&[], &[]);
        assert_eq!((figures.all.attempts, figures.all.requests), (0, 0));
        assert!(figures.by_role.is_empty() && figures.inputs.is_empty());
    }
}
