//! Settings, problems, schedules, views, rules and reports.
use crate::*;
use chrono::{DateTime, NaiveDate, Utc};
use domain::*;
use ts_rs::TS;

/// Every figure of the reports page, for one product or for all.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Report {
    /// Finished in the period, and in the one before it. None when the work is younger than that.
    pub finished: i64,
    pub before: Option<i64>,
    pub building: i64,
    pub waits: i64,
    /// Not finished and not set aside, and in how many days that is done at the pace of late.
    pub rest: i64,
    pub days_left: Option<i64>,
    /// How far apart the points of `over` are: hour, day or week.
    pub unit: String,
    pub over: Vec<Point>,
    pub days: Vec<FinishedDay>,
    /// From start to finish, quickest first, with the middle one and what 9 of 10 stay within.
    pub took: Vec<Took>,
    pub middle: Option<f64>,
    pub slow: Option<f64>,
    /// Of the `tried` tickets that Claude built, those no check or review sent back.
    pub passed: i64,
    pub tried: i64,
    pub stops: Vec<Stop>,
    /// Open tickets. An area without an id gathers those in none.
    pub areas: Vec<Place>,
    pub milestones: Vec<Place>,
    pub products: Vec<Compared>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Point {
    pub at: DateTime<Utc>,
    pub known: i64,
    pub finished: i64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct FinishedDay {
    pub day: NaiveDate,
    pub tickets: Vec<Finished>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Finished {
    pub key: String,
    pub title: String,
    /// new, repair or small.
    pub kind: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Took {
    pub key: String,
    pub title: String,
    pub hours: f64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Stop {
    /// The step that sent the work back. None when something else got in the way.
    pub step: Option<StepKind>,
    pub outcome: Outcome,
    pub tickets: i64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Place {
    pub id: Option<i64>,
    pub name: String,
    pub open: i64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct Compared {
    pub key: String,
    pub name: String,
    pub finished: i64,
    pub open: i64,
    pub waits: i64,
    pub middle: Option<f64>,
    /// How long Claude worked on it in the period.
    pub seconds: f64,
}

/// $1 product or null, $2 milestone or null, $3 days, $4 the person's time zone.
const REPORT: &str = "
with z as (select coalesce((select name from pg_timezone_names where name = $4), 'UTC') as z),
every as (
  select t.id, t.product_id, p.key || '-' || t.number as key, t.title, t.status, t.component_id, t.milestone_id, t.created_at, t.started_at,
    case t.type when 'story' then 'new' when 'bug' then 'repair' else 'small' end as kind,
    case when t.status = 'done' and t.resolution = 'done' then t.closed_at end as done_at,
    case when t.status = 'done' and t.resolution is distinct from 'done' then t.closed_at end as gone_at,
    t.status = 'backlog' and t.parked as aside,
    -- An undone ticket and the one that undoes it are neither work nor something finished.
    t.reverts is null and not exists (select 1 from tickets u where u.reverts = t.id and u.resolution is distinct from 'dropped') as counts
  from tickets t join products p on p.id = t.product_id and p.removed_at is null where t.type <> 'epic'),
mine as (select * from every where ($1::bigint is null or product_id = $1) and ($2::bigint is null or milestone_id = $2)),
w as (select z, today, first, (today - ($3::int - 1))::timestamp at time zone z as since, (today - (2 * $3::int - 1))::timestamp at time zone z as earlier,
    case when now() - first < interval '4 days' then 'hour' when now() - first >= interval '60 days' then 'week' else 'day' end as unit
  from (select z, (now() at time zone z)::date as today, (select min(created_at) from mine where counts) as first from z) a),
done as (select m.* from mine m, w where m.counts and m.done_at >= w.since),
took as (select key, title, (extract(epoch from done_at - started_at) / 3600)::float8 as hours from done where done_at >= started_at),
built as (select exists (select 1 from attempts a where a.ticket_id = d.id and a.outcome = 'work') as sent_back from done d
  where exists (select 1 from attempts a where a.ticket_id = d.id and a.kind = 'build')),
pace as (select count(*) filter (where status <> 'done' and not aside) as rest,
    count(*) filter (where counts and done_at >= now() - interval '14 days') as recent,
    extract(epoch from now() - (select first from w)) / 86400 as age from mine)
select jsonb_build_object(
  'finished', (select count(*) from done),
  'before', (select case when w.first < w.earlier then (select count(*) from mine m where m.counts and m.done_at >= w.earlier and m.done_at < w.since) end from w),
  'building', (select count(*) from mine where status in ('in_progress', 'in_review')),
  'waits', (select count(*) from mine where status = 'needs_you'),
  'rest', (select rest from pace),
  'days_left', (select case when rest > 0 and recent >= 3 and age >= 2 then ceil(rest * least(age, 14) / recent)::bigint end from pace),
  'unit', (select unit from w),
  -- One point before the first ticket, so that there are always two.
  'over', (select coalesce(jsonb_agg(x order by x.at), '[]') from (
      select g at time zone w.z as at,
        count(m.id) filter (where m.created_at <= e and (m.gone_at is null or m.gone_at > e)) as known,
        count(m.id) filter (where m.done_at <= e) as finished
      from w cross join lateral generate_series(date_trunc(w.unit, w.first at time zone w.z) - ('1 ' || w.unit)::interval,
          date_trunc(w.unit, now() at time zone w.z), ('1 ' || w.unit)::interval) g
        cross join lateral (select least((g + ('1 ' || w.unit)::interval) at time zone w.z, now()) as e) b
        left join mine m on m.counts
      group by g, w.z) x),
  'days', (select jsonb_agg(x order by x.day) from (
      select g::date as day, coalesce(jsonb_agg(jsonb_build_object('key', d.key, 'title', d.title, 'kind', d.kind) order by d.done_at) filter (where d.id is not null), '[]') as tickets
      from w cross join lateral generate_series(greatest(w.today - ($3::int - 1), least((w.first at time zone w.z)::date, w.today - 6)), w.today, interval '1 day') g
        left join done d on (d.done_at at time zone w.z)::date = g::date
      group by g) x),
  'took', (select coalesce(jsonb_agg(t order by t.hours), '[]') from took t),
  'middle', (select percentile_cont(0.5) within group (order by hours) from took),
  'slow', (select percentile_cont(0.9) within group (order by hours) from took),
  'passed', (select count(*) filter (where not sent_back) from built),
  'tried', (select count(*) from built),
  'stops', (select coalesce(jsonb_agg(x order by x.tickets desc, x.step, x.outcome), '[]') from (
      select case when a.outcome = 'work' then a.kind end as step, a.outcome, count(distinct m.id) as tickets from attempts a join mine m on m.id = a.ticket_id, w
      where a.started_at >= w.since and a.outcome not in ('ok', 'stopped') group by 1, a.outcome order by tickets desc, step, a.outcome limit 4) x),
  'areas', (select coalesce(jsonb_agg(x order by x.open desc, x.name), '[]') from (
      select c.id, coalesce(c.name, '') as name, count(*) as open from mine m left join components c on c.id = m.component_id
      where $1::bigint is not null and m.status <> 'done' group by c.id) x),
  'milestones', (select coalesce(jsonb_agg(x order by x.position, x.id), '[]') from (
      select s.id, s.name, s.position, count(*) as open from mine m join milestones s on s.id = m.milestone_id
      where $1::bigint is not null and m.status <> 'done' group by s.id) x),
  'products', (select coalesce(jsonb_agg(x order by x.name), '[]') from (
      select p.key, p.name,
        count(*) filter (where e.counts and e.done_at >= w.since) as finished,
        count(*) filter (where e.status <> 'done') as open,
        count(*) filter (where e.status = 'needs_you') as waits,
        percentile_cont(0.5) within group (order by (extract(epoch from e.done_at - e.started_at) / 3600)::float8)
          filter (where e.counts and e.done_at >= w.since and e.done_at >= e.started_at) as middle,
        (select coalesce(sum(extract(epoch from coalesce(a.finished_at, now()) - a.started_at)), 0)::float8
          from attempts a where a.product_id = p.id and a.model is not null and a.started_at >= w.since) as seconds
      from every e join products p on p.id = e.product_id, w group by p.id, w.since) x))
";

/// A schedule as it is shown, with the key of the ticket it filed.
const SCHEDULES: &str = "select s.*, s.files_ticket is not null as checks,
  (select o.key || '-' || t.number from tickets t join products o on o.id = t.product_id where t.id = s.ticket_id) as ticket
  from schedules s join products p on p.id = s.product_id";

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
        let sql = format!("{SCHEDULES} where p.removed_at is null and ($1::bigint is null or s.product_id = $1) order by s.id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(product).fetch_all(&self.pool).await?)
    }

    pub(crate) async fn schedule(&self, id: i64) -> Result<Schedule> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{SCHEDULES} where s.id = $1"))).bind(id).fetch_one(&self.pool).await?)
    }

    /// Makes a product's schedules match its manifest, keeping history and the on or off switch.
    pub async fn sync_schedules(&self, product: i64, all: &[(String, String, String, String, Option<serde_json::Value>)]) -> Result<()> {
        let names: Vec<&String> = all.iter().map(|s| &s.0).collect();
        let mut tx = self.pool.begin().await?;
        sqlx::query("delete from schedules where product_id = $1 and name <> all($2)").bind(product).bind(&names).execute(&mut *tx).await?;
        for (name, cron, zone, command, files) in all {
            sqlx::query(
                "insert into schedules (product_id, name, cron, timezone, command, files_ticket) values ($1,$2,$3,$4,$5,$6) on conflict (product_id, name) do update
                 set next_run_at = case when schedules.cron = $3 and schedules.timezone = $4 then schedules.next_run_at end, cron = $3, timezone = $4, command = $5, files_ticket = $6",
            )
            .bind(product)
            .bind(name)
            .bind(cron)
            .bind(zone)
            .bind(command)
            .bind(files)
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
        // Switching it on also starts a check again that stopped.
        sqlx::query(
            "update schedules set enabled = $2, next_run_at = null, repeats = case when $2 and stopped is not null then 0 else repeats end,
                     judged = judged or ($2 and stopped is not null), stopped = case when not $2 then stopped end where id = $1",
        )
        .bind(id)
        .bind(on)
        .execute(&self.pool)
        .await?;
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

    /// The reports of one product (also narrowed to a milestone) or of all, over the last `days`
    /// days as they fall in `zone`. Sizes do not count: every ticket is one.
    pub async fn report(&self, product: Option<i64>, milestone: Option<i64>, days: i32, zone: &str) -> Result<Report> {
        let query = sqlx::query_scalar::<_, Json<Report>>(REPORT).bind(product).bind(milestone).bind(days).bind(zone);
        Ok(query.fetch_one(&self.pool).await?.0)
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
