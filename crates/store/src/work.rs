//! Attempts: one run of one step.
use crate::*;
use chrono::{DateTime, Utc};
use domain::{ladder::Past, results::Finding, *};
use std::collections::HashMap;

pub struct Start {
    pub product: i64,
    pub plan: Option<i64>,
    pub ticket: Option<i64>,
    pub kind: StepKind,
    pub model: Option<Model>,
    pub fresh: bool,
}

#[derive(Clone, Debug, Default)]
pub struct End {
    pub detail: Option<String>,
    pub fingerprint: Option<String>,
    pub findings: Option<Vec<Finding>>,
    pub output_commit: Option<String>,
    pub returned: bool,
}

impl End {
    /// Takes out the one character that PostgreSQL holds neither in text nor in jsonb.
    pub fn drop_nuls(&mut self) {
        let found = self.findings.iter_mut().flatten();
        let found = found.flat_map(|f| [Some(&mut f.claim), Some(&mut f.proof), f.same_as.as_mut(), f.name.as_mut()]);
        for text in found.chain([self.detail.as_mut(), self.fingerprint.as_mut()]).flatten() {
            text.retain(|c| c != '\0');
        }
    }
}

/// Whether the database answered and will not take these values (data, constraint or size), unlike
/// one that is away or busy.
pub fn refused(why: &anyhow::Error) -> bool {
    let code = why.downcast_ref::<sqlx::Error>().and_then(|e| e.as_database_error()).and_then(|e| e.code());
    code.is_some_and(|c| ["22", "23", "54"].iter().any(|class| c.starts_with(class)))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Spent {
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost: Option<f64>,
    pub helpers: i32,
}

impl Store {
    /// None when that ticket or plan already has work running.
    pub async fn start(&self, s: &Start) -> Result<Option<Attempt>> {
        let sql = "insert into attempts (product_id, plan_id, ticket_id, kind, model, fresh) values (coalesce((select product_id from tickets where id = $3), $1),$2,$3,$4,$5,$6) on conflict do nothing returning *";
        Ok(sqlx::query_as(sql).bind(s.product).bind(s.plan).bind(s.ticket).bind(s.kind).bind(s.model).bind(s.fresh).fetch_optional(&self.pool).await?)
    }

    pub async fn attempt(&self, id: i64) -> Result<Attempt> {
        found(sqlx::query_as("select * from attempts where id = $1").bind(id).fetch_optional(&self.pool).await?, "That attempt is gone.")
    }

    /// Time spent before the step's program could start does not count against it.
    pub async fn restart_clock(&self, id: i64) -> Result<Attempt> {
        sqlx::query("update attempts set started_at = now() where id = $1 and state = 'running'").bind(id).execute(&self.pool).await?;
        self.attempt(id).await
    }

    pub async fn running(&self) -> Result<Vec<Attempt>> {
        Ok(sqlx::query_as("select * from attempts where state = 'running' order by id").fetch_all(&self.pool).await?)
    }

    /// When each product last had something worked on; now for what is running.
    pub async fn last_worked(&self) -> Result<HashMap<i64, DateTime<Utc>>> {
        let rows: Vec<(i64, DateTime<Utc>)> =
            sqlx::query_as("select product_id, max(coalesce(finished_at, now())) from attempts where kind <> 'fill' group by product_id").fetch_all(&self.pool).await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn attempts_of(&self, ticket: i64) -> Result<Vec<Attempt>> {
        Ok(sqlx::query_as("select * from attempts where ticket_id = $1 order by id").bind(ticket).fetch_all(&self.pool).await?)
    }

    pub async fn attempts_of_plan(&self, plan: i64) -> Result<Vec<Attempt>> {
        Ok(sqlx::query_as("select * from attempts where plan_id = $1 order by id").bind(plan).fetch_all(&self.pool).await?)
    }

    /// What still counts for this ticket, oldest first.
    pub async fn past(&self, t: &Ticket) -> Result<Vec<Past>> {
        let rows: Vec<(StepKind, Outcome, Option<String>)> =
            sqlx::query_as("select kind, outcome, fingerprint from attempts where ticket_id = $1 and id > $2 and state = 'finished' and not returned order by id")
                .bind(t.id)
                .bind(t.tried_since)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(kind, outcome, fingerprint)| Past { kind, outcome, fingerprint }).collect())
    }

    pub async fn progress(&self, id: i64, text: &str) -> Result<()> {
        sqlx::query("update attempts set progress = $2 where id = $1 and state = 'running'").bind(id).bind(text).execute(&self.pool).await?;
        Ok(())
    }

    /// Said every few seconds while mandalia runs. A longer gap means that it or the computer was
    /// off or asleep, and a running step's start moves on by that much: it does not count.
    pub async fn seen(&self) -> Result<()> {
        let sql = "update attempts set started_at = started_at + greatest(now() - last_progress_at - interval '30 seconds', interval '0'), last_progress_at = now() where state = 'running'";
        Ok(sqlx::query(sql).execute(&self.pool).await.map(drop)?)
    }

    pub async fn spent(&self, id: i64, s: Spent) -> Result<()> {
        let sql = "update attempts set tokens_in = $2, tokens_out = $3, cost = $4, helpers = $5 where id = $1";
        sqlx::query(sql).bind(id).bind(s.tokens_in).bind(s.tokens_out).bind(s.cost).bind(s.helpers).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn input_commit(&self, id: i64, commit: &str) -> Result<()> {
        sqlx::query("update attempts set input_commit = $2 where id = $1").bind(id).bind(commit).execute(&self.pool).await?;
        Ok(())
    }

    /// False when it had already ended, so that one result is never applied twice.
    pub async fn finish(&self, id: i64, outcome: Outcome, e: &End) -> Result<bool> {
        let sql = "update attempts set state = 'finished', outcome = $2, detail = $3, fingerprint = $4, findings = $5, output_commit = $6, returned = $7, progress = null, finished_at = now() where id = $1 and state = 'running'";
        let n = sqlx::query(sql).bind(id).bind(outcome).bind(&e.detail).bind(&e.fingerprint).bind(e.findings.as_ref().map(Json)).bind(&e.output_commit).bind(e.returned).execute(&self.pool).await?;
        Ok(n.rows_affected() == 1)
    }

    pub async fn branch(&self, ticket: i64, commit: &str) -> Result<()> {
        sqlx::query("update tickets set branch_commit = $2 where id = $1").bind(ticket).bind(commit).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn plain_summary(&self, ticket: i64, text: &str) -> Result<()> {
        sqlx::query("update tickets set plain_summary = $2 where id = $1").bind(ticket).bind(text).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn merged(&self, ticket: i64, product: i64, commit: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("update tickets set merged_commit = $2 where id = $1").bind(ticket).bind(commit).execute(&mut *tx).await?;
        sqlx::query("update products set main_commit = $2, updated_at = now() where id = $1").bind(product).bind(commit).execute(&mut *tx).await?;
        event(&mut tx, Some(product), Some(ticket), "mandalia", "ticket.merged", json!({ "commit": commit })).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn main_commit(&self, product: i64, commit: &str) -> Result<()> {
        sqlx::query("update products set main_commit = $2 where id = $1").bind(product).bind(commit).execute(&self.pool).await?;
        Ok(())
    }

    /// Writes the released version, which runs now. With `keeps_stop`, a stopped product stays
    /// stopped, with its crash count; says whether that is so.
    pub async fn released(&self, product: i64, commit: &str, keeps_stop: bool) -> Result<bool> {
        // One statement, so that a stop cannot come between the look and the write.
        let sql = "update products set released_commit = $2, run_state = case when $3 and run_state = 'stopped' then run_state else 'running' end, crashes = case when $3 and run_state = 'stopped' then crashes else 0 end, updated_at = now() where id = $1 returning run_state = 'stopped'";
        Ok(sqlx::query_scalar(sql).bind(product).bind(commit).bind(keeps_stop).fetch_one(&self.pool).await?)
    }

    pub async fn run_state(&self, product: i64, s: RunState) -> Result<()> {
        sqlx::query("update products set run_state = $2, updated_at = now() where id = $1").bind(product).bind(s).execute(&self.pool).await?;
        Ok(())
    }

    /// Counts a crash and returns how many there were in the last hour.
    pub async fn crash(&self, product: i64) -> Result<i64> {
        let mut c = self.pool.acquire().await?;
        event(&mut c, Some(product), None, "mandalia", "product.crashed", json!({})).await?;
        Ok(sqlx::query_scalar("select count(*) from events where product_id = $1 and kind = 'product.crashed' and at > now() - interval '1 hour'").bind(product).fetch_one(&mut *c).await?)
    }

    pub async fn folder_note(&self, product: i64, note: Option<&str>) -> Result<()> {
        sqlx::query("update products set folder_note = $2 where id = $1 and folder_note is distinct from $2").bind(product).bind(note).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn publish_state(&self, product: i64, url: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("update products set public_url = $2, updated_at = now() where id = $1").bind(product).bind(url).execute(&mut *tx).await?;
        event(&mut tx, Some(product), None, "mandalia", "product.published", json!({ "address": url })).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn check_result(&self, tree: &str, config: &str) -> Result<Option<(bool, String)>> {
        Ok(sqlx::query_as("select passed, detail from check_results where tree_hash = $1 and config_hash = $2").bind(tree).bind(config).fetch_optional(&self.pool).await?)
    }

    /// Whether the product's checks ever passed on exactly these files. A passed row with a
    /// detail is from trying new tests on old code, where the checks were not run.
    pub async fn passed_before(&self, tree: &str) -> Result<bool> {
        Ok(sqlx::query_scalar("select exists (select 1 from check_results where tree_hash = $1 and passed and detail = '')").bind(tree).fetch_one(&self.pool).await?)
    }

    /// The ticket that is repairing this product now.
    pub async fn open_repair(&self, product: i64) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar("select id from tickets where product_id = $1 and $2 = any(labels) and status <> 'done' order by id limit 1")
            .bind(product)
            .bind(domain::ladder::REPAIRS_MAIN)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Whether a repair was ever asked for this version of main.
    pub async fn repair_filed(&self, product: i64, commit: &str) -> Result<bool> {
        Ok(sqlx::query_scalar("select exists (select 1 from events where product_id = $1 and kind = 'product.main_fails' and payload->>'commit' = $2)")
            .bind(product)
            .bind(commit)
            .fetch_one(&self.pool)
            .await?)
    }

    pub async fn save_check(&self, tree: &str, config: &str, passed: bool, detail: &str) -> Result<()> {
        sqlx::query("insert into check_results (tree_hash, config_hash, passed, detail) values ($1,$2,$3,$4) on conflict (tree_hash, config_hash) do update set passed = excluded.passed, detail = excluded.detail, at = now()")
            .bind(tree)
            .bind(config)
            .bind(passed)
            .bind(detail)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn usage(&self) -> Result<Vec<Usage>> {
        Ok(sqlx::query_as("select * from usage_readings where resets_at is null or resets_at > now() order by name").fetch_all(&self.pool).await?)
    }

    pub async fn save_usage(&self, name: &str, used: f64, resets: Option<DateTime<Utc>>) -> Result<()> {
        sqlx::query("insert into usage_readings (name, used, resets_at) values ($1,$2,$3) on conflict (name) do update set used = excluded.used, resets_at = excluded.resets_at, read_at = now()")
            .bind(name)
            .bind(used)
            .bind(resets)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Median minutes for finished steps of a kind, once there are five to go by.
    pub async fn usual_minutes(&self, kind: StepKind) -> Result<Option<f64>> {
        Ok(sqlx::query_scalar(
            "select case when count(*) >= 5 then percentile_cont(0.5) within group (order by extract(epoch from finished_at - started_at) / 60) end from attempts where kind = $1 and outcome = 'ok'",
        )
        .bind(kind)
        .fetch_one(&self.pool)
        .await?)
    }
}

impl Store {
    /// Notes that the branch was brought up to date by the engine, so that it is checked again.
    pub async fn joined(&self, product: i64, ticket: i64, commit: &str) -> Result<()> {
        sqlx::query(
            "insert into attempts (product_id, ticket_id, kind, state, outcome, detail, output_commit, finished_at) values ($1,$2,'build','finished','ok','Joined in the newest version.',$3,now())",
        )
        .bind(product)
        .bind(ticket)
        .bind(commit)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// What the person decided about a ticket, for the next brief.
    pub async fn decisions(&self, ticket: i64) -> Result<Vec<(String, String)>> {
        let rows: Vec<Question> = sqlx::query_as(
            "select q.*, null::text as product_name, null::text as ticket_key, null::text as ticket_title from questions q where ticket_id = $1 and answer is not null and kind = 'choice' order by id",
        )
        .bind(ticket)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter_map(|q| Some((q.ask.text.clone(), q.ask.options.get(q.answer? as usize)?.label.clone()))).collect())
    }
}
