//! A blocking review finding seen in a second ticket files a ticket for an automatic check.
use crate::Engine;
use crate::run::tail;
use anyhow::{Context, Result};
use domain::repeats::{self, Earlier, Repeat};
use domain::results::{Finding, NAME};
use std::collections::HashMap;
use store::repeats::Reviewed;
use store::sorting::CASES;
use store::{Attempt, Ticket};

/// The most of each claim and proof that goes into the ticket, so that it stays readable.
const CLAIM: usize = 800;
const PROOF: usize = 1500;

/// The blocking findings of other tickets, in the order given, each under its id.
fn others(all: &[Reviewed], ticket: i64) -> impl Iterator<Item = (String, i64, &Finding)> {
    all.iter().filter(move |r| r.1 != ticket).flat_map(|r| r.2.0.iter().enumerate().filter(|(_, f)| f.blocking).map(move |(i, f)| (format!("{}.{i}", r.0), r.1, f)))
}

/// `key` is the ticket whose review found it again, for a mistake without a name that fits.
pub(crate) fn title(name: Option<&str>, key: &str) -> String {
    let name = name.map(|n| n.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty() && n.chars().count() <= NAME);
    name.map_or_else(|| format!("Add an automatic check for a repeated review finding ({key})"), |n| format!("Add an automatic check for {n}"))
}

fn case(key: &str, f: &Finding) -> String {
    format!("### Found in {key}\n{}\n\nProof:\n{}\n", f.claim.chars().take(CLAIM).collect::<String>(), tail(&f.proof, PROOF))
}

fn body(earlier: &str, now: &str) -> String {
    format!(
        "Reviews of two tickets found the same kind of mistake. Add an automatic check (a test, a lint rule or a small script) that would fail for both cases below and passes now. Run it as part of the checks in `mandalia.json`, in the smallest form that works. If such a check is there already, this ticket is not needed.\n\n{CASES}\n\n{earlier}\n{now}"
    )
}

impl Engine {
    /// What the reviewer of `t` is shown from reviews of other tickets.
    pub(crate) async fn found_before(&self, t: &Ticket) -> Result<Option<String>> {
        let all = self.store.reviews(t.product_id).await?;
        let shown: Vec<(String, i64, &Finding)> = others(&all, t.id).take(repeats::SHOWN).collect();
        Ok(repeats::listing(shown.iter().map(|(id, _, f)| (id.as_str(), f.claim.as_str()))))
    }

    /// Files a check for each kind that this review saw for a second time.
    pub(crate) async fn file_repeats(&self, a: &Attempt, found: &[Finding]) -> Result<()> {
        if !found.iter().any(|f| f.blocking && f.same_as.is_some()) {
            return Ok(());
        }
        let now = self.store.ticket(a.ticket_id.context("no ticket")?).await?;
        let all = self.store.reviews(a.product_id).await?;
        // Every review, this ticket's too: a chain may lead through any of them.
        let by_id: HashMap<String, (i64, &Finding)> = others(&all, 0).map(|(id, ticket, f)| (id, (ticket, f))).collect();
        let earlier = by_id.iter().map(|(id, (ticket, f))| (id.clone(), Earlier { ticket: *ticket, same_as: f.same_as.clone() })).collect();
        let filed = self.store.filed_kinds(a.product_id).await?.into_iter().collect();
        for Repeat { first, now: i, earlier: id } in repeats::to_file(now.id, found, &earlier, &filed) {
            let (ticket, was) = by_id[&id];
            let then = self.store.ticket(ticket).await?;
            let text = body(&case(&then.key, was), &case(&now.key, &found[i]));
            // The one nearer to the plan, so that follow-ups of follow-ups still come to an end.
            let from = if then.found_depth < now.found_depth { &then } else { &now };
            if let Some(new) = self.store.file_repeat(from, &first, &title(found[i].name.as_deref(), &now.key), &text).await? {
                self.tell("tickets", Some(a.product_id), Some(new));
                self.tell("state", Some(a.product_id), None);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ticket_for_a_check_fits_its_limits() {
        assert!(title(Some(&"é".repeat(NAME)), "ABC-100000").chars().count() <= domain::results::TITLE);
        let long = Finding { blocking: true, claim: "é".repeat(6000), proof: "é".repeat(6000), same_as: None, name: None };
        let text = body(&case("A-1", &long), &case("A-2", &long));
        assert!(text.chars().count() <= domain::results::BODY, "{}", text.len());
    }
}
