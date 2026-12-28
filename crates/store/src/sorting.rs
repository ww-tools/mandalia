//! What was noticed while building: which of it waits to be sorted, and what sorting decided.
use crate::fields::Judged;
use crate::tickets::{Insert, insert, insert_link, set_status};
use crate::*;
use domain::results::{Criterion, Sorted, Verdict};
use domain::*;

/// Work noticed this far from the plan is kept, but only a person starts it. Without an end, every
/// ticket could bring new ones for ever.
pub const FARTHEST: i32 = 2;

/// The heading in a ticket for a check, above what sorting must not lose.
pub const CASES: &str = "## The two cases";

/// `add_found` as part of a larger change. `into` is the product whose backlog it goes to.
pub(crate) async fn insert_found(c: &mut PgConnection, from: &Ticket, into: i64, title: &str, body: &str) -> Result<i64> {
    let title = title.trim();
    if title.is_empty() {
        return refuse("empty_title", "Give the ticket a title.");
    }
    // Filed in another product, it says who asked: in the text for sorting, and in a comment that
    // stays when sorting rewrites the text.
    let asked: Option<String> = if into == from.product_id {
        None
    } else {
        let name: String = sqlx::query_scalar("select name from products where id = $1").bind(from.product_id).fetch_one(&mut *c).await?;
        Some(format!("{name} asked for this, while building {}.", from.key))
    };
    let body = &asked.as_ref().map_or_else(|| body.to_owned(), |a| format!("{}\n\n{a}", body.trim_end()));
    // Until it is sorted, it is judged on screen against its own title.
    let criteria = [Criterion { kind: CriterionKind::Screen, text: title.to_owned(), run: None }];
    let n = Insert {
        kind: TicketType::Task,
        title,
        body,
        status: Status::Backlog,
        priority: Priority::Low,
        assignee: Assignee::Claude,
        reporter: "claude",
        estimate: None,
        milestone: None,
        parent: None,
        criteria: &criteria,
        reverts: None,
    };
    let id = insert(c, into, &n).await?;
    event(c, Some(into), Some(id), "claude", "ticket.created", json!({})).await?;
    if let Some(asked) = &asked {
        sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(id).bind(asked).execute(&mut *c).await?;
    }
    let depth = from.found_depth + 1;
    let far = depth > FARTHEST;
    if far {
        sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)")
            .bind(id)
            .bind("This came up while following up on something that was itself a follow-up. It stays here until you start it, so that work cannot go round in circles.")
            .execute(&mut *c)
            .await?;
    }
    sqlx::query("update tickets set found_depth = $2, parked = $3, labels = $4, found_from = $5 where id = $1")
        .bind(id)
        .bind(depth)
        .bind(far)
        .bind(vec!["found-while-building"])
        .bind(from.id)
        .execute(&mut *c)
        .await?;
    Ok(id)
}

impl Store {
    /// Files something noticed while building `from` in the backlog of the product `into`.
    pub async fn add_found(&self, from: &Ticket, into: i64, title: &str, body: &str) -> Result<i64> {
        let mut tx = self.pool.begin().await?;
        let id = insert_found(&mut tx, from, into, title, body).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Everything in the backlog that nobody set aside, by product.
    pub async fn unsorted(&self, product: i64) -> Result<Vec<Ticket>> {
        let all = self.tickets_where("and t.product_id = $1 and t.status = 'backlog' and not t.parked and t.assignee = 'claude' and t.type <> 'epic'", product).await?;
        Ok(all.into_iter().take(results::SORT).collect())
    }

    pub async fn sorts(&self, product: i64) -> Result<Vec<Attempt>> {
        Ok(sqlx::query_as("select * from attempts where product_id = $1 and kind = 'sort' order by id").bind(product).fetch_all(&self.pool).await?)
    }

    /// Carries out what sorting decided and ends its attempt, all at once: a restart can neither lose nor repeat it.
    pub async fn apply_sorting(&self, a: &Attempt, items: &[Sorted]) -> Result<()> {
        let mut found = vec![];
        for i in items {
            let t = self.ticket_by_key(&i.ticket).await?;
            let mut others = vec![];
            for k in i.into.iter().chain(&i.depends_on) {
                others.push(self.ticket_by_key(k).await?.id);
            }
            found.push((i, t, others));
        }
        // Before the verdicts: until then the background look leaves these alone, so it cannot
        // take a milestone or area from where they came from ahead of what Claude chose.
        for (i, t, _) in &found {
            if t.status == Status::Backlog && !t.parked {
                self.assign(t.id, Judged { size: i.size, milestone: i.milestone.as_ref(), release: i.release.as_ref(), area: i.area.as_ref() }).await?;
            }
        }
        let mut tx = self.pool.begin().await?;
        let mine = sqlx::query("update attempts set state = 'finished', outcome = 'ok', progress = null, finished_at = now() where id = $1 and state = 'running'").bind(a.id).execute(&mut *tx).await?;
        if mine.rows_affected() == 0 {
            return Ok(());
        }
        for (i, t, others) in found {
            // The person may have moved it, or set it aside, in the meantime. Then theirs counts.
            let still: Option<i64> = sqlx::query_scalar("select id from tickets where id = $1 and status = 'backlog' and not parked for update").bind(t.id).fetch_optional(&mut *tx).await?;
            if still.is_none() {
                continue;
            }
            sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(t.id).bind(i.why.trim()).execute(&mut *tx).await?;
            if matches!(i.verdict, Verdict::Build | Verdict::Ask) {
                let mut body = i.body.clone().unwrap_or_else(|| t.body.clone());
                // A check for a mistake that came back keeps both cases and their proof, however it was rewritten.
                let repeat: bool = sqlx::query_scalar("select exists (select 1 from repeated_findings where ticket_id = $1)").bind(t.id).fetch_one(&mut *tx).await?;
                if let Some(at) = t.body.find(CASES).filter(|at| repeat && !body.contains(&t.body[*at..])) {
                    body = format!("{}\n\n{}", body.trim_end(), &t.body[at..]);
                }
                sqlx::query("update tickets set body = $2, criteria = $3, priority = $4 where id = $1")
                    .bind(t.id)
                    .bind(body)
                    .bind(Json(&i.criteria))
                    .bind(i.priority.unwrap_or(t.priority))
                    .execute(&mut *tx)
                    .await?;
                for o in &others {
                    insert_link(&mut tx, t.id, *o, LinkKind::DependsOn, "mandalia").await?;
                }
            }
            match (i.verdict, &i.question) {
                (Verdict::Ask, Some(q)) => {
                    sqlx::query("insert into questions (product_id, ticket_id, kind, ask, why) values ($1,$2,'choice',$3,$4) on conflict do nothing")
                        .bind(t.product_id)
                        .bind(t.id)
                        .bind(Json(q))
                        .bind(i.why.trim())
                        .execute(&mut *tx)
                        .await?;
                    // Answered, it goes on to be built and not back to be sorted.
                    sqlx::query("update tickets set resume_status = 'todo' where id = $1").bind(t.id).execute(&mut *tx).await?;
                    set_status(&mut tx, &t, Status::NeedsYou, None, "mandalia").await?;
                }
                (Verdict::Build | Verdict::Ask, _) => set_status(&mut tx, &t, Status::Todo, None, "mandalia").await?,
                (Verdict::Same, _) => {
                    for o in &others {
                        insert_link(&mut tx, t.id, *o, LinkKind::Duplicates, "mandalia").await?;
                    }
                    set_status(&mut tx, &t, Status::Done, Some(Resolution::Duplicate), "mandalia").await?;
                }
                (Verdict::Drop, _) => set_status(&mut tx, &t, Status::Done, Some(Resolution::Dropped), "mandalia").await?,
            }
        }
        tx.commit().await?;
        Ok(())
    }
}
