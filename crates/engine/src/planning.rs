//! The interview, the plan and the tickets made from it.
use crate::Engine;
use crate::brief::{self, fill};
use crate::git::must;
use crate::steps::{Done, Said, own, path};
use anyhow::{Context, Result};
use domain::results::{Answer, PlanAnswer, ROUNDS, TicketsAnswer};
use domain::*;
use std::sync::Arc;
use store::work::{End, Start};
use store::{Attempt, PlanRow, Product};
use tokio::fs;

const EXISTING: &str = "\nThe product already exists and is in /workspace, read-only. Look at it first. This is a change to it: plan only the change, keep its `name`, `key` and `kind`, and leave everything else as it is.\n";

/// People expect to be asked before their idea is turned into a plan, and it is where they can still
/// change its direction for free.
const ASK_FIRST: &str = "This is the first look at a new idea. Do not plan yet: return the 3 to 5 questions whose answers would change the product most.";
const MAY_ASK: &str = "Work out what they really need. Ask again only if something would change what gets built and only they can decide it; otherwise write the plan.";

impl Engine {
    /// Starts planning work that is ready. True when a step was started.
    pub(crate) async fn plan_next(self: &Arc<Self>, p: &PlanRow) -> Result<bool> {
        let kind = match p.state {
            PlanState::Interview => {
                if self.store.plan_items(p.id).await?.iter().any(|i| i.answer.is_none()) {
                    return Ok(false);
                }
                StepKind::Plan
            }
            PlanState::Planning => StepKind::Plan,
            PlanState::Ticketing => StepKind::Tickets,
            PlanState::Draft | PlanState::Approved | PlanState::Replaced | PlanState::Failed => return Ok(false),
        };
        let earlier = self.store.attempts_of_plan(p.id).await?;
        let failures = earlier.iter().rev().take_while(|a| a.kind == kind && a.outcome != Some(Outcome::Ok)).filter(|a| a.outcome == Some(Outcome::Work) && !a.returned).count();
        if failures >= 3 {
            let why = earlier.last().and_then(|a| a.detail.clone()).unwrap_or_default();
            self.store.plan_state(p.id, PlanState::Failed, Some(&format!("Claude could not finish this three times. {}", crate::run::tail(&why, 300)))).await?;
            self.tell("plan", Some(p.product_id), Some(p.id));
            return Ok(false);
        }
        // Trouble that was nobody's fault gets a short pause.
        if earlier.last().is_some_and(|a| a.outcome == Some(Outcome::Environment) && a.finished_at.is_some_and(|t| chrono::Utc::now() - t < chrono::Duration::seconds(30))) {
            return Ok(false);
        }
        let product = self.store.product_by_id(p.product_id).await?;
        // The first full plan of a product is the heavy one.
        let first = product.main_commit.is_none();
        let model = if failures > 0 || (first && kind == StepKind::Plan) { Model::Fable } else { Model::Opus };
        let model = self.usable(model).await?;
        self.begin(Start { product: p.product_id, plan: Some(p.id), ticket: None, kind, model: Some(model), fresh: false }).await
    }

    /// The products a plan could use, and what those it does use or names offer.
    async fn used_for_planning(&self, a: &Attempt, p: &Product, plan: &PlanRow) -> Result<String> {
        let mut uses = self.uses_at(p, p.main_commit.as_deref()).await;
        uses.extend(plan.document.iter().flat_map(|d| d.0.uses.clone()));
        if a.kind == StepKind::Plan {
            let asked = format!("{} {}", plan.request, plan.notes.join(" ")).to_lowercase();
            let mut there = String::new();
            for c in self.store.products().await? {
                let o = c.product;
                if o.id != p.id && o.kind == ProductKind::App && o.main_commit.is_some() {
                    there.push_str(&format!("- {} (`{}`)\n", o.name, o.slug));
                    if asked.contains(&o.slug) || asked.contains(&o.name.to_lowercase()) {
                        uses.push(o.slug);
                    }
                }
            }
            if !there.is_empty() {
                let head = "# The person's other products\nAn app can use one. Name it in `uses` by the short name in backticks, only when the request needs it.\n\n";
                self.put(a, "products.md", &(head.to_owned() + &there)).await?;
            }
        }
        uses.sort();
        uses.dedup();
        uses.retain(|u| p.slugs().all(|s| s != u));
        self.used_notes(a, &uses, false).await
    }

    pub(crate) async fn plan_step(self: &Arc<Self>, a: &Attempt, adopted: bool) -> Result<Done> {
        let id = a.plan_id.context("no plan")?;
        let plan = self.store.plan(id).await?;
        let product = self.store.product_by_id(a.product_id).await?;
        let rel = format!("runs/{}/product", a.id);
        let existing = product.main_commit.is_some();
        if !(adopted && self.docker.exists(&self.step_name(a.id)).await?) {
            self.folders(a).await?;
            let dir = self.run_dir(a.id).join("product");
            if existing {
                must(&self.config.data, &["clone", "-q", "--no-hardlinks", "-b", "main", path(&self.repo(product.home()))?, path(&dir)?]).await?;
            } else {
                fs::create_dir_all(&dir).await?;
            }
            own(&dir).await?;
            self.put(a, "request.md", &plan.request).await?;
            if let Some(d) = &plan.document {
                self.put(a, "plan.json", &serde_json::to_string_pretty(&d.0)?).await?;
            }
            if !plan.notes.is_empty() {
                self.put(a, "notes.md", &plan.notes.iter().map(|n| format!("- {n}\n")).collect::<String>()).await?;
            }
            let items = self.store.plan_items(id).await?;
            if !items.is_empty() {
                self.put(a, "answers.md", &items.iter().map(|i| format!("Question: {}\nAnswer: {}\n\n", i.ask.text, i.answer.as_deref().unwrap_or("(none)"))).collect::<String>()).await?;
            }
            let used = self.used_for_planning(a, &product, &plan).await?;
            let back = Self::handed_back(&self.store.attempts_of_plan(id).await?, a.kind);
            let seen = if existing { EXISTING } else { "" };
            let text = if a.kind == StepKind::Plan {
                let asked = items.iter().map(|i| i.round).max().unwrap_or(0).to_string();
                let interview = if existing || !items.is_empty() { MAY_ASK } else { ASK_FIRST };
                fill(brief::PLAN, &[("existing", seen), ("interview", interview), ("rounds", &ROUNDS.to_string()), ("asked", &asked), ("rules", &PlanAnswer::rules(&brief::names(&product.sources)))])
                    + &brief::data(&product.sources)
            } else {
                for s in self.store.screen_ids(id).await? {
                    if let Some(html) = self.store.screen(id, &s).await? {
                        self.put(a, &format!("screens/{s}.html"), &html).await?;
                    }
                }
                let first = if existing {
                    ""
                } else {
                    "- /opt/mandalia/template is the empty product they start from. The first ticket is a walking version: the product opens with one real screen from the plan, and it lays out the folders, shared types and places where the other features plug in. Every other ticket waits for it, directly or through another."
                };
                let rules = TicketsAnswer::rules(&[]) + &self.store.known(product.id).await?.rules(false);
                fill(brief::TICKETS, &[("existing", seen), ("first", first), ("rules", &rules)])
            };
            self.put(a, "brief.md", &(text + &used + &back)).await?;
        }
        if a.kind == StepKind::Plan {
            let rounds = self.store.plan_items(id).await?.iter().map(|i| i.round).max().unwrap_or(0);
            match self.ask_claude::<PlanAnswer>(a, adopted, &rel, true, rounds as usize).await? {
                Said::Done(d) => return Ok(d),
                Said::Answer(PlanAnswer::Questions { questions }) => {
                    self.store.add_round(id, &questions).await?;
                    self.store.plan_state(id, PlanState::Interview, None).await?;
                }
                Said::Answer(PlanAnswer::Plan { plan: doc }) => {
                    if let Some(why) = self.uses_refusal(&product.slug, doc.kind, &doc.uses).await? {
                        let mut d = Done::work("answer", format!("The answer broke these rules: {why}"));
                        d.end.returned = !self.store.attempts_of_plan(id).await?.iter().rev().find(|x| x.id < a.id).is_some_and(|x| x.returned);
                        return Ok(d);
                    }
                    let mut screens = vec![];
                    for s in &doc.screens {
                        let f = self.run_dir(a.id).join("out/screens").join(format!("{}.html", s.id));
                        match fs::read_to_string(&f).await {
                            Ok(h) if h.len() < 1_000_000 => screens.push((s.id.clone(), h)),
                            Ok(_) | Err(_) => {
                                let mut d = Done::work("screens", format!("The mockup /out/screens/{}.html is missing or too large.", s.id));
                                d.end.returned = !self.store.attempts_of_plan(id).await?.iter().rev().find(|x| x.id < a.id).is_some_and(|x| x.returned);
                                return Ok(d);
                            }
                        }
                    }
                    self.store.save_plan(id, &doc, &screens).await?;
                }
            }
        } else {
            let miles = plan.document.as_ref().map_or(1, |d| d.milestones.len());
            match self.ask_claude::<TicketsAnswer>(a, adopted, &rel, true, miles).await? {
                Said::Done(d) => return Ok(d),
                Said::Answer(t) => {
                    self.create_product(&product).await?;
                    // Marked finished first, so that a restart here cannot add the tickets twice.
                    self.store.finish(a.id, Outcome::Ok, &End::default()).await?;
                    self.store.add_planned(&plan, &t.tickets).await?;
                    self.tell("tickets", Some(product.id), None);
                }
            }
        }
        self.tell("state", Some(product.id), None);
        Ok(Done::ok())
    }
}
