//! Filling in every ticket's fields: what code can work out, and what Claude answered. None of it
//! is written into a ticket's history or raises its version, so nothing someone is typing is
//! refused. Nothing here starts, stops, moves or reorders a ticket.
use crate::{milestones::NewMilestone, *};
use chrono::{NaiveDate, TimeDelta, Utc};
use domain::fields::{Field, Known, Pick, Plan, due, pace, passed};
use domain::versions::{Item, Number, To, Version};
use domain::{results::Criterion, *};
use std::collections::{HashMap, HashSet};

/// The most tickets one look by Claude takes.
const BATCH: usize = 20;
/// The area of what only takes a newer library.
const LIBRARIES: &str = "Shared libraries";

/// What Claude judged for one ticket.
#[derive(Clone, Copy, Default)]
pub struct Judged<'a> {
    pub size: Option<i32>,
    pub milestone: Option<&'a Pick>,
    pub release: Option<&'a Pick>,
    pub area: Option<&'a Pick>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    epic: bool,
    title: String,
    status: Status,
    priority: Priority,
    rank: f64,
    waiting_to_be_sorted: bool,
    set_aside: bool,
    under_way: bool,
    no_body: bool,
    no_criteria: bool,
    estimate: Option<i32>,
    milestone_id: Option<i64>,
    no_milestone: bool,
    component_id: Option<i64>,
    release_id: Option<i64>,
    due_on: Option<NaiveDate>,
    due_worked_at: Option<Time>,
    set_by_person: Vec<String>,
    parent_id: Option<i64>,
    /// The ticket it came from, in the same product.
    source: Option<i64>,
    takes: bool,
}

/// Noticed work gets its fields when it is sorted, so it is left alone until then. A product
/// with nothing built yet is never sorted.
const UNSORTED: &str = "(t.status = 'backlog' and not t.parked and t.assignee = 'claude' and t.type <> 'epic' and p.main_commit is not null)";

fn day(d: NaiveDate) -> i64 {
    d.signed_duration_since(NaiveDate::default()).num_days()
}

fn date(day: i64) -> Option<NaiveDate> {
    NaiveDate::default().checked_add_signed(TimeDelta::try_days(day)?)
}

fn most<T: Copy + Ord + std::hash::Hash>(of: impl Iterator<Item = T>) -> Option<T> {
    let mut n: HashMap<T, usize> = HashMap::new();
    of.for_each(|x| *n.entry(x).or_default() += 1);
    n.into_iter().max_by_key(|&(x, n)| (n, x)).map(|x| x.0)
}

impl Store {
    /// Fills in what code can, for every ticket of a product. `places` is how many of its
    /// tickets are built side by side. True when something a person sees changed.
    pub async fn settle(&self, product: i64, places: usize) -> Result<bool> {
        let mut changed = self.inherit(product).await?;
        changed |= self.place_releases(product).await?;
        changed |= self.work_out_dates(product, places).await?;
        changed |= self.gather_epics(product).await?;
        Ok(changed)
    }

    async fn rows(&self, product: i64) -> Result<Vec<Row>> {
        let sql = format!(
            "select t.id, t.type = 'epic' as epic, t.title, t.status, t.priority, t.rank,
               {UNSORTED} as waiting_to_be_sorted, t.status = 'backlog' and t.parked as set_aside,
               t.status in ('in_progress','in_review') as under_way, trim(t.body) = '' as no_body, t.criteria = '[]' as no_criteria,
               t.estimate, t.milestone_id, t.no_milestone, t.component_id, t.release_id, t.due_on, t.due_worked_at, t.set_by_person, t.parent_id,
               (select s.id from tickets s where s.id = coalesce(t.reverts, t.found_from) and s.product_id = t.product_id) as source,
               t.takes is not null as takes
             from tickets t join products p on p.id = t.product_id where t.product_id = $1 order by t.id"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(product).fetch_all(&self.pool).await?)
    }

    /// Where a value is empty; never over one that is there.
    async fn fill<T>(&self, column: &'static str, ticket: i64, value: T) -> Result<bool>
    where
        T: for<'q> sqlx::Encode<'q, sqlx::Postgres> + sqlx::Type<sqlx::Postgres> + Send,
    {
        let kept = if column == "milestone_id" { " and not no_milestone" } else { "" };
        let sql = format!("update tickets set {column} = $2 where id = $1 and {column} is null{kept}");
        Ok(sqlx::query(sqlx::AssertSqlSafe(sql)).bind(ticket).bind(value).execute(&self.pool).await?.rows_affected() == 1)
    }

    /// Milestone and area from the ticket it came from, and for a library update from what it is.
    async fn inherit(&self, product: i64) -> Result<bool> {
        let rows = self.rows(product).await?;
        // What mandalia places by itself never opens a finished milestone again.
        let open: HashSet<i64> = sqlx::query_scalar("select id from milestones where product_id = $1 and finished_at is null").bind(product).fetch_all(&self.pool).await?.into_iter().collect();
        let mut changed = false;
        for t in rows.iter().filter(|t| !t.epic && !t.waiting_to_be_sorted && (t.milestone_id.is_none() && !t.no_milestone || t.component_id.is_none())) {
            let from = t.source.and_then(|s| rows.iter().find(|r| r.id == s));
            let mut milestone = from.and_then(|f| f.milestone_id).filter(|m| open.contains(m));
            let mut area = from.and_then(|f| f.component_id);
            if t.takes {
                milestone = sqlx::query_scalar(
                    "select m.id from milestones m where m.product_id = $1 and m.finished_at is null
                     order by exists (select 1 from tickets o where o.milestone_id = m.id and o.status <> 'done') desc,
                       case when exists (select 1 from tickets o where o.milestone_id = m.id and o.status <> 'done') then m.position else -m.position end limit 1",
                )
                .bind(product)
                .fetch_optional(&self.pool)
                .await?;
                if t.component_id.is_none() {
                    area = Some(self.area_named(product, LIBRARIES).await?);
                }
            }
            if let Some(m) = milestone {
                changed |= self.fill("milestone_id", t.id, m).await?;
            }
            if let Some(a) = area {
                changed |= self.fill("component_id", t.id, a).await?;
            }
        }
        Ok(changed)
    }

    /// Puts every ticket that is not an epic into a version (`domain::versions::place`).
    pub async fn place_releases(&self, product: i64) -> Result<bool> {
        let since = self.versions_from(product).await?;
        let rules: Vec<Version> = self.releases(product).await?.iter().map(Release::rules).collect();
        let items: Vec<Item> = self.planned(product).await?.iter().filter(|t| !t.waiting_to_be_sorted).map(crate::versions::Planned::item).collect();
        let waits: Vec<(i64, i64)> = sqlx::query_as("select l.from_ticket, l.to_ticket from ticket_links l join tickets t on t.id = l.from_ticket where l.kind = 'depends_on' and t.product_id = $1")
            .bind(product)
            .fetch_all(&self.pool)
            .await?;
        let moves = domain::versions::place(&rules, &items, &waits, since.timestamp_micros());
        for (ticket, to) in &moves {
            let release = match to {
                To::Version(id) => *id,
                To::New(number) => self.made_release(product, *number).await?,
            };
            let from = items.iter().find(|i| i.id == *ticket).and_then(|i| i.version);
            self.plan_into(*ticket, from, release).await?;
        }
        Ok(!moves.is_empty())
    }

    /// Seconds a point of this product's tickets took lately.
    async fn pace_of(&self, product: i64) -> Result<i64> {
        let done: Vec<(i64, i32)> = sqlx::query_as(
            "select extract(epoch from closed_at - started_at)::bigint, estimate from tickets
             where product_id = $1 and resolution = 'done' and type <> 'epic' and estimate is not null and started_at is not null order by closed_at desc limit 20",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?;
        Ok(pace(&done))
    }

    /// A date that is missing is worked out at once. One mandalia worked out is worked out again
    /// after a day, or as soon as it has passed or breaks a rule. One the person set stays.
    async fn work_out_dates(&self, product: i64, places: usize) -> Result<bool> {
        let rows = self.rows(product).await?;
        let links: Vec<(i64, i64, Option<NaiveDate>)> = sqlx::query_as(
            "select l.from_ticket, l.to_ticket, d.due_on from ticket_links l join tickets t on t.id = l.from_ticket join tickets d on d.id = l.to_ticket
             where l.kind = 'depends_on' and t.product_id = $1 and d.resolution is distinct from 'dropped' and d.resolution is distinct from 'duplicate'",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?;
        let limits: HashMap<i64, NaiveDate> =
            sqlx::query_as("select id, due_on from milestones where product_id = $1 and due_on is not null").bind(product).fetch_all(&self.pool).await?.into_iter().collect();
        let earliest: HashMap<i64, i64> = links.iter().filter_map(|l| Some((l.1, day(l.2?)))).collect();
        let now = Utc::now();
        let mut again = vec![];
        let mut open = vec![];
        // An epic with tickets takes its date from them; an empty one is dated like any other.
        let gathers: HashSet<i64> = rows.iter().filter_map(|t| t.parent_id).collect();
        for t in rows.iter().filter(|t| !(t.epic && gathers.contains(&t.id)) && t.status != Status::Done && !t.waiting_to_be_sorted) {
            let waits_for: Vec<i64> = links.iter().filter(|l| l.0 == t.id).map(|l| l.1).collect();
            let not_after = t.milestone_id.and_then(|m| limits.get(&m).copied()).map(day);
            let theirs = t.set_by_person.iter().any(|f| f == "due_on");
            let waited = waits_for.iter().filter_map(|d| earliest.get(d).copied()).max();
            let broken = t.due_on.map(day).is_some_and(|d| waited.is_some_and(|w| d < w) || not_after.is_some_and(|m| d > m && waited.is_none_or(|w| w <= m)));
            let over = t.due_on.is_some_and(|d| passed(day(d), day(now.date_naive()), not_after));
            let work = t.due_on.is_none() || (!theirs && (over || broken || t.due_worked_at.is_none_or(|w| now - w >= TimeDelta::days(1))));
            if work {
                again.push(t);
            }
            open.push(Plan {
                id: t.id,
                priority: t.priority,
                rank: t.rank,
                size: t.estimate,
                under_way: t.under_way,
                set_aside: t.set_aside,
                fixed: t.due_on.filter(|_| !work).map(day),
                not_after,
                waits_for,
            });
        }
        if again.is_empty() {
            return Ok(false);
        }
        let days = due(&open, &earliest, now.timestamp(), self.pace_of(product).await?, places);
        let mut changed = false;
        for t in again {
            let Some(on) = days.get(&t.id).copied().and_then(date) else { continue };
            // Only if it is still as it was read: the person may have set one meanwhile.
            sqlx::query("update tickets set due_on = $2, due_worked_at = now() where id = $1 and due_on is not distinct from $3").bind(t.id).bind(on).bind(t.due_on).execute(&self.pool).await?;
            changed |= t.due_on != Some(on);
        }
        Ok(changed)
    }

    /// An epic takes its milestone, version, area and date from its tickets. A finished one keeps
    /// what it has, and so does one with something the person set.
    async fn gather_epics(&self, product: i64) -> Result<bool> {
        let rows = self.rows(product).await?;
        let releases = self.releases(product).await?;
        let number = |id: i64| releases.iter().find(|r| r.id == id).and_then(|r| Number::parse(&r.name));
        let mut changed = false;
        for e in rows.iter().filter(|t| t.epic) {
            let own: Vec<&Row> = rows.iter().filter(|t| t.parent_id == Some(e.id)).collect();
            if own.is_empty() {
                let finished = releases.iter().any(|r| Some(r.id) == e.release_id && r.released_at.is_some());
                if e.status != Status::Done && (e.release_id.is_none() || finished) {
                    let next = match self.known(product).await?.releases.first() {
                        Some(r) => r.0,
                        None => {
                            let after = releases.iter().filter_map(|r| Number::parse(&r.name)).max();
                            self.made_release(product, after.map_or(Number::FIRST, |n| Number(n.0, n.1 + 1, 0))).await?
                        }
                    };
                    sqlx::query("update tickets set release_id = $2 where id = $1").bind(e.id).bind(next).execute(&self.pool).await?;
                    changed = true;
                }
                continue;
            }
            if e.no_body {
                changed |= sqlx::query("update tickets set body = $2 where id = $1 and trim(body) = ''")
                    .bind(e.id)
                    .bind(format!("The tickets inside this one make up \"{}\".", e.title))
                    .execute(&self.pool)
                    .await?
                    .rows_affected()
                    == 1;
            }
            if e.no_criteria {
                let all = [Criterion { kind: CriterionKind::Judgement, text: "Every ticket inside it is finished.".into(), run: None }];
                changed |= sqlx::query("update tickets set criteria = $2 where id = $1 and criteria = '[]'").bind(e.id).bind(Json(all)).execute(&self.pool).await?.rows_affected() == 1;
            }
            let done = e.status == Status::Done;
            let theirs = |f: &str| e.set_by_person.iter().any(|x| x == f);
            let milestone = most(own.iter().filter_map(|t| t.milestone_id));
            let area = most(own.iter().filter_map(|t| t.component_id));
            let release = own.iter().filter_map(|t| t.release_id).max_by_key(|r| number(*r));
            let latest = own.iter().filter_map(|t| t.due_on).max();
            for (column, value, old) in [("milestone_id", milestone, e.milestone_id), ("component_id", area, e.component_id), ("release_id", release, e.release_id)] {
                let Some(value) = value.filter(|v| old != Some(*v) && !(old.is_some() && (done || theirs(column)))) else { continue };
                let sql = format!("update tickets set {column} = $2 where id = $1");
                sqlx::query(sqlx::AssertSqlSafe(sql)).bind(e.id).bind(value).execute(&self.pool).await?;
                changed = true;
            }
            if let Some(on) = latest.filter(|on| !done && e.due_on != Some(*on) && !(e.due_on.is_some() && theirs("due_on"))) {
                sqlx::query("update tickets set due_on = $2 where id = $1").bind(e.id).bind(on).execute(&self.pool).await?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// What a product has to choose from.
    pub async fn known(&self, product: i64) -> Result<Known> {
        let releases = self.releases(product).await?;
        let finished = releases.iter().filter(|r| r.released_at.is_some()).filter_map(|r| Number::parse(&r.name)).max();
        let open = releases.iter().filter(|r| r.released_at.is_none() && Number::parse(&r.name).is_some_and(|n| finished.is_none_or(|f| n > f)));
        Ok(Known {
            milestones: sqlx::query_as("select id, name from milestones where product_id = $1 and finished_at is null order by position").bind(product).fetch_all(&self.pool).await?,
            releases: open.rev().map(|r| (r.id, r.name.clone())).collect(),
            finished,
            areas: self.areas(product).await?.into_iter().map(|c| (c.id, if c.description.is_empty() { c.name } else { format!("{} ({})", c.name, c.description) })).collect(),
        })
    }

    async fn area_named(&self, product: i64, name: &str) -> Result<i64> {
        let there = self.components(product).await?.into_iter().find(|c| c.name.to_lowercase() == name.trim().to_lowercase());
        match there {
            Some(c) => Ok(c.id),
            None => self.add_component(product, name).await,
        }
    }

    /// Writes what Claude judged. Size, milestone and area go where there is none. The version
    /// replaces one mandalia planned, not the person's, and not that of a finished ticket.
    pub async fn assign(&self, ticket: i64, j: Judged<'_>) -> Result<()> {
        let (product, epic): (i64, bool) = sqlx::query_as("select product_id, type = 'epic' from tickets where id = $1").bind(ticket).fetch_one(&self.pool).await?;
        if let Some(size) = j.size.filter(|_| !epic) {
            self.fill("estimate", ticket, size).await?;
        }
        if let Some(pick) = j.milestone {
            let id = match pick {
                Pick::Id(id) => sqlx::query_scalar("select id from milestones where id = $1 and product_id = $2").bind(id).bind(product).fetch_optional(&self.pool).await?,
                Pick::New(name) => {
                    let there =
                        sqlx::query_scalar("select id from milestones where product_id = $1 and lower(name) = lower($2) and finished_at is null order by id limit 1").bind(product).bind(name.trim());
                    Some(match there.fetch_optional(&self.pool).await? {
                        Some(id) => id,
                        None => self.add_milestone(product, &NewMilestone::named(name)).await?,
                    })
                }
            };
            if let Some(id) = id {
                self.fill("milestone_id", ticket, id).await?;
            }
        }
        if let Some(pick) = j.area {
            let id = match pick {
                Pick::Id(id) => sqlx::query_scalar("select id from components where id = $1 and product_id = $2").bind(id).bind(product).fetch_optional(&self.pool).await?,
                Pick::New(name) => Some(self.area_named(product, name).await?),
            };
            if let Some(id) = id {
                self.fill("component_id", ticket, id).await?;
            }
        }
        if let Some(pick) = j.release {
            let id = match pick {
                Pick::Id(id) => Some(*id),
                Pick::New(name) => match Number::parse(name) {
                    Some(n) => Some(self.made_release(product, n).await?),
                    None => None,
                },
            };
            sqlx::query(
                "update tickets set release_id = r.id from releases r where tickets.id = $1 and r.id = $2 and r.product_id = tickets.product_id and r.released_at is null
                 and tickets.status <> 'done' and not (tickets.release_id is not null and 'release_id' = any(set_by_person))",
            )
            .bind(ticket)
            .bind(id)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    /// Tickets that lack what only Claude can judge.
    pub async fn unfilled(&self, product: i64) -> Result<Vec<Ticket>> {
        let unsorted: HashSet<i64> = self.rows(product).await?.into_iter().filter(|t| t.waiting_to_be_sorted).map(|t| t.id).collect();
        let all = self.tickets_where("and t.product_id = $1", product).await?;
        let gathers: HashSet<i64> = all.iter().filter_map(|t| t.parent_id).collect();
        let judged = |f: &Field| !matches!(f, Field::Release | Field::Due);
        Ok(all.into_iter().filter(|t| t.lacks.iter().any(judged) && !unsorted.contains(&t.id) && !(t.kind == TicketType::Epic && gathers.contains(&t.id))).take(BATCH).collect())
    }

    /// The description and criteria of a ticket that has none.
    pub async fn describe(&self, ticket: i64, body: Option<&str>, criteria: &[Criterion]) -> Result<()> {
        sqlx::query("update tickets set body = case when trim(body) = '' then coalesce($2, body) else body end, criteria = case when criteria = '[]' then $3 else criteria end where id = $1")
            .bind(ticket)
            .bind(body.map(str::trim))
            .bind(Json(criteria))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn fills(&self, product: i64) -> Result<Vec<Attempt>> {
        Ok(sqlx::query_as("select * from attempts where product_id = $1 and kind = 'fill' order by id desc limit 5").bind(product).fetch_all(&self.pool).await?)
    }

    /// mandalia's own versions are finished outside it. The running one is, and all before it.
    /// `not_in_it` are tickets that were finished after it was made, so they wait for the next.
    pub async fn finished_through(&self, product: i64, running: &str, not_in_it: &[i64]) -> Result<()> {
        let Some(number) = Number::parse(running) else { return Ok(()) };
        if self.releases(product).await?.iter().any(|r| r.released_at.is_some() && Number::parse(&r.name).is_some_and(|n| n >= number)) {
            return Ok(());
        }
        self.made_release(product, number).await?;
        if !not_in_it.is_empty() {
            self.move_on(product, number, not_in_it).await?;
        }
        for r in self.releases(product).await? {
            if r.released_at.is_none() && Number::parse(&r.name).is_some_and(|n| n <= number) {
                self.finish_release(r.id, "", None, None).await?;
            }
        }
        Ok(())
    }

    /// A version of mandalia itself went out with these tickets. What else was planned into it
    /// moves on to the next.
    pub async fn release_done(&self, product: i64, version: &str, keys: &[String]) -> Result<()> {
        let Some(number) = Number::parse(version) else { return refuse("bad_version", "A version is a number, such as 0.2.0.") };
        // A title in the history may name a ticket that is not here, so none is missed for it.
        // It may also write the key the way it was then.
        let mut now = vec![];
        for k in keys {
            now.push(self.current_key(k).await);
        }
        let went: Vec<i64> =
            sqlx::query_scalar("select t.id from tickets t join products p on p.id = t.product_id where t.product_id = $1 and t.status = 'done' and p.key || '-' || t.number = any($2)")
                .bind(product)
                .bind(&now)
                .fetch_all(&self.pool)
                .await?;
        let id = self.made_release(product, number).await?;
        sqlx::query("update tickets set release_id = $2 where id = any($1) and type <> 'epic'").bind(&went).bind(id).execute(&self.pool).await?;
        self.finish_release(id, "", None, None).await?;
        let left: Vec<i64> = sqlx::query_scalar("select id from tickets where release_id = $1 and type <> 'epic' and not id = any($2) and (status <> 'done' or merged_commit is not null)")
            .bind(id)
            .bind(&went)
            .fetch_all(&self.pool)
            .await?;
        if !left.is_empty() {
            self.move_on(product, number, &left).await?;
        }
        Ok(())
    }

    /// Into the next version after `number`.
    async fn move_on(&self, product: i64, number: Number, tickets: &[i64]) -> Result<()> {
        let next = self.releases(product).await?.iter().filter(|r| r.released_at.is_none()).filter_map(|r| Some((Number::parse(&r.name)?, r.id))).filter(|r| r.0 > number).min();
        let next = match next {
            Some(n) => n.1,
            None => self.made_release(product, Number(number.0, number.1 + 1, 0)).await?,
        };
        sqlx::query("update tickets set release_id = $2 where id = any($1)").bind(tickets).bind(next).execute(&self.pool).await?;
        Ok(())
    }
}
