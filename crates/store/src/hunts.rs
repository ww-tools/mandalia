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
    /// The person started it: such a hunt runs at any hour.
    pub by_hand: bool,
    pub round: i32,
    pub stopped: bool,
}

/// One speed-up a round found, and what became of it.
#[derive(sqlx::FromRow)]
pub struct Found {
    pub finding: Json<HuntFinding>,
    /// The ticket filed for it, or the one that covered it already.
    pub key: Option<String>,
    pub filed: bool,
    pub resolution: Option<Resolution>,
    /// What its ticket says became of it.
    pub summary: Option<String>,
    pub measured: Option<Json<Measured>>,
}

pub(crate) const LABEL: &str = "10WH";
/// The rounds that are not over. Whatever reads them begins here, so that none meets a removed product's.
const ROUNDS: &str = "select id, product_id, started_at, by_hand, round, stopped from hunts where closed_at is null and product_id in (select id from products where removed_at is null)";
/// The rounds of the hunt of product $1 that began last.
const LAST_HUNT: &str = "h.product_id = $1 and h.id >= (select max(id) from hunts where product_id = $1 and round = 1)";
/// Of a ticket `t`: finished, and not taken back since.
const IS_IN: &str = "t.resolution = 'done' and not exists (select 1 from tickets r where r.reverts = t.id and r.resolution = 'done')";

impl Store {
    /// The product mandalia hunts next by itself: the one whose last hunt lies longest ago, one
    /// never hunted first. `itself` is mandalia's own product, or 0: what runs of it is told by its
    /// finished versions, not by a commit.
    pub async fn next_to_hunt(&self, itself: i64) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "select p.id from products p
             left join lateral (select closed_at, running from hunts where product_id = p.id and closed_at is not null order by closed_at desc limit 1) h on true
             where p.removed_at is null and p.hunts_itself and p.main_commit is not null
               and exists (select 1 from releases r where r.product_id = p.id and r.released_at is not null and not r.package_only)
               and not exists (select 1 from hunts o where o.product_id = p.id and o.closed_at is null)
               and (h.closed_at is null or h.closed_at <= now() - interval '7 days' and case when p.id = $1
                 then exists (select 1 from releases r where r.product_id = p.id and r.released_at > h.closed_at and not r.package_only)
                 else p.released_commit is distinct from h.running end)
             order by h.closed_at nulls first, p.id limit 1",
        )
        .bind(itself)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The rounds of the hunts mandalia started that are going on, oldest first.
    pub async fn own_hunts(&self) -> Result<Vec<Hunt>> {
        let sql = format!("{ROUNDS} and not by_hand and not stopped order by id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).fetch_all(&self.pool).await?)
    }

    /// The person's switch for hunts that mandalia starts itself.
    pub async fn set_hunts_itself(&self, product: i64, on: bool) -> Result<()> {
        sqlx::query("update products set hunts_itself = $2, updated_at = now() where id = $1").bind(product).bind(on).execute(&self.pool).await?;
        Ok(())
    }

    /// Begins a hunt with its first round. Refused while one of this product is going on; one that
    /// was stopped and only waits for its last tickets is ended first, and one that mandalia started
    /// becomes the person's when they start one: it goes on where it was, at any hour.
    pub async fn start_hunt(&self, product: i64, by_hand: bool) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        if sqlx::query_scalar::<_, bool>("select exists (select 1 from hunts where product_id = $1 and closed_at is null and stopped)").bind(product).fetch_one(&mut *tx).await? {
            end_hunt(&mut tx, product).await?;
        }
        if by_hand {
            let sql = format!("update hunts h set by_hand = true where {LAST_HUNT} and exists (select 1 from hunts where product_id = $1 and closed_at is null and not by_hand and not stopped)");
            if sqlx::query(sqlx::AssertSqlSafe(sql)).bind(product).execute(&mut *tx).await?.rows_affected() > 0 {
                event(&mut tx, Some(product), None, "person", "product.hunt_asked", json!({})).await?;
                tx.commit().await?;
                return Ok(());
            }
        }
        if sqlx::query("insert into hunts (product_id, by_hand) values ($1, $2) on conflict do nothing").bind(product).bind(by_hand).execute(&mut *tx).await?.rows_affected() == 0 {
            return refuse("busy", "A performance hunt of this product is already going on.");
        }
        event(&mut tx, Some(product), None, if by_hand { "person" } else { "mandalia" }, "product.hunt_asked", json!({})).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The rounds that wait to be measured or are being measured, the one that has waited longest first.
    pub async fn open_hunts(&self) -> Result<Vec<Hunt>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROUNDS} and finished_at is null order by id"))).fetch_all(&self.pool).await?)
    }

    /// The tickets hunts filed, each with whether a hunt the person started for it still goes on, in
    /// whichever of its rounds.
    pub async fn hunt_tickets(&self) -> Result<Vec<(i64, bool)>> {
        Ok(sqlx::query_as(
            "select t.id, bool_or(h.by_hand and exists (select 1 from hunts o where o.product_id = h.product_id and o.closed_at is null)
               and h.id >= (select max(id) from hunts where product_id = h.product_id and round = 1))
             from tickets t join hunt_findings f on f.ticket_id = t.id and f.filed join hunts h on h.id = f.hunt_id where $1 = any(t.labels) group by t.id",
        )
        .bind(LABEL)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The rounds that were measured and whose tickets decide what comes next.
    pub async fn measured_rounds(&self) -> Result<Vec<Hunt>> {
        let sql = format!("{ROUNDS} and finished_at is not null order by id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).fetch_all(&self.pool).await?)
    }

    pub async fn round_tickets(&self, round: i64) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar("select ticket_id from hunt_findings where hunt_id = $1 and filed and ticket_id is not null").bind(round).fetch_all(&self.pool).await?)
    }

    /// For each round of the hunt, oldest first, whether a win of medium or high of it is in.
    pub async fn round_wins(&self, product: i64) -> Result<Vec<bool>> {
        let sql = format!(
            "select exists (select 1 from hunt_findings f join tickets t on t.id = f.ticket_id
             where f.hunt_id = h.id and f.filed and f.finding->>'win' in ('high', 'medium') and {IS_IN}) from hunts h where {LAST_HUNT} order by h.id"
        );
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(product).fetch_all(&self.pool).await?)
    }

    /// Nothing when the person stopped the hunt meanwhile.
    pub async fn next_round(&self, h: &Hunt) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        if sqlx::query("update hunts set closed_at = now() where id = $1 and closed_at is null and not stopped").bind(h.id).execute(&mut *tx).await?.rows_affected() == 1 {
            sqlx::query("insert into hunts (product_id, round, by_hand) values ($1, $2, $3)").bind(h.product_id).bind(h.round + 1).bind(h.by_hand).execute(&mut *tx).await?;
            event(&mut tx, Some(h.product_id), None, "mandalia", "product.hunt_round", json!({ "round": h.round + 1 })).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Ends the hunt whose last round was measured, and says what it brought.
    pub async fn end_hunt(&self, product: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        end_hunt(&mut tx, product).await?;
        tx.commit().await?;
        Ok(())
    }

    /// No round follows. Refused when no hunt is going on.
    pub async fn stop_hunt(&self, product: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let found = sqlx::query_scalar::<_, bool>("select stopped from hunts where product_id = $1 and closed_at is null for update").bind(product).fetch_optional(&mut *tx).await?;
        match found {
            None => return refuse("not_hunting", "No performance hunt of this product is going on."),
            Some(true) => {}
            Some(false) => {
                sqlx::query("update hunts set stopped = true where product_id = $1 and closed_at is null").bind(product).execute(&mut *tx).await?;
                event(&mut tx, Some(product), None, "person", "product.hunt_stopped", json!({})).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// A stopped hunt's round that is not being measured right now never will be.
    pub async fn drop_stopped_round(&self, product: i64) -> Result<()> {
        sqlx::query(
            "update hunts set finished_at = now() where product_id = $1 and closed_at is null and stopped and finished_at is null
             and not exists (select 1 from attempts where product_id = $1 and kind = 'hunt' and state = 'running')",
        )
        .bind(product)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Ends the hunt over a round that could not be carried out.
    pub async fn give_up_hunt(&self, product: i64, why: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("update hunts set finished_at = now(), note = $2 where product_id = $1 and closed_at is null and finished_at is null").bind(product).bind(why).execute(&mut *tx).await?;
        end_hunt(&mut tx, product).await?;
        tx.commit().await?;
        Ok(())
    }

    /// What every round of the product found, oldest first.
    pub async fn found_before(&self, product: i64) -> Result<Vec<Found>> {
        Ok(sqlx::query_as(
            "select f.finding, p.key || '-' || t.number as key, f.filed, t.resolution, t.plain_summary as summary, f.measured
             from hunt_findings f join hunts h on h.id = f.hunt_id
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
    /// by its own word (on this board or one of `libraries`) or by the title, is kept without a new
    /// one, and so is a dropped speed-up that was not measured anew. Returns each new ticket with the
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
        let dropped: Vec<(Json<HuntFinding>, i64)> = sqlx::query_as(
            "select f.finding, t.id from hunt_findings f join hunts h on h.id = f.hunt_id join tickets t on t.id = f.ticket_id
             where h.product_id = $1 and t.resolution = 'dropped' order by f.id",
        )
        .bind(a.product_id)
        .fetch_all(&self.pool)
        .await?;
        let mut tx = self.pool.begin().await?;
        let mine = sqlx::query("update attempts set state = 'finished', outcome = 'ok', progress = null, finished_at = now() where id = $1 and state = 'running'").bind(a.id).execute(&mut *tx).await?;
        if mine.rows_affected() == 0 {
            return Ok(vec![]);
        }
        let hunt: i64 = sqlx::query_scalar(
            "update hunts set finished_at = now(), note = $2, commit_hash = (select input_commit from attempts where id = $3)
             where id = (select max(id) from hunts where product_id = $1) returning id",
        )
        .bind(a.product_id)
        .bind(refused.join("\n"))
        .bind(a.id)
        .fetch_one(&mut *tx)
        .await?;
        let mut filed = vec![];
        for (at, ((f, into), covered)) in found.iter().zip(covered).enumerate() {
            let title = f.title.trim();
            let was: Vec<_> = dropped.iter().filter(|(d, _)| f.repeats(d)).collect();
            let anew = was.iter().all(|(d, _)| f.measured_anew(d));
            let not_these: Vec<i64> = if anew { was.iter().map(|w| w.1).collect() } else { vec![] };
            let there: Option<i64> = sqlx::query_scalar("select id from tickets where product_id = $1 and lower(title) = lower($2) and id <> all($3) limit 1")
                .bind(into)
                .bind(title)
                .bind(not_these)
                .fetch_optional(&mut *tx)
                .await?;
            let old = covered.or_else(|| was.first().filter(|_| !anew).map(|w| w.1)).or(there);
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

async fn end_hunt(c: &mut sqlx::PgConnection, product: i64) -> Result<()> {
    let ended =
        sqlx::query("update hunts set closed_at = now(), running = (select released_commit from products where id = $1) where product_id = $1 and closed_at is null and finished_at is not null")
            .bind(product)
            .execute(&mut *c)
            .await?;
    if ended.rows_affected() == 0 {
        return Ok(());
    }
    let sql = format!(
        "select p.key || '-' || t.number, f.measured from hunt_findings f join hunts h on h.id = f.hunt_id
         join tickets t on t.id = f.ticket_id join products p on p.id = t.product_id where {LAST_HUNT} and f.filed and {IS_IN} order by f.id"
    );
    let all: Vec<(String, Option<Json<Measured>>)> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(product).fetch_all(&mut *c).await?;
    // The largest is the one that is the most times faster on its ticket's own condition.
    let times = |m: &(&String, &domain::results::Condition)| m.1.before / m.1.after.max(f64::MIN_POSITIVE);
    let largest = all.iter().filter_map(|(key, m)| Some((key, m.as_ref()?.conditions.first()?))).max_by(|a, b| times(a).total_cmp(&times(b)));
    let count = match all.len() {
        0 => "No speed-up is".into(),
        1 => "1 speed-up is".into(),
        n => format!("{n} speed-ups are"),
    };
    let named = largest.map(|(key, c)| format!(" The largest: {} takes {} {}, before {} ({key}).", c.condition, c.after, c.unit, c.before));
    let said = format!("The performance hunt is over. {count} in.{}", named.unwrap_or_default());
    event(c, Some(product), None, "mandalia", "product.hunt_over", json!({ "said": said })).await
}
