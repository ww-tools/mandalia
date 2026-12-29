//! Settings, problems, schedules, views, rules and reports.
use crate::*;
use chrono::{DateTime, NaiveDate, Utc};
use domain::*;

#[derive(Clone, Debug, serde::Serialize, sqlx::FromRow, TS)]
#[ts(export)]
pub struct Day {
    pub day: NaiveDate,
    /// Points not finished at the end of the day.
    pub left: i64,
    /// Points finished that day.
    pub finished: i64,
}
use ts_rs::TS;

impl Store {
    pub async fn settings(&self) -> Result<Settings> {
        let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'all'").fetch_optional(&self.pool).await?;
        let mut s: Settings = match v {
            Some(v) => serde_json::from_value(v).context("The saved settings could not be read")?,
            None => Settings::default(),
        };
        s.keep_to(&looks::LOOKS);
        Ok(s)
    }

    pub async fn save_settings(&self, s: &Settings) -> Result<()> {
        if let Err(why) = s.check(&looks::LOOKS) {
            return refuse("bad_setting", why);
        }
        sqlx::query("insert into settings values ('all', $1) on conflict (key) do update set value = excluded.value").bind(Json(s)).execute(&self.pool).await?;
        Ok(())
    }

    /// Something small kept beside the settings. None when there is none.
    pub async fn kept(&self, key: &str) -> Result<Option<Value>> {
        Ok(sqlx::query_scalar("select value from settings where key = $1").bind(key).fetch_optional(&self.pool).await?)
    }

    /// Keeps it, or with None forgets it.
    pub async fn keep(&self, key: &str, value: Option<&Value>) -> Result<()> {
        let query = match value {
            Some(v) => sqlx::query("insert into settings values ($1, $2) on conflict (key) do update set value = excluded.value").bind(key).bind(Json(v)),
            None => sqlx::query("delete from settings where key = $1").bind(key),
        };
        query.execute(&self.pool).await?;
        Ok(())
    }

    pub async fn problem(&self, fingerprint: &str, message: &str, fix: &str) -> Result<()> {
        sqlx::query("insert into problems (fingerprint, message, fix) values ($1,$2,$3) on conflict (fingerprint) do update set message = $2, fix = $3, last_at = now(), closed_at = null, count = case when problems.closed_at is null then problems.count + 1 else 1 end")
            .bind(fingerprint)
            .bind(message)
            .bind(fix)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn solved(&self, fingerprint: &str) -> Result<()> {
        sqlx::query("update problems set closed_at = now() where fingerprint = $1 and closed_at is null").bind(fingerprint).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn problems(&self) -> Result<Vec<Problem>> {
        Ok(sqlx::query_as("select * from problems where closed_at is null order by first_at").fetch_all(&self.pool).await?)
    }

    pub async fn schedules(&self, product: Option<i64>) -> Result<Vec<Schedule>> {
        Ok(sqlx::query_as("select s.* from schedules s join products p on p.id = s.product_id where p.removed_at is null and ($1::bigint is null or s.product_id = $1) order by s.id")
            .bind(product)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Makes a product's schedules match its manifest, keeping history and the on or off switch.
    pub async fn sync_schedules(&self, product: i64, all: &[(String, String, String, String)]) -> Result<()> {
        let names: Vec<&String> = all.iter().map(|s| &s.0).collect();
        let mut tx = self.pool.begin().await?;
        sqlx::query("delete from schedules where product_id = $1 and name <> all($2)").bind(product).bind(&names).execute(&mut *tx).await?;
        for (name, cron, zone, command) in all {
            sqlx::query(
                "insert into schedules (product_id, name, cron, timezone, command) values ($1,$2,$3,$4,$5) on conflict (product_id, name) do update
                 set next_run_at = case when schedules.cron = $3 and schedules.timezone = $4 then schedules.next_run_at end, cron = $3, timezone = $4, command = $5",
            )
            .bind(product)
            .bind(name)
            .bind(cron)
            .bind(zone)
            .bind(command)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn schedule_next(&self, id: i64, next: DateTime<Utc>) -> Result<()> {
        sqlx::query("update schedules set next_run_at = $2 where id = $1").bind(id).bind(next).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn schedule_ran(&self, id: i64, ok: bool, output: &str) -> Result<()> {
        sqlx::query("update schedules set last_run_at = now(), last_ok = $2, last_output = $3 where id = $1").bind(id).bind(ok).bind(output).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn schedule_switch(&self, id: i64, on: bool) -> Result<()> {
        sqlx::query("update schedules set enabled = $2, next_run_at = null where id = $1").bind(id).bind(on).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn views(&self) -> Result<Vec<SavedView>> {
        Ok(sqlx::query_as("select * from saved_views order by name").fetch_all(&self.pool).await?)
    }

    pub async fn save_view(&self, name: &str, query: &str) -> Result<()> {
        if name.trim().is_empty() {
            return refuse("empty_name", "Give the view a name.");
        }
        sqlx::query("insert into saved_views (name, query) values ($1,$2) on conflict (name) do update set query = excluded.query").bind(name.trim()).bind(query).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn drop_view(&self, id: i64) -> Result<()> {
        sqlx::query("delete from saved_views where id = $1").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn rules(&self) -> Result<Vec<RuleRow>> {
        Ok(sqlx::query_as("select * from automation_rules order by id").fetch_all(&self.pool).await?)
    }

    pub async fn save_rule(&self, id: Option<i64>, name: &str, rule: &Rule, enabled: bool) -> Result<()> {
        if name.trim().is_empty() || rule.actions.is_empty() {
            return refuse("empty_rule", "A rule needs a name and something to do.");
        }
        match id {
            Some(id) => sqlx::query("update automation_rules set name = $2, rule = $3, enabled = $4 where id = $1").bind(id).bind(name).bind(Json(rule)).bind(enabled).execute(&self.pool).await?,
            None => sqlx::query("insert into automation_rules (name, rule, enabled) values ($1,$2,$3)").bind(name).bind(Json(rule)).bind(enabled).execute(&self.pool).await?,
        };
        Ok(())
    }

    pub async fn drop_rule(&self, id: i64) -> Result<()> {
        sqlx::query("delete from automation_rules where id = $1").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn events_after(&self, id: i64) -> Result<Vec<Event>> {
        Ok(sqlx::query_as("select * from events where id > $1 order by id limit 200").bind(id).fetch_all(&self.pool).await?)
    }

    pub async fn last_event(&self) -> Result<i64> {
        Ok(sqlx::query_scalar("select coalesce(max(id), 0) from events").fetch_one(&self.pool).await?)
    }

    pub async fn product_events(&self, product: i64) -> Result<Vec<Event>> {
        Ok(sqlx::query_as("select * from events where product_id = $1 order by id desc limit 200").bind(product).fetch_all(&self.pool).await?)
    }

    /// Unclosed tickets whose due date, set by the person, has passed and that were not yet noticed.
    /// A date mandalia worked out is no promise: it neither fills the history nor fires a rule.
    pub async fn overdue(&self) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar("select id from tickets t where due_on < current_date and 'due_on' = any(set_by_person) and status <> 'done' and not exists (select 1 from events e where e.ticket_id = t.id and e.kind = 'ticket.overdue' and e.at > t.due_on)").fetch_all(&self.pool).await?)
    }

    pub async fn note(&self, product: Option<i64>, ticket: Option<i64>, actor: &str, kind: &str, payload: Value) -> Result<()> {
        let mut c = self.pool.acquire().await?;
        event(&mut c, product, ticket, actor, kind, payload).await
    }

    /// Points left and finished for each of the last `days` days. A ticket with no estimate counts as 1.
    pub async fn burndown(&self, product: i64, milestone: Option<i64>, days: i32) -> Result<Vec<Day>> {
        Ok(sqlx::query_as(
            "select d::date as day,
              coalesce(sum(coalesce(t.estimate,1)) filter (where t.created_at < d + interval '1 day' and (t.closed_at is null or t.closed_at >= d + interval '1 day')),0)::bigint as left,
              coalesce(sum(coalesce(t.estimate,1)) filter (where t.closed_at >= d and t.closed_at < d + interval '1 day' and t.resolution = 'done'),0)::bigint as finished
             from generate_series(greatest(current_date - ($3 - 1), (select min(created_at)::date from tickets where product_id = $1)), current_date, interval '1 day') d
             left join tickets t on t.product_id = $1 and t.type <> 'epic' and ($2::bigint is null or t.milestone_id = $2) group by d order by d",
        )
        .bind(product)
        .bind(milestone)
        .bind(days)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn told_milestones(&self) -> Result<Vec<MilestoneRow>> {
        let ready: Vec<MilestoneRow> = self.milestones(None).await?.into_iter().filter(|m| m.finished_at.is_some() && m.done > 0).collect();
        let mut news = vec![];
        for m in ready {
            let n = sqlx::query("update milestones set told_at = now() where id = $1 and told_at is null").bind(m.id).execute(&self.pool).await?;
            if n.rows_affected() == 1 {
                news.push(m);
            }
        }
        Ok(news)
    }

    pub async fn remembered(&self, key: &str) -> Result<Option<(i32, Value)>> {
        Ok(sqlx::query_as("select status, response from idempotency where key = $1 and at > now() - interval '1 day'").bind(key).fetch_optional(&self.pool).await?)
    }

    pub async fn remember(&self, key: &str, status: i32, response: &Value) -> Result<()> {
        sqlx::query("insert into idempotency (key, status, response) values ($1,$2,$3) on conflict do nothing").bind(key).bind(status).bind(response).execute(&self.pool).await?;
        Ok(())
    }

    /// One open question about publishing a product at a time.
    pub async fn publish_question(&self, product: i64, kind: QuestionKind, ask: &domain::results::Ask, why: &str) -> Result<()> {
        let open: bool = sqlx::query_scalar("select exists (select 1 from questions where product_id = $1 and kind in ('publish','publish_new') and answered_at is null)")
            .bind(product)
            .fetch_one(&self.pool)
            .await?;
        if !open {
            sqlx::query("insert into questions (product_id, kind, ask, why) values ($1,$2,$3,$4)").bind(product).bind(kind).bind(Json(ask)).bind(why).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// One question about usage at a time, not tied to a ticket.
    pub async fn usage_question(&self, ask: &domain::results::Ask, until: DateTime<Utc>) -> Result<()> {
        let open: bool = sqlx::query_scalar("select exists (select 1 from questions where kind = 'usage' and (answered_at is null or default_at > now()))").fetch_one(&self.pool).await?;
        if !open {
            sqlx::query("insert into questions (kind, ask, default_at) values ($1,$2,$3)").bind(QuestionKind::Usage).bind(Json(ask)).bind(until).execute(&self.pool).await?;
        }
        Ok(())
    }

    /// Questions nobody answered in time take their recommended answer.
    pub async fn overdue_questions(&self) -> Result<Vec<Question>> {
        Ok(self.questions().await?.into_iter().filter(|q| q.default_at.is_some_and(|d| d <= Utc::now())).collect())
    }
}
