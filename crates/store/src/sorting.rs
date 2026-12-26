//! What was noticed while building: which of it waits to be sorted, and what sorting decided.
use crate::tickets::{NewTicket, insert_link, set_status};
use crate::*;
use domain::results::{Sorted, Verdict};
use domain::*;

/// Work noticed this far from the plan is kept, but only a person starts it. Without an end, every
/// ticket could bring new ones for ever.
pub const FARTHEST: i32 = 2;

impl Store {
    /// Files something noticed while building `from`.
    pub async fn add_found(&self, from: &Ticket, product: &str, title: &str, body: &str) -> Result<i64> {
        let n = NewTicket {
            product: product.to_owned(),
            title: title.to_owned(),
            body: Some(body.to_owned()),
            kind: None,
            priority: Some(Priority::Low),
            assignee: None,
            // Set aside until the line below says otherwise.
            status: Some(Status::Backlog),
            estimate: None,
            milestone_id: None,
            parent: None,
            labels: Some(vec!["found-while-building".into()]),
            criteria: None,
            depends_on: None,
        };
        let id = self.add_ticket(&n, "claude").await?;
        let depth = from.found_depth + 1;
        let far = depth > FARTHEST;
        if far {
            self.comment(id, "mandalia", "This came up while following up on something that was itself a follow-up. It stays here until you start it, so that work cannot go round in circles.")
                .await?;
        }
        sqlx::query("update tickets set found_depth = $2, parked = $3 where id = $1").bind(id).bind(depth).bind(far).execute(&self.pool).await?;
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
                sqlx::query("update tickets set body = $2, criteria = $3, priority = $4 where id = $1")
                    .bind(t.id)
                    .bind(i.body.as_deref().unwrap_or(&t.body))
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
