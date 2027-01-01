//! The tickets that a product's timed checks file.
use crate::tickets::{Insert, insert};
use crate::*;
use chrono::{DateTime, Utc};
use domain::wanted::Found;
use serde_json::json;

/// The most open tickets the checks of one product have.
const OPEN: i64 = 3;

#[derive(sqlx::FromRow)]
struct Check {
    enabled: bool,
    stopped: bool,
    ticket_id: Option<i64>,
    day: bool,
    filed_items: Vec<String>,
    section: Option<String>,
    repeats: i32,
    judged: bool,
}

impl Store {
    /// Writes down what a look found, and files a ticket for it or brings the open one up to date.
    /// An `Err` says why there is no list. `seen` is the last ticket, when the version that was
    /// looked at holds its finished work.
    pub async fn looked(&self, id: i64, found: Result<&Found, Option<&str>>, seen: Option<i64>) -> Result<()> {
        let schedule = self.schedule(id).await?;
        let Some(words) = schedule.files_ticket.as_ref().map(|w| &w.0) else { return Ok(()) };
        let product = schedule.product_id;
        let mut tx = self.pool.begin().await?;
        // Held for all of it, so that two looks never both file.
        let there: Option<i32> = sqlx::query_scalar("select 1 from products where id = $1 and removed_at is null for update").bind(product).fetch_optional(&mut *tx).await?;
        let c: Check = sqlx::query_as(
            "select enabled, stopped is not null as stopped, ticket_id, coalesce(filed_at > now() - interval '1 day', false) as day, filed_items, section, repeats, judged from schedules where id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let mut note = None;
        let mut repeats = c.repeats;
        let mut judged = c.judged;
        if let Ok(found) = found.map_err(|why| note = why) {
            let (listed, section) = words.section(found);
            let open: Option<i64> = sqlx::query_scalar("select id from tickets where schedule_id = $1 and status <> 'done' limit 1").bind(id).fetch_optional(&mut *tx).await?;
            let last = c.ticket_id.filter(|_| !judged && open.is_none());
            if let Some(open) = open {
                let old = c.section.as_deref().unwrap_or_default();
                let changed = sqlx::query(
                    "update tickets set body = replace(body, $2, $3), version = version + 1, updated_at = now()
                     where id = $1 and status in ('todo','backlog') and started_at is null and strpos(body, $2) > 0 and $2 <> $3",
                )
                .bind(open)
                .bind(old)
                .bind(&section)
                .execute(&mut *tx)
                .await?;
                if changed.rows_affected() == 1 {
                    sqlx::query("update schedules set filed_items = $2, section = $3 where id = $1").bind(id).bind(listed).bind(&section).execute(&mut *tx).await?;
                }
            } else if last.is_some() && seen != last {
                note = Some("It waits for the version with the last ticket’s change.");
            } else {
                if last.is_some() {
                    judged = true;
                    let same = !c.filed_items.is_empty() && c.filed_items.iter().all(|i| found.items.contains(i));
                    repeats = if same { repeats + 1 } else { 0 };
                }
                let stop = c.stopped || repeats >= 2;
                if repeats >= 2 {
                    sqlx::query("update schedules set stopped = coalesce(stopped, 'unchanged') where id = $1").bind(id).execute(&mut *tx).await?;
                }
                let open: i64 = sqlx::query_scalar("select count(*) from tickets t join schedules s on s.id = t.schedule_id where s.product_id = $1 and t.status <> 'done'")
                    .bind(product)
                    .fetch_one(&mut *tx)
                    .await?;
                if there.is_none() || !c.enabled || stop || listed.is_empty() {
                } else if c.day {
                    note = Some("It files one ticket a day at most.");
                } else if open >= OPEN {
                    note = Some("Three tickets from checks are open, which is the most at a time.");
                } else {
                    let body = format!("{}\n\n{section}", words.body.trim());
                    let n = Insert { title: words.title.trim(), body: &body, reporter: "check", criteria: &words.criteria, ..Insert::default() };
                    let ticket = insert(&mut tx, product, &n).await?;
                    sqlx::query("update tickets set schedule_id = $2 where id = $1").bind(ticket).bind(id).execute(&mut *tx).await?;
                    // A list with something new in it starts the count again.
                    if !listed.iter().all(|i| c.filed_items.contains(i)) {
                        repeats = 0;
                    }
                    judged = false;
                    sqlx::query("update schedules set ticket_id = $2, filed_at = now(), filed_items = $3, section = $4 where id = $1")
                        .bind(id)
                        .bind(ticket)
                        .bind(listed)
                        .bind(&section)
                        .execute(&mut *tx)
                        .await?;
                    event(&mut tx, Some(product), Some(ticket), "mandalia", "ticket.created", json!({})).await?;
                }
            }
        }
        let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        sqlx::query("update schedules set found = $2, dropped = $3, note = $4, repeats = $5, judged = $6 where id = $1")
            .bind(id)
            .bind(found.ok().map(|f| count(f.items.len())))
            .bind(found.ok().map_or(0, |f| count(f.dropped)))
            .bind(note)
            .bind(repeats)
            .bind(judged)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// The last ticket of a check, when it was finished before `since`, with the commits of its work.
    pub async fn finished_for_check(&self, id: i64, since: DateTime<Utc>) -> Result<Option<(i64, Vec<String>)>> {
        Ok(sqlx::query_as(
            "select t.id, array(select w.merged_commit from tickets w where (w.id = t.id or w.parent_id = t.id) and w.merged_commit is not null)
             from schedules s join tickets t on t.id = s.ticket_id where s.id = $1 and t.closed_at < $2",
        )
        .bind(id)
        .bind(since)
        .fetch_optional(&self.pool)
        .await?)
    }
}
