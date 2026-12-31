//! What the work hours hold back. The one place that asks, for starts and for what goes on.
use crate::Engine;
use anyhow::Result;
use chrono::{DateTime, Utc};
use domain::hours::{self, Open, Purpose, When};
use std::collections::{HashMap, HashSet};
use store::Settings;

pub(crate) struct Gate {
    tickets: Open,
    pub hunts: Open,
    /// The tickets hunts filed: whether a hunt started by hand still goes on for it.
    found: HashMap<i64, bool>,
    /// With hunts "Never", their tickets follow the hours for tickets, so that none is left lying.
    never: bool,
}

impl Gate {
    pub fn tickets_open(&self) -> bool {
        self.tickets.now
    }

    /// Whether this ticket follows the hours for hunts now. Order asks this too: with "Never" a hunt's ticket is one like any other.
    pub fn for_hunts(&self, ticket: i64) -> bool {
        self.found.contains_key(&ticket) && !self.never
    }

    fn purpose(&self, ticket: i64) -> Purpose {
        if self.for_hunts(ticket) { Purpose::Hunts } else { Purpose::Tickets }
    }

    /// Whether the next step of this ticket may start now.
    pub fn open(&self, ticket: i64) -> bool {
        self.found.get(&ticket) == Some(&true)
            || match self.purpose(ticket) {
                Purpose::Tickets => self.tickets.now,
                Purpose::Hunts => self.hunts.now,
            }
    }
}

/// One of the two rows of hours, as pages and the command line show it.
#[derive(serde::Serialize)]
pub struct Line {
    open: bool,
    next: Option<DateTime<Utc>>,
    /// What would start but for the hours.
    waiting: usize,
    lifted_until: Option<DateTime<Utc>>,
}

#[derive(serde::Serialize)]
pub struct Now {
    tickets: Line,
    hunts: Line,
}

impl Engine {
    pub(crate) async fn gate(&self, s: &Settings) -> Result<Gate> {
        let (h, now) = (&s.hours, Utc::now());
        Ok(Gate {
            tickets: hours::open(&h.tickets, &h.zone, now),
            hunts: hours::open(&h.hunts, &h.zone, now),
            found: self.store.hunt_tickets().await?.into_iter().collect(),
            never: h.hunts.when == When::Never,
        })
    }

    pub async fn hours_now(&self, s: &Settings) -> Result<Now> {
        let gate = self.gate(s).await?;
        let (mut tickets, mut hunts) = (0, 0);
        // Where something else holds work back too, the hours are not said to be why.
        if self.closed(s).await?.is_none() {
            let (all, edges) = self.store.board().await?;
            let running = self.store.running().await?;
            let busy: HashSet<i64> = running.iter().filter_map(|a| a.ticket_id).collect();
            let begun = all.values().filter(|t| t.under_way() && t.buildable && !busy.contains(&t.id));
            for t in domain::tickets::ready(&all, &edges).into_iter().chain(begun).filter(|t| !gate.open(t.id)) {
                match gate.purpose(t.id) {
                    Purpose::Tickets => tickets += 1,
                    Purpose::Hunts => hunts += 1,
                }
            }
            if !gate.tickets.now {
                for c in self.store.products().await?.into_iter().filter(|c| c.product.main_commit.is_some()) {
                    tickets += self.store.unsorted(c.product.id).await?.len();
                }
            }
            if !gate.hunts.now {
                hunts += self.store.open_hunts().await?.iter().filter(|h| !h.by_hand).count();
            }
        }
        let line = |open: Open, waiting, lifted: Option<DateTime<Utc>>| Line { open: open.now, next: open.next, waiting, lifted_until: lifted.filter(|t| *t > Utc::now()) };
        Ok(Now { tickets: line(gate.tickets, tickets, s.hours.tickets.lifted_until), hunts: line(gate.hunts, hunts, s.hours.hunts.lifted_until) })
    }

    /// "Work now", and taking it back.
    pub async fn work_now(&self, purpose: Purpose, on: bool) -> Result<()> {
        let mut s = self.store.settings().await?;
        s.hours.work_now(purpose, on, Utc::now());
        self.store.save_settings(&s).await?;
        self.tell("state", None, None);
        self.nudge();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hunt::tests::{engine, finding, finished, hunting, ticket};
    use crate::tick::Beat;
    use domain::hours::{Hours, WorkHours};
    use domain::{Status, StepKind};
    use std::sync::{Arc, atomic::Ordering};
    use store::work::{End, Start};
    use store::{Attempt, Product};

    /// Chosen hours with none chosen: closed, but not "Never".
    fn closed() -> Hours {
        Hours { when: When::Chosen, ..Hours::default() }
    }

    fn any() -> Hours {
        Hours::default()
    }

    async fn ready(name: &str) -> (Arc<Engine>, Product) {
        let e = engine(name).await;
        e.look_at_sign_in().await.unwrap();
        e.room.store(1, Ordering::Relaxed);
        let p = finished(&e, "APP").await;
        (e, p)
    }

    async fn set(e: &Engine, tickets: Hours, hunts: Hours) {
        let mut s = e.store.settings().await.unwrap();
        s.hours = WorkHours { zone: "Europe/Berlin".into(), tickets, hunts };
        e.store.save_settings(&s).await.unwrap();
    }

    async fn advance(e: &Arc<Engine>) {
        e.advance(&mut Beat::new(0)).await.unwrap();
    }

    async fn steps(e: &Engine, ticket: i64) -> Vec<Attempt> {
        e.store.attempts_of(ticket).await.unwrap()
    }

    async fn status(e: &Engine, ticket: i64) -> Status {
        e.store.ticket(ticket).await.unwrap().status
    }

    /// A build that is running.
    async fn building(e: &Engine, p: &Product, t: i64) -> Attempt {
        e.store.set_status(t, Status::InProgress, None, "mandalia").await.unwrap();
        e.store.start(&Start { product: p.id, plan: None, ticket: Some(t), kind: StepKind::Build, model: Some(domain::Model::Opus), fresh: true }).await.unwrap().unwrap()
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn no_ticket_step_starts_outside_the_ticket_hours() {
        let (e, p) = ready("hours_closed").await;
        set(&e, closed(), any()).await;
        let new = ticket(&e, &p, "Show words").await;
        advance(&e).await;
        assert_eq!((status(&e, new).await, steps(&e, new).await.len()), (Status::Todo, 0));
        // A step that is running is finished, never stopped, and no next one follows it.
        let begun = ticket(&e, &p, "Count words").await;
        let a = building(&e, &p, begun).await;
        advance(&e).await;
        assert_eq!(e.store.running().await.unwrap().iter().map(|x| x.id).collect::<Vec<_>>(), [a.id]);
        e.store.finish(a.id, domain::Outcome::Ok, &End::default()).await.unwrap();
        advance(&e).await;
        assert_eq!((steps(&e, begun).await.len(), status(&e, begun).await), (1, Status::InProgress));
        assert_eq!(e.hours_now(&e.store.settings().await.unwrap()).await.unwrap().tickets.waiting, 2);
        assert_eq!(e.store.problems().await.unwrap().iter().filter(|p| p.fingerprint == "stall").count(), 0);
        // "Work now" lifts the hours, and the same place takes it back.
        e.work_now(Purpose::Tickets, true).await.unwrap();
        advance(&e).await;
        assert_eq!(steps(&e, begun).await.len(), 2);
        e.work_now(Purpose::Tickets, false).await.unwrap();
        assert!(!e.gate(&e.store.settings().await.unwrap()).await.unwrap().tickets_open());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn waiting_for_the_hours_is_no_failed_try() {
        let (e, p) = ready("hours_waiting").await;
        let t = ticket(&e, &p, "Show words").await;
        let a = building(&e, &p, t).await;
        e.store.finish(a.id, domain::Outcome::Ok, &End::default()).await.unwrap();
        set(&e, closed(), any()).await;
        for _ in 0..20 {
            advance(&e).await;
        }
        let tried = steps(&e, t).await;
        assert_eq!((tried.len(), tried[0].outcome), (1, Some(domain::Outcome::Ok)));
        set(&e, any(), any()).await;
        advance(&e).await;
        let tried = steps(&e, t).await;
        assert_eq!(tried.iter().map(|a| a.kind).collect::<Vec<_>>(), [StepKind::Build, StepKind::Check]);
    }

    /// A ticket a hunt filed, the hunt over.
    async fn found(e: &Engine, p: &Product) -> i64 {
        e.start_hunt(p).await.unwrap();
        let a = hunting(e, p).await;
        let filed = e.store.file_hunt(&a, &[(finding("Index the words", "high", "low"), p.id)], &[], &[]).await.unwrap();
        e.store.end_hunt(p.id).await.unwrap();
        filed[0].0
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn the_default_hours_leave_the_order_of_tickets_alone() {
        let (e, p) = ready("hours_default").await;
        let fast = found(&e, &p).await;
        let own = ticket(&e, &p, "Show words").await;
        // Hours untouched: the ticket of a finished hunt ranks higher and starts first, as before there were hours.
        advance(&e).await;
        assert_eq!((status(&e, fast).await, status(&e, own).await), (Status::InProgress, Status::Todo));
        // And of two under way, the older goes on first, hunt or not. On an engine that started no step yet:
        // one it starts here ends in trouble by itself, and its ticket then rests.
        let (e, p) = ready("hours_default_begun").await;
        let fast = found(&e, &p).await;
        let own = ticket(&e, &p, "Show words").await;
        let a = building(&e, &p, fast).await;
        e.store.finish(a.id, domain::Outcome::Ok, &End::default()).await.unwrap();
        e.store.set_status(own, Status::InProgress, None, "mandalia").await.unwrap();
        advance(&e).await;
        assert_eq!((steps(&e, fast).await.len(), steps(&e, own).await.len()), (2, 0));
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn hunt_tickets_follow_the_hunt_hours() {
        let (e, p) = ready("hours_hunt").await;
        let fast = found(&e, &p).await;
        let own = ticket(&e, &p, "Show words").await;
        let open = async |t: i64| e.gate(&e.store.settings().await.unwrap()).await.unwrap().open(t);
        set(&e, any(), closed()).await;
        assert_eq!((open(own).await, open(fast).await), (true, false));
        set(&e, closed(), any()).await;
        assert_eq!((open(own).await, open(fast).await), (false, true));
        // With "Never" they follow the hours for tickets.
        let never = Hours { when: When::Never, ..Hours::default() };
        set(&e, any(), never.clone()).await;
        assert!(open(fast).await);
        set(&e, closed(), never).await;
        assert!(!open(fast).await);
        // While a hunt the person started goes on, its tickets start at any hour, also in a later round.
        set(&e, closed(), closed()).await;
        sqlx::query("update hunts set closed_at = null").execute(&e.store.pool).await.unwrap();
        assert!(open(fast).await);
        e.store.next_round(&e.store.measured_rounds().await.unwrap()[0]).await.unwrap();
        let next = &e.store.open_hunts().await.unwrap()[0];
        assert_eq!((next.round, next.by_hand, open(fast).await), (2, true, true));
        sqlx::query("update hunts set by_hand = false").execute(&e.store.pool).await.unwrap();
        assert!(!open(fast).await);
        // Nor does the next round of a hunt that mandalia started.
        advance(&e).await;
        assert!(e.store.running().await.unwrap().is_empty());
        sqlx::query("update hunts set finished_at = now(), closed_at = now()").execute(&e.store.pool).await.unwrap();
        // In an hour for both, the person's ticket comes first, though the hunt's ranks higher.
        set(&e, any(), any()).await;
        advance(&e).await;
        assert_eq!((status(&e, own).await, status(&e, fast).await), (Status::InProgress, Status::Todo));
        // Begun in the hours for hunts, it does not keep the place when those are over.
        set(&e, closed(), any()).await;
        e.store.set_status(own, Status::Done, Some(domain::Resolution::Dropped), "person").await.unwrap();
        for a in e.store.running().await.unwrap() {
            e.store.finish(a.id, domain::Outcome::Ok, &End::default()).await.unwrap();
        }
        advance(&e).await;
        assert_eq!(status(&e, fast).await, Status::InProgress);
    }
}
