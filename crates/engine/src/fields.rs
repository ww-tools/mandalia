//! Every ticket gets every field: code fills what it can at once, and a small Claude step judges
//! the rest, several tickets together. Neither starts, stops, moves or reorders a ticket, and no
//! ticket waits for either.
use crate::brief::{self, fill};
use crate::steps::{Done, Said, own, path};
use crate::{Engine, git::must, products::is_own_way, sorting::rests};
use anyhow::Result;
use domain::results::{Answer, FillAnswer, Filling};
use domain::{fields::Field, *};
use serde_json::json;
use std::{collections::HashSet, sync::Arc};
use store::{Attempt, Product, ProductCard, Ticket, fields::Judged, tickets::Filter, work::Start};

impl Engine {
    /// What code can fill in, for all products or those of `only`.
    pub(crate) async fn fill_fields(&self, only: Option<&HashSet<i64>>) -> Result<()> {
        let products = self.store.products().await?;
        let room = self.places(&self.store.settings().await?, products.len());
        // A product's share of the places, for how soon its tickets will be done.
        let share = (room / products.iter().filter(|c| c.open > 0).count().max(1)).max(1);
        for c in products.iter().filter(|c| only.is_none_or(|o| o.contains(&c.product.id))) {
            if c.product.main_commit.is_some() && is_own_way(&self.repo(c.product.home())).await? {
                self.finish_own(&c.product, env!("CARGO_PKG_VERSION")).await?;
            }
            if self.store.settle(c.product.id, share).await? {
                self.tell("tickets", Some(c.product.id), None);
            }
        }
        Ok(())
    }

    /// mandalia's versions are made outside it. The running one is finished once main holds the commit
    /// that made it, and it brings what lies before that commit: no ticket says it is in use too early.
    pub(crate) async fn finish_own(&self, p: &Product, running: &str) -> Result<()> {
        let repo = self.repo(p.home());
        let made = must(&repo, &["log", "-1", "--format=%H", &format!("--grep=^Version {running}$"), "main"]).await?;
        if made.is_empty() {
            return Ok(());
        }
        let after = must(&repo, &["rev-list", &format!("{made}..main")]).await?;
        let tickets = self.store.tickets(&Filter { product: Some(p.key.clone()), ..Filter::default() }).await?;
        let commit = |t: &Ticket| t.merged_commit.clone().or_else(|| t.branch_commit.clone().filter(|_| t.status == Status::Done));
        let later: Vec<i64> = tickets.iter().filter(|t| commit(t).is_some_and(|c| after.contains(&c))).map(|t| t.id).collect();
        self.store.finished_through(p.id, running, &later).await
    }

    /// Starts one look at what only Claude can judge, for one product. It takes no place from
    /// building, and like every step it waits while the person's share of the plan is all that is left.
    pub(crate) async fn fill_next(self: &Arc<Self>) -> Result<()> {
        let s = self.store.settings().await?;
        if s.paused || self.holds_back(true) || self.closed(&s).await?.is_some() || self.store.running().await?.iter().any(|a| a.kind == StepKind::Fill) {
            return Ok(());
        }
        let mut next: Option<(i64, ProductCard, Vec<Attempt>)> = None;
        for c in self.store.products().await? {
            let earlier = self.store.fills(c.product.id).await?;
            let oldest_first: Vec<Attempt> = earlier.iter().rev().cloned().collect();
            if rests(&oldest_first) || self.store.unfilled(c.product.id).await?.is_empty() && self.store.undescribed(c.product.id).await?.is_empty() {
                continue;
            }
            // The one looked at longest ago.
            let last = earlier.first().map_or(0, |a| a.id);
            if next.as_ref().is_none_or(|n| last < n.0) {
                next = Some((last, c, oldest_first));
            }
        }
        let Some((_, c, earlier)) = next else { return Ok(()) };
        let again = earlier.last().is_some_and(|a| a.outcome == Some(Outcome::Work));
        let model = self.usable(if again { Model::Opus } else { Model::Sonnet }).await?;
        self.begin(Start { product: c.product.id, plan: None, ticket: None, kind: StepKind::Fill, model: Some(model), fresh: false }).await?;
        Ok(())
    }

    pub(crate) async fn fill_step(&self, a: &Attempt, adopted: bool) -> Result<Done> {
        let p = self.store.product_by_id(a.product_id).await?;
        let list = self.run_dir(a.id).join("in/tickets.json");
        if !(adopted && self.docker.exists(&self.step_name(a.id)).await?) {
            self.folders(a).await?;
            self.plan_files(a, &p).await?;
            let dir = self.run_dir(a.id).join("product");
            if p.main_commit.is_some() {
                must(&self.config.data, &["clone", "-q", "--no-hardlinks", "-b", "main", path(&self.repo(p.home()))?, path(&dir)?]).await?;
            } else {
                tokio::fs::create_dir_all(&dir).await?;
            }
            own(&dir).await?;
            let waiting = self.store.unfilled(p.id).await?;
            let lineless = self.store.undescribed(p.id).await?;
            if waiting.is_empty() && lineless.is_empty() {
                return Ok(Done::ok());
            }
            self.put(a, "areas.json", &serde_json::to_string_pretty(&lineless)?).await?;
            let shown: Vec<serde_json::Value> = waiting.iter().map(|t| json!({ "ticket": t.key, "type": t.kind, "title": t.title, "body": t.body, "lacks": t.lacks })).collect();
            self.put(a, "tickets.json", &serde_json::to_string_pretty(&shown)?).await?;
            self.put(a, "tickets.md", &self.ticket_list(&p).await?).await?;
            let rules = FillAnswer::rules(&[]) + &self.store.known(p.id).await?.rules(true);
            let text = fill(brief::FILL, &[("name", &p.name), ("rules", &rules)]);
            self.put(a, "brief.md", &(text + &Self::handed_back(&self.store.fills(p.id).await?.into_iter().rev().collect::<Vec<_>>(), StepKind::Fill))).await?;
        }
        let shown: Vec<serde_json::Value> = serde_json::from_str(&tokio::fs::read_to_string(&list).await?)?;
        let mut asked = vec![];
        for k in shown.iter().filter_map(|x| x["ticket"].as_str()) {
            asked.push(self.store.ticket_by_key(k).await?);
        }
        // An attempt begun by the version before has no such file.
        let lineless: Vec<serde_json::Value> = serde_json::from_str(&tokio::fs::read_to_string(list.with_file_name("areas.json")).await.unwrap_or_else(|_| "[]".into()))?;
        let answer = match self.ask_claude::<FillAnswer>(a, adopted, &format!("runs/{}/product", a.id), true, asked.len()).await? {
            Said::Done(d) => return Ok(d),
            Said::Answer(r) => r,
        };
        let (mut items, areas) = (answer.items, answer.areas);
        for i in &mut items {
            // A key may have changed since the step began.
            i.ticket = self.store.current_key(&i.ticket).await;
        }
        let mut wrong = misfits(&items, &asked);
        wrong.extend(lineless.iter().filter_map(|l| l["id"].as_i64()).filter(|id| !areas.iter().any(|x| x.id == *id)).map(|id| format!("area {id} has no line.")));
        if !wrong.is_empty() {
            let mut d = Done::work("answer", format!("The answer broke these rules: {}", wrong.join(" ")));
            d.end.returned = !self.store.fills(p.id).await?.iter().find(|x| x.id < a.id).is_some_and(|x| x.returned);
            return Ok(d);
        }
        for i in &items {
            let Some(t) = asked.iter().find(|t| t.key == i.ticket) else { continue };
            self.store.describe(t.id, i.body.as_deref(), &i.criteria).await?;
            self.store.assign(t.id, Judged { size: i.size, milestone: i.milestone.as_ref(), release: i.release.as_ref(), area: i.area.as_ref() }).await?;
        }
        for x in &areas {
            self.store.describe_area(p.id, x.id, &x.line).await?;
        }
        self.tell("tickets", Some(p.id), None);
        self.tell("state", Some(p.id), None);
        Ok(Done::ok())
    }
}

/// What is wrong with an answer, given the tickets that were handed over.
fn misfits(items: &[Filling], asked: &[Ticket]) -> Vec<String> {
    let mut o = vec![];
    for t in asked {
        let mine: Vec<&Filling> = items.iter().filter(|i| i.ticket == t.key).collect();
        let [i] = mine[..] else {
            o.push(format!("{} needs exactly one item.", t.key));
            continue;
        };
        let without = [(Field::Size, i.size.is_none(), "size"), (Field::Description, i.body.is_none(), "body"), (Field::FinishedWhen, i.criteria.is_empty(), "criteria")];
        for (_, _, word) in without.iter().filter(|w| w.1 && t.lacks.contains(&w.0)) {
            o.push(format!("{}: `{word}` is missing.", t.key));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hunt::tests::{engine, product};
    use store::milestones::NewMilestone;
    use tokio::fs;

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn the_filling_step_writes_the_line_of_each_area_that_has_none() {
        let mut e = engine("area_lines").await;
        let base = e.config.data.clone();
        fs::create_dir_all(&base).await.unwrap();
        // A step that has answered: it is there, its log ends well, and it has stopped.
        let script = "case \"$*\" in logs*) echo '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1}';; *State.Running*) echo 'false 0 false';; esac\n";
        fs::write(base.join("docker.sh"), script).await.unwrap();
        Arc::get_mut(&mut e).unwrap().docker.program = vec!["sh".into(), base.join("docker.sh").display().to_string()];
        let p = product(&e, "ARE").await;
        let area = e.store.add_component(p.id, "Screens").await.unwrap();
        let new = serde_json::from_value(json!({ "product": "ARE", "title": "Draw it", "component_id": area })).unwrap();
        e.store.add_ticket(&new, "person").await.unwrap();

        let a = e.store.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Fill, model: Some(Model::Sonnet), fresh: false }).await.unwrap().unwrap();
        let run = e.run_dir(a.id);
        for dir in [run.join("in"), run.join("out"), e.log_path(a.id).parent().unwrap().to_path_buf()] {
            fs::create_dir_all(dir).await.unwrap();
        }
        fs::write(run.join("in/tickets.json"), "[]").await.unwrap();
        fs::write(run.join("in/areas.json"), serde_json::to_string(&e.store.undescribed(p.id).await.unwrap()).unwrap()).await.unwrap();

        // An answer without a line for it is handed back.
        fs::write(run.join("out/result.json"), r#"{ "items": [] }"#).await.unwrap();
        let done = e.fill_step(&a, true).await.unwrap();
        assert!(done.end.detail.unwrap().contains(&format!("area {area} has no line.")));

        fs::write(run.join("out/result.json"), format!(r#"{{ "items": [], "areas": [{{ "id": {area}, "line": "What is seen." }}] }}"#)).await.unwrap();
        assert_eq!(e.fill_step(&a, true).await.unwrap().outcome, Outcome::Ok);
        assert_eq!(e.store.areas(p.id).await.unwrap()[0].description, "What is seen.");
        assert!(e.store.undescribed(p.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_look_is_begun_for_an_area_without_a_line_when_no_ticket_lacks_anything() {
        let e = engine("area_look").await;
        let p = product(&e, "ARL").await;
        let area = e.store.add_component(p.id, "Screens").await.unwrap();
        let milestone = e.store.add_milestone(p.id, &NewMilestone::named("First")).await.unwrap();
        let new =
            json!({ "product": "ARL", "title": "Draw it", "body": "All of it", "estimate": 1, "milestone_id": milestone, "component_id": area, "criteria": [{ "kind": "screen", "text": "Seen" }] });
        e.store.add_ticket(&serde_json::from_value(new).unwrap(), "person").await.unwrap();
        assert!(e.store.unfilled(p.id).await.unwrap().is_empty());
        e.look_at_sign_in().await.unwrap();
        e.fill_next().await.unwrap();
        assert_eq!(e.store.fills(p.id).await.unwrap().len(), 1);
    }
}
