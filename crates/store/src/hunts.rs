//! Performance hunts: their rounds, what each found, and the tickets for it.
use crate::tickets::{Insert, insert, set_status};
use crate::*;
use chrono::{DateTime, Utc};
use domain::results::{HuntFinding, Measured};
use domain::{Resolution, Status};

#[derive(sqlx::FromRow)]
pub struct Hunt {
    pub id: i64,
    pub product_id: i64,
    pub started_at: DateTime<Utc>,
}

const LABEL: &str = "10WH";

impl Store {
    /// Refused while one of this product is going on.
    pub async fn start_hunt(&self, product: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        if sqlx::query("insert into hunts (product_id) values ($1) on conflict do nothing").bind(product).execute(&mut *tx).await?.rows_affected() == 0 {
            return refuse("busy", "A performance hunt of this product is already going on.");
        }
        event(&mut tx, Some(product), None, "person", "product.hunt_asked", json!({})).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The rounds that are going on, the one that has waited longest first.
    pub async fn open_hunts(&self) -> Result<Vec<Hunt>> {
        Ok(sqlx::query_as("select id, product_id, started_at from hunts where finished_at is null order by id").fetch_all(&self.pool).await?)
    }

    /// Ends a round that could not be carried out.
    pub async fn give_up_hunt(&self, product: i64, why: &str) -> Result<()> {
        sqlx::query("update hunts set finished_at = now(), note = $2 where product_id = $1 and finished_at is null").bind(product).bind(why).execute(&self.pool).await?;
        Ok(())
    }

    /// What earlier rounds found, oldest first, each with the key of its ticket.
    pub async fn found_before(&self, product: i64) -> Result<Vec<(Json<HuntFinding>, Option<String>)>> {
        Ok(sqlx::query_as(
            "select f.finding, p.key || '-' || t.number from hunt_findings f join hunts h on h.id = f.hunt_id
             left join tickets t on t.id = f.ticket_id left join products p on p.id = t.product_id where h.product_id = $1 order by f.id",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?)
    }

    /// None for a ticket that no performance hunt filed, or whose label was taken off: it is built
    /// like any other. Otherwise what was last measured for it, if anything.
    pub async fn from_hunt(&self, t: &Ticket) -> Result<Option<Option<Measured>>> {
        if !t.labels.iter().any(|l| l == LABEL) {
            return Ok(None);
        }
        let found: Option<Option<Json<Measured>>> = sqlx::query_scalar("select measured from hunt_findings where ticket_id = $1 and filed").bind(t.id).fetch_optional(&self.pool).await?;
        Ok(found.map(|m| m.map(|m| m.0)))
    }

    /// Main as it was before anything of the ticket was merged, which its speed-up is measured against
    /// ever after. None while nothing was. A repair is merged too, so `merged_commit` does not say it.
    pub async fn main_before(&self, ticket: i64) -> Result<Option<String>> {
        let sql = "select payload->>'commit' || '^1' from events where ticket_id = $1 and kind = 'ticket.merged' order by id limit 1";
        Ok(sqlx::query_scalar(sql).bind(ticket).fetch_optional(&self.pool).await?)
    }

    pub async fn keep_measured(&self, ticket: i64, m: &Measured) -> Result<()> {
        sqlx::query("update hunt_findings set measured = $2 where ticket_id = $1 and filed").bind(ticket).bind(Json(m)).execute(&self.pool).await?;
        Ok(())
    }

    /// Closes a hunt's ticket as dropped and says why, in one go. Nobody is asked.
    pub async fn drop_unproven(&self, ticket: i64, summary: &str, comment: &str) -> Result<()> {
        let t = self.ticket(ticket).await?;
        let mut tx = self.pool.begin().await?;
        set_status(&mut tx, &t, Status::Done, Some(Resolution::Dropped), "mandalia").await?;
        sqlx::query("update tickets set plain_summary = $2 where id = $1").bind(ticket).bind(summary).execute(&mut *tx).await?;
        sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(ticket).bind(comment).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Files what a round found, each in the product named beside it, and ends the round and its
    /// attempt, all at once: a restart can neither lose nor repeat it. What a ticket already covers,
    /// by its own word (on this board or one of `libraries`) or by the title, is kept without a new one. Returns each new ticket with the
    /// position of its finding.
    pub async fn file_hunt(&self, a: &Attempt, found: &[(HuntFinding, i64)], libraries: &[i64], refused: &[String]) -> Result<Vec<(i64, usize)>> {
        let asker = self.product_by_id(a.product_id).await?;
        let mut covered = vec![];
        for (f, _) in found {
            covered.push(match &f.covered_by {
                Some(key) => self.ticket_by_key(key).await.ok().filter(|t| t.product_id == a.product_id || libraries.contains(&t.product_id)).map(|t| t.id),
                None => None,
            });
        }
        let mut tx = self.pool.begin().await?;
        let mine = sqlx::query("update attempts set state = 'finished', outcome = 'ok', progress = null, finished_at = now() where id = $1 and state = 'running'").bind(a.id).execute(&mut *tx).await?;
        if mine.rows_affected() == 0 {
            return Ok(vec![]);
        }
        let hunt: i64 = sqlx::query_scalar(
            "update hunts set finished_at = now(), note = $2, commit_hash = (select input_commit from attempts where id = $3) where product_id = $1 and finished_at is null returning id",
        )
        .bind(a.product_id)
        .bind(refused.join("\n"))
        .bind(a.id)
        .fetch_one(&mut *tx)
        .await?;
        let mut filed = vec![];
        for (at, ((f, into), covered)) in found.iter().zip(covered).enumerate() {
            let title = f.title.trim();
            let there: Option<i64> = sqlx::query_scalar("select id from tickets where product_id = $1 and lower(title) = lower($2) limit 1").bind(into).bind(title).fetch_optional(&mut *tx).await?;
            let old = covered.or(there);
            let ticket = match old {
                Some(id) => id,
                None => {
                    let body = f.ticket_body();
                    let n = Insert { title, body: &body, priority: f.priority(), reporter: "claude", estimate: f.size, criteria: &f.criteria, ..Insert::default() };
                    let id = insert(&mut tx, *into, &n).await?;
                    sqlx::query("update tickets set labels = $2 where id = $1").bind(id).bind(vec![LABEL]).execute(&mut *tx).await?;
                    event(&mut tx, Some(*into), Some(id), "claude", "ticket.created", json!({})).await?;
                    if *into != a.product_id {
                        let asked = format!("{} asked for this, after a performance hunt.", asker.name);
                        sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(id).bind(asked).execute(&mut *tx).await?;
                    }
                    filed.push((id, at));
                    id
                }
            };
            sqlx::query("insert into hunt_findings (hunt_id, finding, ticket_id, filed) values ($1,$2,$3,$4)").bind(hunt).bind(Json(f)).bind(ticket).bind(old.is_none()).execute(&mut *tx).await?;
        }
        event(&mut tx, Some(a.product_id), None, "mandalia", "product.hunted", json!({ "filed": filed.len(), "refused": refused.len() })).await?;
        tx.commit().await?;
        Ok(filed)
    }
}
