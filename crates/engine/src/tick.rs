//! The loop. Every phase stands alone: one that fails is recorded and the others still run.
use crate::publish::{Place, Publisher};
use crate::steps::{held, written};
use crate::{Engine, locked};
use anyhow::Result;
use chrono::{DateTime, Utc};
use domain::ladder::{self, Next};
use domain::results::{Ask, Choice};
use domain::tickets::{Wait, Want, Work, next_place, ready, waiting};
use domain::*;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::tickets::GiveUp;
use store::work::Start;
use store::{Question, Settings};

struct Beat {
    slow: Instant,
    hourly: Option<Instant>,
    event: i64,
    idle: u32,
}

impl Engine {
    /// Runs until the process ends.
    pub async fn run(self: Arc<Self>) -> Result<()> {
        self.prepare().await?;
        // Tickets that waited since before every one had something to try.
        self.store.complete_waiting().await?;
        self.look_at_sign_in().await?;
        self.restore_github().await?;
        self.tend_github();
        let mut b = Beat { slow: Instant::now(), hourly: None, event: self.store.last_event().await?, idle: 0 };
        for a in self.store.running().await? {
            self.look_after(a, true);
        }
        loop {
            self.beat(&mut b).await;
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(2)) => {}
                () = self.wake.notified() => {}
            }
        }
    }

    async fn beat(self: &Arc<Self>, b: &mut Beat) {
        self.phase("work", self.advance(b)).await;
        self.phase("events", self.follow_events(b)).await;
        if b.slow.elapsed() > Duration::from_secs(10) {
            b.slow = Instant::now();
            self.phase("products", self.watch_products()).await;
            // Also for a release that was missed, and for what an update of mandalia brought.
            self.phase("libraries", self.update_libraries()).await;
            // Before the versions: every ticket is in one.
            self.phase("fields", self.fill_fields(None)).await;
            self.phase("filling", self.fill_next()).await;
            self.phase("versions", self.keep_versions()).await;
            // Looking takes a while, so the loop does not wait for it.
            let e = self.clone();
            tokio::spawn(async move { e.phase("leftovers", e.watch_leftovers()).await });
            self.phase("schedules", self.timers()).await;
            self.phase("tickets", self.housekeeping()).await;
            self.tend_github();
            self.tend_copies();
            // Also after the relay or this program started anew.
            self.reach_changed().await;
        }
        if b.hourly.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
            b.hourly = Some(Instant::now());
            self.phase("sign-in", self.look_at_sign_in()).await;
            self.phase("cleaning", self.clean()).await;
            self.phase("folders", self.catch_up_folders()).await;
            let e = self.clone();
            tokio::spawn(async move { e.phase("backup", e.keep_backups()).await });
        }
    }

    pub(crate) async fn phase(&self, name: &str, work: impl Future<Output = Result<()>>) {
        let key = format!("phase-{name}");
        let r = match work.await {
            Ok(()) => self.store.solved(&key).await,
            Err(why) => {
                eprintln!("{name}: {why:#}");
                self.store.problem(&key, &format!("Something went wrong with {name}: {why:#}"), "mandalia keeps trying. If this stays, restart it.").await
            }
        };
        if let Err(why) = r {
            eprintln!("{name}: {why:#}");
        }
    }

    /// Why no Claude step may start now. None when it may.
    pub(crate) async fn closed(&self, s: &Settings) -> Result<Option<Option<DateTime<Utc>>>> {
        if s.paused || !self.sign_in.status().signed_in {
            return Ok(Some(None));
        }
        let usage = self.store.usage().await?;
        Ok(held(&usage, s, Utc::now()).map(Some))
    }

    pub async fn held_until(&self) -> Result<Option<DateTime<Utc>>> {
        Ok(held(&self.store.usage().await?, &self.store.settings().await?, Utc::now()))
    }

    async fn advance(self: &Arc<Self>, b: &mut Beat) -> Result<()> {
        for q in self.store.overdue_questions().await? {
            self.answer(&q, q.ask.recommended as i32, "mandalia").await?;
        }
        // Older versions asked the person what to do with such a ticket. Nobody has to answer that now.
        for q in self.store.questions().await? {
            if let (QuestionKind::Stuck, Some(t)) = (q.kind, q.ticket_id) {
                self.give_up(t).await?;
            }
        }
        let s = self.store.settings().await?;
        if s.paused {
            return Ok(());
        }
        let closed = self.closed(&s).await?;
        if let Some(Some(until)) = closed {
            self.offer_reserve(&s, until).await?;
        }
        let running = self.store.running().await?;
        // Filling in fields takes no place from building.
        let mut claude = running.iter().filter(|a| a.kind.uses_claude() && a.kind != StepKind::Fill).count();
        let products = self.store.products().await?;
        let room = self.places(&s, products.len());
        let may = |claude: usize| closed.is_none() && claude < room;
        let mut started = 0;

        let (all, edges) = self.store.board().await?;
        // What was begun goes on before anything new starts, oldest first.
        let mut under_way: Vec<i64> = all.values().filter(|t| t.under_way() && t.buildable).map(|t| t.id).collect();
        under_way.sort_unstable();
        for id in under_way {
            if running.iter().any(|a| a.ticket_id == Some(id)) {
                continue;
            }
            if self.step(id, may(claude), &mut claude).await? {
                started += 1;
            }
        }

        // What could take a free place, in the order of the extra places: plans, which a person
        // waits for, then tickets, then sorting what was noticed meanwhile.
        let mut wants: Vec<Want> = vec![];
        for c in &products {
            if let Some(id) = c.plan_id.filter(|id| !running.iter().any(|a| a.plan_id == Some(*id))) {
                wants.push(Want { product: c.product.id, work: Work::Plan(id) });
            }
        }
        let tickets = ready(&all, &edges);
        wants.extend(tickets.iter().map(|t| Want { product: t.product, work: Work::Ticket(t.id) }));
        wants.extend(products.iter().map(|c| Want { product: c.product.id, work: Work::Sort }));
        // The product of every place in use.
        let mut taken: Vec<i64> = all.values().filter(|t| t.under_way()).map(|t| t.product).collect();
        taken.extend(running.iter().filter(|a| a.plan_id.is_some() || a.kind == StepKind::Sort).map(|a| a.product_id));
        // No new ticket while apps leave little memory free. What is being built goes on, above.
        let tight = self.memory_tight(&s);
        let some_ready = !tight && taken.is_empty() && !tickets.is_empty();
        let last = self.store.last_worked().await?;
        while let Some(i) = next_place(&wants, room, &taken, &last) {
            let Want { product, work } = wants.remove(i);
            match work {
                Work::Plan(id) => {
                    if may(claude) && self.plan_next(&self.store.plan(id).await?).await? {
                        claude += 1;
                        started += 1;
                        taken.push(product);
                    }
                }
                Work::Ticket(id) => {
                    // Some tickets begin with the checks, which need no Claude.
                    if tight || !may(claude) && !starts_at_checks(&self.store.ticket(id).await?) {
                        continue;
                    }
                    self.store.set_status(id, Status::InProgress, None, "mandalia").await?;
                    taken.push(product);
                    if self.step(id, may(claude), &mut claude).await? {
                        started += 1;
                    }
                }
                Work::Sort => {
                    let Some(c) = products.iter().find(|c| c.product.id == product) else { continue };
                    let busy = all.values().any(|t| t.product == product && t.under_way()) || tickets.iter().any(|t| t.product == product);
                    if may(claude) && self.sort_next(&c.product, busy).await? {
                        claude += 1;
                        started += 1;
                        taken.push(product);
                    }
                }
            }
        }
        for t in all.values().filter(|t| t.status == Status::Todo) {
            if let Wait::Lost(dep) = waiting(t.id, &all, &edges) {
                self.ask_about_lost(t.id, dep).await?;
            }
        }
        // Ready work, room for it, no reason to wait, and still nothing starts: that must never be silent.
        b.idle = if some_ready && started == 0 && may(claude) { b.idle + 1 } else { 0 };
        if b.idle == 15 {
            self.store.problem("stall", "There is work ready, but it does not start.", "Restart mandalia. If it happens again, tell its maker.").await?;
        } else if b.idle == 0 {
            self.store.solved("stall").await?;
        }
        Ok(())
    }

    /// Does the next thing for one ticket. True when a step was started.
    async fn step(self: &Arc<Self>, id: i64, may: bool, claude: &mut usize) -> Result<bool> {
        let t = self.store.ticket(id).await?;
        let past = self.store.past(&t).await?;
        let next = if starts_at_checks(&t) { ladder::next_update(&past, t.start_rung as usize, written(&self.store.attempts_of(id).await?, &t)) } else { ladder::next(&past, t.start_rung as usize) };
        let (kind, model, fresh) = match next {
            Next::Build { model, fresh } => (StepKind::Build, Some(model), fresh),
            Next::Review => (StepKind::Review, Some(Model::Opus), false),
            Next::Diagnose => (StepKind::Diagnose, Some(Model::Opus), false),
            Next::Check => (StepKind::Check, None, false),
            Next::Merge => (StepKind::Merge, None, false),
            Next::Release => (StepKind::Release, None, false),
            Next::Finished => {
                self.store.set_status(id, Status::Done, Some(Resolution::Done), "mandalia").await?;
                self.store.close_epics().await?;
                self.tell("tickets", Some(t.product_id), Some(id));
                self.nudge();
                return Ok(false);
            }
            Next::GiveUp => {
                self.give_up(id).await?;
                return Ok(false);
            }
        };
        let status = if matches!(kind, StepKind::Review | StepKind::Merge | StepKind::Release) { Status::InReview } else { Status::InProgress };
        self.store.set_status(id, status, None, "mandalia").await?;
        if kind.uses_claude() && !may {
            return Ok(false);
        }
        let model = match model {
            Some(m) => Some(self.usable(m).await?),
            None => None,
        };
        let ok = self.begin(Start { product: t.product_id, plan: None, ticket: Some(id), kind, model, fresh }).await?;
        if ok && kind.uses_claude() {
            *claude += 1;
        }
        Ok(ok)
    }

    // ---- questions -------------------------------------------------------------------------

    /// Every try failed. The ticket is made simpler once, and set aside when that fails too.
    async fn give_up(&self, id: i64) -> Result<()> {
        let t = self.store.ticket(id).await?;
        let last = self.store.attempts_of(id).await?.into_iter().rev().find(|a| a.outcome == Some(Outcome::Work)).and_then(|a| a.detail);
        let last = last.map(|l| format!("\n\nThe last problem was:\n{}", crate::run::tail(&l, 400))).unwrap_or_default();
        let waited_for = if t.labels.iter().any(|l| l == ladder::REPAIRS_MAIN) { " Other work waits for this repair and goes on once it is done." } else { "" };
        let mut give = GiveUp {
            at_once: false,
            body: format!(
                "{}\n\nThis is now a simpler version: several full tries failed. Build the smallest version that is still useful, and leave the hard part out. Say in `plain_summary` what was left out.",
                t.body
            ),
            criteria: vec![results::Criterion { kind: CriterionKind::Screen, text: format!("A simpler version of \"{}\" works and is useful.", t.title), run: None }],
            simpler: format!("Several different ways to build this did not work, so mandalia is now trying a simpler version of it. You do not need to do anything.{last}"),
            aside: format!(
                "\"{}\" does not work yet, so it is set aside.\n\nWhat was tried: several ways of building it, and a simpler version. None of them passed.{last}\n\nMove it to To do to try again.{waited_for}",
                t.title
            ),
        };
        if let Some(library) = &t.takes {
            // A smaller version of it would cost the product something it has now.
            let name = self.library_name(library).await?;
            give.at_once = true;
            let p = self.store.product_by_id(t.product_id).await?;
            give.aside = crate::libraries::set_aside(&name, self.update_landed(&t, &p, library).await?, &last);
        }
        self.store.give_up(id, &give).await?;
        self.tell("state", Some(t.product_id), Some(id));
        self.tell("tickets", Some(t.product_id), Some(id));
        self.nudge();
        Ok(())
    }

    async fn ask_about_lost(&self, id: i64, dep: i64) -> Result<()> {
        let (t, d) = (self.store.ticket(id).await?, self.store.ticket(dep).await?);
        let ask = Ask {
            text: format!("\"{}\" was waiting for \"{}\", which was dropped. What should happen to it?", t.title, d.title),
            options: vec![choice("Build it anyway", "It no longer waits, and Claude works around the missing part."), choice("Drop it too", "This part is left out as well.")],
            recommended: 0,
            drops: None,
            adds: None,
        };
        self.store.ask(id, QuestionKind::Dependency, &ask, "").await?;
        self.tell("state", Some(t.product_id), Some(id));
        Ok(())
    }

    async fn offer_reserve(&self, s: &Settings, until: DateTime<Utc>) -> Result<()> {
        let at_limit = self.store.usage().await?.iter().any(|u| u.used >= 1.0);
        if at_limit || s.reserve_percent == 0 {
            return Ok(());
        }
        let ask = Ask {
            text: format!("Building has used its share of your Claude plan. {}% is kept free for you. What should happen?", s.reserve_percent),
            options: vec![
                choice("Wait", "Building goes on by itself when your plan's limit resets."),
                choice("Use the rest now", "Building goes on at once. You may reach your limit in your own chats."),
            ],
            recommended: 0,
            drops: None,
            adds: None,
        };
        self.store.usage_question(&ask, until).await?;
        self.tell("state", None, None);
        Ok(())
    }

    /// Every answer does something.
    pub async fn answer(self: &Arc<Self>, q: &Question, option: i32, actor: &str) -> Result<()> {
        if option < 0 || option as usize >= q.ask.options.len() {
            return store::refuse("bad_option", "That is not one of the answers.");
        }
        // Only the person can let a product reach one more site.
        if let (QuestionKind::Choice, Some(t), Some(p), Some(adds)) = (q.kind, q.ticket_id, q.product_id, &q.ask.adds)
            && actor == "person"
            && adds.option == option as usize
        {
            let before = self.store.product_by_id(p).await?;
            self.store.answer_adding(q, t, option, actor).await.inspect_err(|_| self.tell("state", q.product_id, None))?;
            self.reach_grown(before).await;
            self.tell("state", q.product_id, q.ticket_id);
            self.tell("tickets", q.product_id, q.ticket_id);
            self.nudge();
            return Ok(());
        }
        if let (QuestionKind::Github, Some(p)) = (q.kind, q.product_id) {
            self.may_answer_github(p, option).await?;
        }
        // Read and take the place first: a yes must not be used up and then not done.
        let publish = match q.product_id {
            Some(id) if publishes(q.kind, option) => Some(self.store.product_by_id(id).await?),
            _ => None,
        };
        let place = match &publish {
            Some(p) => place_for(&self.publisher, q.kind, option, &p.name)?,
            None => None,
        };
        // Someone may have looked while the place was taken, so they are told to look again.
        self.store.mark_answered(q.id, option, actor).await.inspect_err(|_| self.tell("state", q.product_id, None))?;
        match (q.kind, q.ticket_id, option) {
            (QuestionKind::Choice, Some(t), n) if q.ask.drops == Some(n as usize) => self.store.set_status(t, Status::Done, Some(Resolution::Dropped), actor).await?,
            (QuestionKind::Choice, Some(t), _) => self.store.resume(t, 0, false).await?,
            // Answered in the moment before it was settled. Its third answer drops the ticket, below.
            (QuestionKind::Stuck, Some(t), 0 | 1) => self.give_up(t).await?,
            (QuestionKind::Dependency, Some(t), 0) => {
                for l in self.store.links(t).await?.into_iter().filter(|l| l.kind == LinkKind::DependsOn && l.outgoing) {
                    let d = self.store.ticket_by_key(&l.key).await?;
                    if d.resolution.is_some_and(|r| r != Resolution::Done) {
                        self.store.unlink(t, d.id, LinkKind::DependsOn, actor).await?;
                    }
                }
                self.store.resume(t, 0, false).await?;
            }
            (QuestionKind::Stuck | QuestionKind::Dependency, Some(t), _) => {
                self.stop_ticket(t).await?;
                self.store.set_status(t, Status::Done, Some(Resolution::Dropped), actor).await?;
            }
            (QuestionKind::Usage, _, 1) => {
                let mut s = self.store.settings().await?;
                s.use_reserve_until = q.default_at;
                self.store.save_settings(&s).await?;
            }
            (QuestionKind::Publish | QuestionKind::PublishNew, _, 0) => {
                if let (Some(place), Some(p)) = (place, publish) {
                    let p = if q.kind == QuestionKind::PublishNew { crate::artifact::without_old_page(&p) } else { p };
                    self.publish_in(place, &p);
                }
            }
            (QuestionKind::Github, _, n) => {
                if let Some(p) = q.product_id {
                    self.answer_github(p, n).await?;
                }
            }
            (QuestionKind::Usage | QuestionKind::Publish | QuestionKind::PublishNew | QuestionKind::Choice | QuestionKind::Stuck | QuestionKind::Dependency, _, _) => {}
        }
        self.tell("state", q.product_id, q.ticket_id);
        self.tell("tickets", q.product_id, q.ticket_id);
        self.nudge();
        Ok(())
    }

    // ---- the rest --------------------------------------------------------------------------

    async fn follow_events(&self, b: &mut Beat) -> Result<()> {
        let news = self.store.events_after(b.event).await?;
        if let Some(last) = news.last() {
            b.event = last.id;
            self.apply_rules(&news).await?;
            // However a ticket was made or changed, it left an event.
            let touched: HashSet<i64> = news.iter().filter(|e| e.ticket_id.is_some()).filter_map(|e| e.product_id).collect();
            if !touched.is_empty() {
                self.fill_fields(Some(&touched)).await?;
            }
        }
        Ok(())
    }

    async fn housekeeping(&self) -> Result<()> {
        self.store.close_epics().await?;
        for id in self.store.overdue().await? {
            let t = self.store.ticket(id).await?;
            self.store.note(Some(t.product_id), Some(id), "mandalia", "ticket.overdue", serde_json::json!({})).await?;
        }
        for m in self.store.told_milestones().await? {
            self.store.note(Some(m.product_id), None, "mandalia", "milestone.ready", serde_json::json!({ "name": m.name, "try_it": m.try_it })).await?;
            self.tell("state", Some(m.product_id), None);
        }
        Ok(())
    }

    /// Removes what nothing needs any more.
    async fn clean(&self) -> Result<()> {
        let wanted: HashSet<String> = self.store.running().await?.iter().map(|a| self.step_name(a.id)).collect();
        for c in self.docker.list("step").await? {
            if !wanted.contains(&c.name) {
                self.docker.remove(&c.name).await;
                self.docker.drop_network(&c.name, &[&format!("{}-relay", self.config.name), &format!("{}-engine", self.config.name)]).await;
            }
        }
        let attempts: Vec<String> = self.store.running().await?.iter().map(|a| format!("{}-beside-{}-", self.config.name, a.id)).collect();
        for c in self.docker.list("beside").await? {
            if !attempts.iter().any(|a| c.name.starts_with(a)) {
                self.remove_beside(&c.name).await;
            }
        }
        for c in self.docker.list("helper").await?.into_iter().filter(|c| !c.running) {
            self.docker.remove(&c.name).await;
        }
        let mut keep = HashSet::new();
        let mut open = HashSet::new();
        for c in self.store.products().await? {
            let p = c.product;
            let repo = self.repo(&p.slug);
            let live = self.store.tickets(&store::tickets::Filter { product: Some(p.key.clone()), ..Default::default() }).await?;
            let commits = [p.main_commit.clone(), p.released_commit.clone()].into_iter().chain(live.iter().filter(|t| t.status != Status::Done).map(|t| t.branch_commit.clone())).flatten();
            for commit in commits {
                if let Some(tree) = crate::git::rev(&repo, &format!("{commit}^{{tree}}")).await? {
                    keep.insert(tree);
                }
            }
            let unfinished = live.iter().filter(|t| t.status != Status::Done);
            open.extend(unfinished.flat_map(|t| crate::steps::names(&p, t)).map(|name| (p.slug.clone(), name)));
        }
        if !locked(&self.live).is_empty() {
            return Ok(());
        }
        let mut d = tokio::fs::read_dir(self.config.data.join("trees")).await?;
        while let Some(f) = d.next_entry().await? {
            if !keep.contains(&*f.file_name().to_string_lossy()) {
                let _ = tokio::fs::remove_dir_all(f.path()).await;
            }
        }
        let mut d = tokio::fs::read_dir(self.config.data.join("work")).await?;
        while let Some(p) = d.next_entry().await? {
            let mut inner = tokio::fs::read_dir(p.path()).await?;
            while let Some(t) = inner.next_entry().await? {
                if !open.contains(&(p.file_name().to_string_lossy().into_owned(), t.file_name().to_string_lossy().into_owned())) {
                    let _ = tokio::fs::remove_dir_all(t.path()).await;
                }
            }
        }
        Ok(())
    }
}

/// Whether nothing is written for this ticket until its checks fail.
fn starts_at_checks(t: &store::Ticket) -> bool {
    t.takes.is_some() || t.labels.iter().any(|l| l == ladder::FROM_GITHUB)
}

/// Whether this answer is a yes to publishing.
fn publishes(kind: QuestionKind, option: i32) -> bool {
    matches!(kind, QuestionKind::Publish | QuestionKind::PublishNew) && option == 0
}

/// The place for what this answer publishes, if it publishes. Refused while something else is
/// being published, so that the question stays open.
fn place_for<'a>(publisher: &'a Publisher, kind: QuestionKind, option: i32, product: &str) -> Result<Option<Place<'a>>> {
    if !publishes(kind, option) {
        return Ok(None);
    }
    match publisher.take(product) {
        Some(place) => Ok(Some(place)),
        None => store::refuse("busy", "Something is being published now. Answer again when that is finished."),
    }
}

fn choice(label: &str, effect: &str) -> Choice {
    Choice { label: label.into(), effect: effect.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_to_publishing_is_refused_while_something_is_published() {
        use QuestionKind::{Choice, Dependency, Publish, PublishNew, Stuck, Usage};
        let free = Publisher::default();
        for kind in [Publish, PublishNew] {
            assert!(matches!(place_for(&free, kind, 0, "Tips"), Ok(Some(_))), "{kind:?}");
        }
        let busy = Publisher::default();
        let _held = busy.take("Bakery");
        for kind in [Publish, PublishNew] {
            let why = place_for(&busy, kind, 0, "Tips").err().and_then(|e| e.downcast::<store::Refused>().ok()).unwrap();
            assert_eq!((why.code, why.message.as_str()), ("busy", "Something is being published now. Answer again when that is finished."));
            assert!(matches!(place_for(&busy, kind, 1, "Tips"), Ok(None)), "Not now, {kind:?}");
        }
        for kind in [Choice, Dependency, Stuck, Usage] {
            assert!(matches!(place_for(&busy, kind, 0, "Tips"), Ok(None)), "{kind:?}");
        }
        assert_eq!(busy.now().unwrap().product, "Bakery");
    }
}
