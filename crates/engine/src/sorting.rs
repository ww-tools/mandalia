//! The backlog empties itself: what was noticed while building is sorted, and what can be done is done.
use crate::brief::{self, fill};
use crate::steps::{Done, Said, own, path};
use crate::{Engine, git::must, run::tail};
use anyhow::Result;
use chrono::{Duration, Utc};
use domain::results::{Answer, SortAnswer, Sorted, Verdict};
use domain::*;
use serde_json::json;
use std::{collections::HashSet, sync::Arc};
use store::{Attempt, Product, Ticket, work::Start};

/// This many are worth a look of their own while other tickets are still being built.
const ENOUGH: usize = 5;

impl Engine {
    /// Starts sorting a product's backlog when there is something to sort. True when a step was started.
    pub(crate) async fn sort_next(self: &Arc<Self>, p: &Product, busy: bool) -> Result<bool> {
        let waiting = self.store.unsorted(p.id).await?.len();
        // Looked at together, repeats are seen and each look costs less.
        if waiting == 0 || p.main_commit.is_none() || (busy && waiting < ENOUGH) {
            return Ok(false);
        }
        let earlier = self.store.steps_of(p.id, StepKind::Sort).await?;
        if earlier.last().is_some_and(|a| a.state == AttemptState::Running) {
            return Ok(false);
        }
        if rests(&earlier) {
            return Ok(false);
        }
        let failures = since_it_worked(&earlier).filter(|a| a.outcome == Some(Outcome::Work) && !a.returned).count();
        let model = self.usable(if failures > 0 { Model::Fable } else { Model::Opus }).await?;
        self.begin(Start { product: p.id, plan: None, ticket: None, kind: StepKind::Sort, model: Some(model), fresh: false }).await
    }

    pub(crate) async fn sort_step(&self, a: &Attempt, adopted: bool) -> Result<Done> {
        let p = self.store.product_by_id(a.product_id).await?;
        let earlier = self.store.steps_of(p.id, StepKind::Sort).await?;
        let list = self.run_dir(a.id).join("in/waiting.json");
        if !(adopted && self.docker.exists(&self.step_name(a.id)).await?) {
            self.folders(a).await?;
            self.plan_files(a, &p).await?;
            let dir = self.run_dir(a.id).join("product");
            must(&self.config.data, &["clone", "-q", "--no-hardlinks", "-b", "main", path(&self.repo(p.home()))?, path(&dir)?]).await?;
            own(&dir).await?;
            let waiting = self.store.unsorted(p.id).await?;
            if waiting.is_empty() {
                return Ok(Done::ok());
            }
            self.put(a, "waiting.json", &serde_json::to_string_pretty(&waiting.iter().map(|t| json!({ "ticket": t.key, "title": t.title, "body": t.body })).collect::<Vec<_>>())?).await?;
            self.put(a, "tickets.md", &self.ticket_list(&p).await?).await?;
            let rules = SortAnswer::rules(&brief::names(&p.sources)) + &self.store.known(p.id).await?.rules(true);
            let text = fill(brief::SORT, &[("name", &p.name), ("slug", &p.slug), ("rules", &rules)]) + &brief::data(&p.sources);
            let asked: String = waiting.iter().map(|t| format!("{}\n{}\n", t.title, t.body)).collect();
            let used = self.used_notes(a, &p, &self.uses_at(&p, p.main_commit.as_deref()).await, &asked, false).await?;
            self.put(a, "brief.md", &(text + &used + &Self::handed_back(&earlier, StepKind::Sort))).await?;
        }
        let asked: Vec<serde_json::Value> = serde_json::from_str(&tokio::fs::read_to_string(&list).await?)?;
        let mut names = vec![];
        for k in asked.iter().filter_map(|x| x["ticket"].as_str()) {
            names.push(self.store.current_key(k).await);
        }
        let asked: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut items = match self.ask_claude::<SortAnswer>(a, adopted, &format!("runs/{}/product", a.id), true, asked.len()).await? {
            Said::Done(d) => return Ok(d),
            Said::Answer(r) => r.items,
        };
        // A key written the way it was before means the same ticket.
        for i in &mut items {
            i.ticket = self.store.current_key(&i.ticket).await;
            for k in i.into.iter_mut().chain(&mut i.depends_on) {
                *k = self.store.current_key(k).await;
            }
        }
        let known = self.store.tickets(&store::tickets::Filter { product: Some(p.key.clone()), ..Default::default() }).await?;
        let wrong = misfits(&items, &asked, &known);
        if !wrong.is_empty() {
            let mut d = Done::work("answer", format!("The answer broke these rules: {}", wrong.join(" ")));
            d.end.returned = !earlier.iter().rev().find(|x| x.id < a.id).is_some_and(|x| x.returned);
            return Ok(d);
        }
        self.store.apply_sorting(a, &items).await?;
        self.store.solved(&problem(&p)).await?;
        self.tell("state", Some(p.id), None);
        Ok(Done::ok())
    }

    /// Says so when sorting failed often enough to rest for hours.
    pub(crate) async fn sorting_failed(&self, a: &Attempt, detail: &str) -> Result<()> {
        let n =
            self.store.steps_of(a.product_id, StepKind::Sort).await?.iter().rev().take_while(|x| x.outcome != Some(Outcome::Ok)).filter(|x| x.outcome == Some(Outcome::Work) && !x.returned).count();
        if n < 3 {
            return Ok(());
        }
        let p = self.store.product_by_id(a.product_id).await?;
        let what = format!("The backlog of {} could not be sorted: {}", p.name, tail(detail, 300));
        self.store.problem(&problem(&p), &what, "mandalia tries again in a few hours. You can move tickets to To do yourself.").await
    }

    /// One line for each ticket of a product.
    pub(crate) async fn ticket_list(&self, p: &Product) -> Result<String> {
        let all = self.store.tickets(&store::tickets::Filter { product: Some(p.key.clone()), ..Default::default() }).await?;
        Ok(all.iter().map(|o| format!("- {} ({}): {}\n", o.key, domain::tickets::plain(o.status), o.title)).collect())
    }
}

/// The tries since the last that worked, the latest first. `earlier` is oldest first.
fn since_it_worked(earlier: &[Attempt]) -> impl Iterator<Item = &Attempt> {
    earlier.iter().rev().take_while(|a| a.outcome != Some(Outcome::Ok))
}

/// Whether a step that failed waits a while before its next try.
pub(crate) fn rests(earlier: &[Attempt]) -> bool {
    let failures = since_it_worked(earlier).filter(|a| a.outcome == Some(Outcome::Work) && !a.returned).count();
    let trouble = since_it_worked(earlier).take_while(|a| a.outcome == Some(Outcome::Environment)).count();
    let rest = if failures >= 3 {
        Duration::hours(6)
    } else if trouble > 0 {
        Duration::seconds(domain::ladder::backoff(trouble - 1))
    } else {
        Duration::zero()
    };
    since_it_worked(earlier).next().and_then(|a| a.finished_at).is_some_and(|t| Utc::now() - t < rest)
}

fn problem(p: &Product) -> String {
    format!("sorting-{}", p.id)
}

/// What is wrong with an answer, given the tickets there are.
fn misfits(items: &[Sorted], asked: &[&str], known: &[Ticket]) -> Vec<String> {
    let mut o = vec![];
    let verdict = |k: &str| items.iter().find(|i| i.ticket == k).map(|i| i.verdict);
    let mut seen = HashSet::new();
    for i in items {
        if !asked.contains(&i.ticket.as_str()) {
            o.push(format!("{} is not in /in/waiting.json.", i.ticket));
        }
        if !seen.insert(&i.ticket) {
            o.push(format!("{} is there twice.", i.ticket));
        }
        for k in i.into.iter().chain(&i.depends_on) {
            let dropped = known.iter().find(|t| t.key == *k).is_none_or(|t| t.resolution.is_some_and(|r| r != Resolution::Done));
            let aside = i.depends_on.contains(k) && known.iter().any(|t| t.key == *k && t.parked && t.status == Status::Backlog);
            if *k == i.ticket || dropped || aside || matches!(verdict(k), Some(Verdict::Same | Verdict::Drop)) {
                o.push(format!("{} points to {k}, which is not a ticket that is or will be built.", i.ticket));
            }
        }
    }
    for k in asked.iter().filter(|k| verdict(k).is_none()) {
        o.push(format!("{k} is missing."));
    }
    let edges: Vec<(&str, &str)> = items.iter().flat_map(|i| i.depends_on.iter().map(|d| (i.ticket.as_str(), d.as_str()))).collect();
    let mut left = edges;
    loop {
        let waits: HashSet<&str> = left.iter().map(|e| e.0).collect();
        let before = left.len();
        left.retain(|(_, d)| waits.contains(d));
        if left.len() == before {
            break;
        }
    }
    if !left.is_empty() {
        o.push("Some tickets wait for each other in `depends_on`.".into());
    }
    o
}
