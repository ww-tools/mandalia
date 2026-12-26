//! Automation rules: small routine edits. They never start, merge or publish anything.
use crate::Engine;
use anyhow::Result;
use domain::Status;
use std::collections::HashMap;
use store::tickets::Edit;
use store::{Action, Event, Rule, Ticket, Trigger};

const ACTOR: &str = "rule";
/// Changes one ticket may get from rules in one look, so that two rules cannot chase each other.
const CHAIN: usize = 5;

fn fits(r: &Rule, e: &Event, t: &Ticket) -> bool {
    let p = &e.payload;
    (r.only_types.is_empty() || r.only_types.contains(&t.kind))
        && match &r.trigger {
            Trigger::Created => e.kind == "ticket.created",
            Trigger::StatusChanged { to } => e.kind == "ticket.moved" && p["to"].as_str() == Some(Status::as_str(*to)),
            Trigger::LabelAdded { label } => {
                e.kind == "ticket.edited"
                    && p["changes"].as_array().is_some_and(|c| {
                        c.iter().any(|c| {
                            let has = |k: &str| c[k].as_array().is_some_and(|l| l.iter().any(|x| x.as_str() == Some(label)));
                            c["field"] == "labels" && has("to") && !has("from")
                        })
                    })
            }
            Trigger::DuePassed => e.kind == "ticket.overdue",
        }
}

impl Engine {
    pub(crate) async fn apply_rules(&self, events: &[Event]) -> Result<()> {
        let rules: Vec<_> = self.store.rules().await?.into_iter().filter(|r| r.enabled).collect();
        let mut done: HashMap<i64, usize> = HashMap::new();
        for e in events.iter().filter(|e| e.actor != ACTOR) {
            let Some(id) = e.ticket_id else { continue };
            for r in &rules {
                let t = self.store.ticket(id).await?;
                if !fits(&r.rule, e, &t) {
                    continue;
                }
                for a in &r.rule.actions {
                    let n = done.entry(id).or_default();
                    *n += 1;
                    if *n > CHAIN {
                        break;
                    }
                    match a {
                        Action::SetPriority { priority } => self.store.edit_ticket(id, &Edit { priority: Some(*priority), ..Default::default() }, ACTOR).await?,
                        Action::AddLabel { label } => {
                            let mut labels = t.labels.clone();
                            if !labels.contains(label) {
                                labels.push(label.clone());
                                self.store.edit_ticket(id, &Edit { labels: Some(labels), ..Default::default() }, ACTOR).await?;
                            }
                        }
                        Action::AddComment { body } => self.store.comment(id, ACTOR, body).await?,
                    }
                }
                self.tell("tickets", e.product_id, Some(id));
            }
        }
        Ok(())
    }
}
