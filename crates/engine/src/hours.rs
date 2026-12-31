//! What the work hours hold back. The one place that asks, for starts and for what goes on.
use crate::Engine;
use anyhow::Result;
use chrono::{DateTime, Utc};
use domain::StepKind;
use domain::hours::{self, Open, Purpose, When};
use std::collections::{HashMap, HashSet};
use store::Settings;

pub(crate) struct Gate {
    tickets: Open,
    pub hunts: Open,
    /// Whether a round of a hunt mandalia started may begin.
    pub rounds: bool,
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
            rounds: hours::round_may_begin(&h.hunts, &h.zone, now),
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
            // With "Never" none waits: the next beat stops it. Nor does one that is being measured.
            if !gate.hunts.now && !gate.never {
                let measured = |product| running.iter().any(|a| a.kind == StepKind::Hunt && a.product_id == product);
                hunts += self.store.open_hunts().await?.iter().filter(|h| !h.by_hand && !h.stopped && !measured(h.product_id)).count();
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
    use domain::Status;
    use domain::hours::{Hours, WorkHours};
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
        // These are about tickets: no hunt of mandalia's own takes the place.
        e.store.set_hunts_itself(p.id, false).await.unwrap();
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

    /// As `ready`, and no step that is started does anything: each runs until the test ends it,
    /// where one would otherwise end in trouble by itself at any moment.
    async fn held(name: &str) -> (Arc<Engine>, Product) {
        let (e, p) = ready(name).await;
        crate::locked(&e.live).extend(1..100);
        e.store.set_hunts_itself(p.id, true).await.unwrap();
        (e, p)
    }

    /// The products with a hunt going on that mandalia started, oldest round first.
    async fn own(e: &Engine) -> Vec<i64> {
        e.store.own_hunts().await.unwrap().iter().map(|h| h.product_id).collect()
    }

    /// Ends the running steps and the hunts, the hunt of each product that many days ago.
    async fn hunted(e: &Engine, p: &Product, days: i32) {
        for a in e.store.running().await.unwrap() {
            e.store.finish(a.id, domain::Outcome::Ok, &End::default()).await.unwrap();
        }
        let sql = "update hunts set finished_at = now(), closed_at = now() - make_interval(days => $2), running = (select released_commit from products where id = $1) where product_id = $1";
        if sqlx::query(sql).bind(p.id).bind(days).execute(&e.store.pool).await.unwrap().rows_affected() == 0 {
            e.store.start_hunt(p.id, false).await.unwrap();
            sqlx::query(sql).bind(p.id).bind(days).execute(&e.store.pool).await.unwrap();
        }
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_hunt_starts_by_itself_in_its_hours() {
        let (e, p) = held("hunt_itself").await;
        // "Never", which everyone has, and hours that are not now.
        advance(&e).await;
        set(&e, any(), Hours { when: When::Never, ..Hours::default() }).await;
        advance(&e).await;
        set(&e, any(), closed()).await;
        advance(&e).await;
        assert!(own(&e).await.is_empty() && e.store.running().await.unwrap().is_empty());
        // Nor during a pause.
        set(&e, any(), any()).await;
        let mut s = e.store.settings().await.unwrap();
        s.paused = true;
        e.store.save_settings(&s).await.unwrap();
        advance(&e).await;
        assert!(own(&e).await.is_empty());
        s.paused = false;
        e.store.save_settings(&s).await.unwrap();
        advance(&e).await;
        assert_eq!(own(&e).await, [p.id]);
        let running = e.store.running().await.unwrap();
        assert_eq!(running.iter().map(|a| (a.kind, a.product_id)).collect::<Vec<_>>(), [(StepKind::Hunt, p.id)]);
        assert!(e.store.products().await.unwrap()[0].hunting);
        // Taken out, its hunt stops and no new one follows.
        e.hunts_itself(&p, false).await.unwrap();
        hunted(&e, &p, 30).await;
        e.store.released(p.id, "c1", false).await.unwrap();
        advance(&e).await;
        assert!(own(&e).await.is_empty());
        e.hunts_itself(&p, true).await.unwrap();
        advance(&e).await;
        assert_eq!(own(&e).await, [p.id]);
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn the_product_hunted_longest_ago_is_next() {
        let (e, old) = held("hunt_next").await;
        let (older, never) = (finished(&e, "TWO").await, finished(&e, "NEW").await);
        crate::hunt::tests::product(&e, "RAW").await;
        for p in [&old, &older] {
            e.store.released(p.id, "c1", false).await.unwrap();
        }
        hunted(&e, &old, 10).await;
        hunted(&e, &older, 20).await;
        let next = async || e.store.next_to_hunt(0).await.unwrap();
        // One never hunted comes first, one without a finished version not at all.
        assert_eq!(next().await, Some(never.id));
        hunted(&e, &never, 6).await;
        // Nothing changed in either since its hunt.
        assert_eq!(next().await, None);
        for p in [&old, &older, &never] {
            e.store.released(p.id, "c2", false).await.unwrap();
        }
        // The oldest, and not the one hunted less than 7 days ago.
        assert_eq!(next().await, Some(older.id));
        e.store.released(older.id, "c1", false).await.unwrap();
        assert_eq!(next().await, Some(old.id));
        // mandalia itself changes with its finished versions, those from before its hunt aside.
        sqlx::query("update releases set released_at = now() - interval '30 days'").execute(&e.store.pool).await.unwrap();
        assert_eq!(e.store.next_to_hunt(older.id).await.unwrap(), Some(old.id));
        e.store.finished_through(older.id, "0.2.0", &[]).await.unwrap();
        sqlx::query("update releases set released_at = now() - interval '1 day' where product_id = $1 and name = '0.2.0'").bind(older.id).execute(&e.store.pool).await.unwrap();
        assert_eq!(e.store.next_to_hunt(older.id).await.unwrap(), Some(older.id));
        set(&e, any(), any()).await;
        advance(&e).await;
        assert_eq!(own(&e).await, [old.id]);
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn an_unfinished_hunt_goes_on_in_the_next_hours() {
        let (e, p) = held("hunt_goes_on").await;
        let other = finished(&e, "TWO").await;
        set(&e, closed(), any()).await;
        advance(&e).await;
        assert_eq!(own(&e).await, [p.id]);
        // Its first round finds something, whose ticket is built. The hours end before the next round.
        let a = e.store.running().await.unwrap().remove(0);
        let filed = e.store.file_hunt(&a, &[(finding("Index the words", "high", "low"), p.id)], &[], &[]).await.unwrap();
        set(&e, closed(), closed()).await;
        e.store.set_status(filed[0].0, Status::Done, Some(domain::Resolution::Done), "mandalia").await.unwrap();
        advance(&e).await;
        let rounds = async || e.store.own_hunts().await.unwrap().iter().map(|h| (h.product_id, h.round)).collect::<Vec<_>>();
        assert_eq!(rounds().await, [(p.id, 2)]);
        assert!(e.store.running().await.unwrap().is_empty());
        set(&e, closed(), any()).await;
        advance(&e).await;
        assert_eq!(rounds().await, [(p.id, 2)]);
        assert_eq!(e.store.running().await.unwrap().iter().map(|a| a.product_id).collect::<Vec<_>>(), [p.id]);
        // A round that failed rests, and holds up no other product meanwhile.
        let a = e.store.running().await.unwrap().remove(0);
        e.store.finish(a.id, domain::Outcome::Environment, &End::default()).await.unwrap();
        advance(&e).await;
        assert_eq!(own(&e).await, [p.id, other.id]);
        assert_eq!(e.store.running().await.unwrap().iter().map(|a| a.product_id).collect::<Vec<_>>(), [other.id]);
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn ready_tickets_do_not_hold_up_a_hunt_in_its_own_hours() {
        let (e, p) = held("hunt_beside_ready").await;
        set(&e, closed(), any()).await;
        let waiting = ticket(&e, &p, "Show words").await;
        advance(&e).await;
        let a = e.store.running().await.unwrap().remove(0);
        assert_eq!((a.kind, status(&e, waiting).await), (StepKind::Hunt, Status::Todo));
        e.store.file_hunt(&a, &[], &[], &[]).await.unwrap();
        // Nor its next round, which would let the ticket go first were tickets open.
        advance(&e).await;
        assert_eq!(e.store.running().await.unwrap().iter().map(|a| a.kind).collect::<Vec<_>>(), [StepKind::Hunt]);
        assert_eq!((e.store.own_hunts().await.unwrap()[0].round, status(&e, waiting).await), (2, Status::Todo));
    }

    /// mandalia's own hunt of the product, its first round filed, waiting for hours that are not now.
    async fn waiting_own_hunt(name: &str) -> (Arc<Engine>, Product) {
        let (e, p) = held(name).await;
        set(&e, any(), any()).await;
        advance(&e).await;
        let a = e.store.running().await.unwrap().remove(0);
        e.store.file_hunt(&a, &[], &[], &[]).await.unwrap();
        set(&e, any(), closed()).await;
        advance(&e).await;
        assert!(e.store.running().await.unwrap().is_empty());
        (e, p)
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_hunt_started_by_hand_takes_over_the_one_that_waits_for_its_hours() {
        let (e, p) = waiting_own_hunt("hunt_taken_over").await;
        e.start_hunt(&p).await.unwrap();
        advance(&e).await;
        assert_eq!(e.store.running().await.unwrap().iter().map(|a| a.kind).collect::<Vec<_>>(), [StepKind::Hunt]);
        // It goes on where it was, as the person's now, and a second start is one too many.
        assert!(own(&e).await.is_empty());
        let open = e.store.open_hunts().await.unwrap();
        assert_eq!(open.iter().map(|h| (h.round, h.by_hand)).collect::<Vec<_>>(), [(2, true)]);
        assert!(e.start_hunt(&p).await.is_err());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn never_ends_the_unfinished_hunt_mandalia_started() {
        let never = Hours { when: When::Never, ..Hours::default() };
        let (e, p) = waiting_own_hunt("hunt_never").await;
        set(&e, any(), never.clone()).await;
        // Nothing is said to wait, also before the next beat.
        let waiting = async || e.hours_now(&e.store.settings().await.unwrap()).await.unwrap().hunts.waiting;
        assert_eq!(waiting().await, 0);
        advance(&e).await;
        assert!(e.store.open_hunts().await.unwrap().is_empty() && e.store.measured_rounds().await.unwrap().is_empty());
        e.start_hunt(&p).await.unwrap();
        advance(&e).await;
        assert_eq!(e.store.running().await.unwrap().len(), 1);
        // A round that is being measured is finished, and no next one follows it.
        let (e, _) = held("hunt_never_running").await;
        set(&e, any(), any()).await;
        advance(&e).await;
        set(&e, any(), never).await;
        advance(&e).await;
        let a = e.store.running().await.unwrap().remove(0);
        e.store.file_hunt(&a, &[], &[], &[]).await.unwrap();
        advance(&e).await;
        assert!(e.store.open_hunts().await.unwrap().is_empty() && e.store.measured_rounds().await.unwrap().is_empty());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_removed_product_takes_its_hunt_along() {
        let (e, p) = waiting_own_hunt("hunt_removed").await;
        let other = finished(&e, "TWO").await;
        let waiting = async || e.hours_now(&e.store.settings().await.unwrap()).await.unwrap().hunts.waiting;
        assert_eq!(waiting().await, 1);
        e.remove_product(&p).await.unwrap();
        // Outside the hours nothing is said to wait, and in them the next product has its turn at once.
        assert_eq!(waiting().await, 0);
        set(&e, any(), any()).await;
        advance(&e).await;
        assert_eq!(e.store.running().await.unwrap().iter().map(|a| a.product_id).collect::<Vec<_>>(), [other.id]);
        // Removed while its round is measured, by hand or not: no row stays open that a reader could meet.
        e.start_hunt(&other).await.unwrap();
        e.store.problem(&crate::hunt::problem(other.id), "It did not finish.", "").await.unwrap();
        e.remove_product(&other).await.unwrap();
        let open: i64 = sqlx::query_scalar("select count(*) from hunts where closed_at is null or finished_at is null").fetch_one(&e.store.pool).await.unwrap();
        assert_eq!((open, e.store.running().await.unwrap().len()), (0, 0));
        assert!(e.store.problems().await.unwrap().iter().all(|x| !x.fingerprint.starts_with("hunt-")));
        // One that began in the very moment of the removal counts for nothing either.
        e.store.start_hunt(p.id, false).await.unwrap();
        assert!(e.store.open_hunts().await.unwrap().is_empty() && own(&e).await.is_empty());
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
