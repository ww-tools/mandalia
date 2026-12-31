use crate::*;
use chrono::{DateTime, NaiveDate, Utc};
use domain::fields::{Has, missing};
use domain::results::{Ask, Criterion};
use domain::sources::Source;
use domain::tickets::{Candidate, can_be_built, cycle, never_starts, person_may_move, with_something_to_try};
use domain::*;
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use ts_rs::TS;

const SELECT: &str = "select t.*, p.key || '-' || t.number as key, 'release_id' = any(t.set_by_person) as release_by_person,
  array(select split_part(op.key, '~', 1) || '-' || o.number from old_numbers o join products op on op.id = o.product_id where o.ticket_id = t.id order by 1) as old_keys,
  coalesce((select array_agg(dp.key || '-' || d.number order by dp.key, d.number) from ticket_links l join tickets d on d.id = l.to_ticket
     join products dp on dp.id = d.product_id where l.from_ticket = t.id and l.kind = 'depends_on' and d.status <> 'done'), '{}') as waits_for,
  a.kind as working_on, a.model as working_model, a.started_at as working_since, a.progress as progress
  from tickets t join products p on p.id = t.product_id
  left join attempts a on a.ticket_id = t.id and a.state = 'running'
  where p.removed_at is null ";

#[derive(Clone, Debug, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    pub product: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub priority: Option<String>,
    pub assignee: Option<Assignee>,
    pub label: Option<String>,
    pub milestone: Option<i64>,
    pub release: Option<i64>,
    pub area: Option<i64>,
    pub q: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(deny_unknown_fields)]
pub struct NewTicket {
    pub product: String,
    pub title: String,
    pub body: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<TicketType>,
    pub priority: Option<Priority>,
    pub assignee: Option<Assignee>,
    pub status: Option<Status>,
    pub estimate: Option<i32>,
    pub milestone_id: Option<i64>,
    pub release_id: Option<i64>,
    pub component_id: Option<i64>,
    pub due_on: Option<NaiveDate>,
    pub parent: Option<String>,
    pub labels: Option<Vec<String>>,
    pub criteria: Option<Vec<Criterion>>,
    pub depends_on: Option<Vec<String>>,
}

/// What becomes of a ticket whose every try failed, in words for its comments and its brief.
pub struct GiveUp {
    /// The simpler version, for the first time.
    pub body: String,
    pub criteria: Vec<Criterion>,
    pub simpler: String,
    /// The comment when that was done already.
    pub aside: String,
    /// Set aside without trying a simpler version first.
    pub at_once: bool,
}

/// What an update ticket for a library says.
pub struct Update<'a> {
    pub library: &'a str,
    pub tree: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub works: &'a str,
}

/// Tells "leave it" (missing) from "clear it" (null).
pub(crate) fn given<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Clone, Debug, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(default, deny_unknown_fields)]
pub struct Edit {
    /// The version the person was looking at.
    pub version: Option<i32>,
    pub title: Option<String>,
    pub body: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<TicketType>,
    pub priority: Option<Priority>,
    pub assignee: Option<Assignee>,
    pub labels: Option<Vec<String>>,
    pub criteria: Option<Vec<Criterion>>,
    #[serde(deserialize_with = "given")]
    pub estimate: Option<Option<i32>>,
    #[serde(deserialize_with = "given")]
    pub due_on: Option<Option<NaiveDate>>,
    #[serde(deserialize_with = "given")]
    pub component_id: Option<Option<i64>>,
    #[serde(deserialize_with = "given")]
    pub milestone_id: Option<Option<i64>>,
    #[serde(deserialize_with = "given")]
    pub release_id: Option<Option<i64>>,
    #[serde(deserialize_with = "given")]
    pub parent_id: Option<Option<i64>>,
}

/// Fills in what is worked out from a ticket and not stored.
fn told(mut t: Ticket) -> Ticket {
    t.cannot_start = never_starts(t.status, t.assignee, t.kind == TicketType::Epic, &t.criteria);
    t.lacks = missing(&Has {
        epic: t.kind == TicketType::Epic,
        closed: t.status == Status::Done,
        description: !t.body.trim().is_empty(),
        finished_when: !t.criteria.is_empty(),
        size: t.estimate.is_some(),
        milestone: t.milestone_id.is_some() || t.no_milestone,
        release: t.release_id.is_some(),
        area: t.component_id.is_some(),
        due: t.due_on.is_some(),
    });
    t
}

fn list(s: &Option<String>) -> Option<Vec<String>> {
    s.as_ref().filter(|s| !s.is_empty()).map(|s| s.split(',').map(str::to_owned).collect())
}

/// One picture of a review, ready to be kept.
pub struct Shown {
    pub name: String,
    pub media_type: &'static str,
    pub size: i64,
    pub hash: String,
    pub criterion: String,
}

impl Store {
    pub async fn tickets(&self, f: &Filter) -> Result<Vec<Ticket>> {
        let sql = format!(
            "{SELECT} and ($1::text is null or p.id = product_of($1)) and ($2::text[] is null or t.status = any($2)) and ($3::text[] is null or t.type = any($3))
             and ($4::text[] is null or t.priority = any($4)) and ($5::text is null or t.assignee = $5) and ($6::text is null or $6 = any(t.labels))
             and ($7::bigint is null or t.milestone_id = $7) and ($9::bigint is null or t.release_id = $9) and ($10::bigint is null or t.component_id = $10)
             and ($8::text is null or t.search @@ websearch_to_tsquery('english', $8) or t.title ilike '%' || $8 || '%' or t.id = ticket_of(product_of(split_part($8, '-', 1)), split_part($8, '-', 2)))
             order by t.rank, t.id limit 2000"
        );
        let found: Vec<Ticket> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(&f.product)
            .bind(list(&f.status))
            .bind(list(&f.kind))
            .bind(list(&f.priority))
            .bind(f.assignee.map(Assignee::as_str))
            .bind(&f.label)
            .bind(f.milestone)
            .bind(f.q.as_ref().filter(|q| !q.trim().is_empty()))
            .bind(f.release)
            .bind(f.area)
            .fetch_all(&self.pool)
            .await?;
        Ok(found.into_iter().map(told).collect())
    }

    /// `rest` is a fixed condition on one number, never text from outside.
    pub(crate) async fn tickets_where(&self, rest: &'static str, n: i64) -> Result<Vec<Ticket>> {
        let found: Vec<Ticket> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} {rest} order by t.id"))).bind(n).fetch_all(&self.pool).await?;
        Ok(found.into_iter().map(told).collect())
    }

    pub async fn ticket(&self, id: i64) -> Result<Ticket> {
        Ok(told(sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} and t.id = $1"))).bind(id).fetch_one(&self.pool).await?))
    }

    pub async fn ticket_by_key(&self, key: &str) -> Result<Ticket> {
        let row = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} and t.id = ticket_of(product_of(split_part($1, '-', 1)), split_part($1, '-', 2)) and split_part($1, '-', 3) = ''")))
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        crate::found(row, format!("There is no ticket {key}.")).map(told)
    }

    pub async fn links(&self, id: i64) -> Result<Vec<Link>> {
        Ok(sqlx::query_as(
            "select l.kind, l.from_ticket = $1 as outgoing, p.key || '-' || o.number as key, o.title, o.status
             from ticket_links l join tickets o on o.id = case when l.from_ticket = $1 then l.to_ticket else l.from_ticket end
             join products p on p.id = o.product_id where $1 in (l.from_ticket, l.to_ticket) order by l.kind, o.id",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn comments(&self, id: i64) -> Result<Vec<Comment>> {
        Ok(sqlx::query_as("select * from comments where ticket_id = $1 order by id").bind(id).fetch_all(&self.pool).await?)
    }

    pub async fn attachments(&self, id: i64) -> Result<Vec<Attachment>> {
        Ok(sqlx::query_as("select * from attachments where ticket_id = $1 order by id").bind(id).fetch_all(&self.pool).await?)
    }

    pub async fn attachment(&self, id: i64) -> Result<Attachment> {
        found(sqlx::query_as("select * from attachments where id = $1").bind(id).fetch_optional(&self.pool).await?, "That file is not here.")
    }

    pub async fn add_attachment(&self, ticket: i64, file: &Kept) -> Result<()> {
        attach(&mut *self.pool.acquire().await?, ticket, None, file).await
    }

    /// Puts a review's pictures in place of older ones, and returns the content that no file of
    /// any ticket holds now.
    pub async fn replace_pictures(&self, ticket: i64, attempt: i64, new: &[Shown]) -> Result<Vec<String>> {
        let mut tx = self.pool.begin().await?;
        let old: Vec<String> = sqlx::query_scalar("delete from attachments where ticket_id = $1 and added_by = 'review' returning hash").bind(ticket).fetch_all(&mut *tx).await?;
        for p in new {
            sqlx::query("insert into attachments (ticket_id, name, media_type, size, hash, added_by, attempt_id, criterion) values ($1,$2,$3,$4,$5,'review',$6,$7)")
                .bind(ticket)
                .bind(&p.name)
                .bind(p.media_type)
                .bind(p.size)
                .bind(&p.hash)
                .bind(attempt)
                .bind(&p.criterion)
                .execute(&mut *tx)
                .await?;
        }
        let unused = sqlx::query_scalar("select distinct h from unnest($1::text[]) as h where not exists (select 1 from attachments where hash = h)").bind(old).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(unused)
    }

    pub async fn ticket_events(&self, id: i64) -> Result<Vec<Event>> {
        Ok(sqlx::query_as("select * from events where ticket_id = $1 order by id desc limit 300").bind(id).fetch_all(&self.pool).await?)
    }

    pub async fn add_ticket(&self, n: &NewTicket, actor: &str) -> Result<i64> {
        if n.title.trim().is_empty() {
            return refuse("empty_title", "Give the ticket a title.");
        }
        if n.estimate.is_some_and(|e| !results::POINTS.contains(&e)) {
            return refuse("bad_estimate", "Use 1, 2, 3, 5 or 8 points.");
        }
        let product = self.product(&n.product).await?;
        let parent = match &n.parent {
            Some(k) => Some(self.ticket_by_key(k).await?.id),
            None => None,
        };
        let mut waits = vec![];
        for k in n.depends_on.iter().flatten() {
            waits.push(self.ticket_by_key(k).await?.id);
        }
        if let Some(r) = n.release_id {
            self.takes_tickets(r, product.id).await?;
        }
        if let Some(m) = n.milestone_id {
            self.milestone_of(m, product.id).await?;
        }
        self.of_product("components", n.component_id, product.id, "That area is gone.").await?;
        self.of_product("tickets", parent, product.id, "That group is in another product.").await?;
        let mut tx = self.pool.begin().await?;
        let id = insert(
            &mut tx,
            product.id,
            &Insert {
                kind: n.kind.unwrap_or(TicketType::Task),
                title: n.title.trim(),
                body: n.body.as_deref().unwrap_or(""),
                status: n.status.unwrap_or(Status::Backlog),
                priority: n.priority.unwrap_or(Priority::Medium),
                assignee: n.assignee.unwrap_or(Assignee::Claude),
                reporter: actor,
                estimate: n.estimate,
                milestone: n.milestone_id,
                parent,
                criteria: n.criteria.as_deref().unwrap_or_default(),
                reverts: None,
            },
        )
        .await?;
        if n.status == Some(Status::Backlog) {
            sqlx::query("update tickets set parked = true where id = $1").bind(id).execute(&mut *tx).await?;
        }
        if let Some(l) = &n.labels {
            sqlx::query("update tickets set labels = $2 where id = $1").bind(id).bind(l).execute(&mut *tx).await?;
        }
        sqlx::query("update tickets set release_id = $2, component_id = $3, due_on = $4 where id = $1").bind(id).bind(n.release_id).bind(n.component_id).bind(n.due_on).execute(&mut *tx).await?;
        if actor == "person" {
            let given = [
                ("estimate", n.estimate.is_some()),
                ("milestone_id", n.milestone_id.is_some()),
                ("release_id", n.release_id.is_some()),
                ("component_id", n.component_id.is_some()),
                ("due_on", n.due_on.is_some()),
            ];
            let set: Vec<&str> = given.iter().filter(|g| g.1).map(|g| g.0).collect();
            sqlx::query("update tickets set set_by_person = $2 where id = $1").bind(id).bind(set).execute(&mut *tx).await?;
        }
        for w in waits {
            sqlx::query("insert into ticket_links values ($1,$2,'depends_on')").bind(id).bind(w).execute(&mut *tx).await?;
        }
        event(&mut tx, Some(product.id), Some(id), actor, "ticket.created", json!({})).await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn edit_ticket(&self, id: i64, e: &Edit, actor: &str) -> Result<()> {
        let t = self.ticket(id).await?;
        if e.version.is_some_and(|v| v != t.version) {
            return refuse("stale", "This ticket changed while you were editing it. Look at the new version and try again.");
        }
        if e.title.as_ref().is_some_and(|x| x.trim().is_empty()) {
            return refuse("empty_title", "Give the ticket a title.");
        }
        if e.estimate.flatten().is_some_and(|x| !results::POINTS.contains(&x)) {
            return refuse("bad_estimate", "Use 1, 2, 3, 5 or 8 points.");
        }
        if let Some(Some(p)) = e.parent_id {
            let mut up = Some(p);
            while let Some(x) = up {
                if x == id {
                    return refuse("cycle", "A ticket cannot be inside itself.");
                }
                up = sqlx::query_scalar("select parent_id from tickets where id = $1").bind(x).fetch_one(&self.pool).await?;
            }
        }
        if let Some(Some(into)) = e.release_id.filter(|into| *into != t.release_id) {
            self.takes_tickets(into, t.product_id).await?;
        }
        if let Some(Some(into)) = e.milestone_id.filter(|into| *into != t.milestone_id) {
            self.milestone_of(into, t.product_id).await?;
        }
        self.of_product("components", e.component_id.flatten().filter(|a| Some(*a) != t.component_id), t.product_id, "That area is gone.").await?;
        self.of_product("tickets", e.parent_id.flatten().filter(|p| Some(*p) != t.parent_id), t.product_id, "That group is in another product.").await?;
        let mut tx = self.pool.begin().await?;
        let mut log = vec![];
        macro_rules! set {
            ($field:literal, $old:expr, $new:expr, $bind:expr) => {
                if let Some(new) = $new {
                    if json!($old) != json!(new) {
                        sqlx::query(concat!("update tickets set ", $field, " = $2 where id = $1")).bind(id).bind($bind(new)).execute(&mut *tx).await?;
                        log.push(changed($field, json!($old), json!(new)));
                    }
                }
            };
        }
        set!("title", t.title, &e.title, |x: &String| x.trim().to_owned());
        set!("body", t.body, &e.body, |x: &String| x.clone());
        set!("type", t.kind, e.kind, |x| x);
        set!("priority", t.priority, e.priority, |x| x);
        set!("assignee", t.assignee, e.assignee, |x| x);
        set!("labels", t.labels, &e.labels, |x: &Vec<String>| x.clone());
        set!("criteria", t.criteria.0, &e.criteria, |x: &Vec<Criterion>| Json(x.clone()));
        set!("estimate", t.estimate, e.estimate, |x| x);
        set!("due_on", t.due_on, e.due_on, |x| x);
        set!("component_id", t.component_id, e.component_id, |x| x);
        set!("milestone_id", t.milestone_id, e.milestone_id, |x| x);
        set!("release_id", t.release_id, e.release_id, |x| x);
        set!("parent_id", t.parent_id, e.parent_id, |x| x);
        if !log.is_empty() {
            sqlx::query("update tickets set version = version + 1, updated_at = now() where id = $1").bind(id).execute(&mut *tx).await?;
            event(&mut tx, Some(t.product_id), Some(id), actor, "ticket.edited", json!({ "changes": log })).await?;
        }
        if actor == "person" {
            // Also one given the value it had. One given as empty is taken out again by the trigger
            // `empty_is_nobodys`, so what mandalia fills in there is not the person's.
            let given = [
                ("estimate", e.estimate.is_some()),
                ("milestone_id", e.milestone_id.is_some()),
                ("release_id", e.release_id.is_some()),
                ("component_id", e.component_id.is_some()),
                ("due_on", e.due_on.is_some()),
            ];
            let set: Vec<&str> = given.iter().filter(|g| g.1).map(|g| g.0).collect();
            sqlx::query("update tickets set set_by_person = set_by_person || $2::text[] where id = $1").bind(id).bind(set).execute(&mut *tx).await?;
            if e.milestone_id == Some(None) {
                sqlx::query("update tickets set no_milestone = true where id = $1").bind(id).execute(&mut *tx).await?;
            }
        }
        complete(&mut tx, id).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Refuses an area or a group that is not this product's: a ticket that moved may be asked for by its old number.
    async fn of_product(&self, table: &'static str, id: Option<i64>, product: i64, why: &str) -> Result<()> {
        let Some(id) = id else { return Ok(()) };
        let sql = format!("select exists (select 1 from {table} where id = $1 and product_id = $2)");
        let there: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(id).bind(product).fetch_one(&self.pool).await?;
        if there { Ok(()) } else { refuse("not_found", why) }
    }

    async fn takes_tickets(&self, release: i64, product: i64) -> Result<()> {
        let r = self.release(release).await?;
        if r.product_id != product {
            return refuse("not_found", "That version is gone.");
        }
        if r.released_at.is_some() {
            return refuse("version_finished", format!("{} is out, so it takes no more tickets. A change for it goes into a version to come.", r.name));
        }
        Ok(())
    }

    /// A move made by a person. Returns true when running work has to be stopped.
    pub async fn move_ticket(&self, id: i64, to: Status, resolution: Option<Resolution>, before: Option<&str>, actor: &str) -> Result<bool> {
        let t = self.ticket(id).await?;
        if let Err(why) = person_may_move(t.status, to, t.assignee) {
            return refuse("illegal_transition", why);
        }
        let rank = match before {
            Some(k) => {
                let b = self.ticket_by_key(k).await?;
                let prev: Option<f64> =
                    sqlx::query_scalar("select max(rank) from tickets where product_id = $1 and rank < $2 and id <> $3").bind(b.product_id).bind(b.rank).bind(id).fetch_one(&self.pool).await?;
                Some((prev.unwrap_or(b.rank - 2.0) + b.rank) / 2.0)
            }
            None => None,
        };
        let mut tx = self.pool.begin().await?;
        if let Some(r) = rank {
            sqlx::query("update tickets set rank = $2, updated_at = now() where id = $1").bind(id).bind(r).execute(&mut *tx).await?;
        }
        if to != t.status {
            // Finished by hand counts as finished; Claude's own open tickets are dropped unless told otherwise.
            let res = resolution.unwrap_or(if t.assignee == Assignee::Person || t.kind == TicketType::Epic { Resolution::Done } else { Resolution::Dropped });
            set_status(&mut tx, &t, to, (to == Status::Done).then_some(res), actor).await?;
            sqlx::query("update questions set answered_at = now() where ticket_id = $1 and answered_at is null").bind(id).execute(&mut *tx).await?;
            sqlx::query("update tickets set parked = $2 where id = $1").bind(id).bind(to == Status::Backlog).execute(&mut *tx).await?;
            if to == Status::Todo {
                restart(&mut tx, id, 0).await?;
                sqlx::query("update tickets set simplified = false where id = $1").bind(id).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        Ok(to != t.status && t.working_on.is_some())
    }

    pub async fn link(&self, from: i64, to: i64, kind: LinkKind, actor: &str) -> Result<()> {
        if from == to {
            return refuse("self_link", "A ticket cannot be linked to itself.");
        }
        let mut tx = self.pool.begin().await?;
        insert_link(&mut tx, from, to, kind, actor).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn unlink(&self, from: i64, to: i64, kind: LinkKind, actor: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let n = sqlx::query("delete from ticket_links where from_ticket = $1 and to_ticket = $2 and kind = $3").bind(from).bind(to).bind(kind).execute(&mut *tx).await?;
        if n.rows_affected() == 1 {
            link_event(&mut tx, from, to, kind, actor, "ticket.unlinked").await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn comment(&self, ticket: i64, author: &str, body: &str) -> Result<()> {
        if body.trim().is_empty() {
            return refuse("empty_comment", "Write something first.");
        }
        sqlx::query("insert into comments (ticket_id, author, body) values ($1,$2,$3)").bind(ticket).bind(author).bind(body.trim()).execute(&self.pool).await?;
        Ok(())
    }

    /// A ticket that takes back what another one merged.
    pub async fn add_undo(&self, id: i64, actor: &str) -> Result<i64> {
        let t = self.ticket(id).await?;
        if t.merged_commit.is_none() {
            return refuse("not_merged", "This ticket has not changed the product, so there is nothing to undo.");
        }
        let open: bool = sqlx::query_scalar("select exists (select 1 from tickets where reverts = $1 and resolution is distinct from 'dropped')").bind(id).fetch_one(&self.pool).await?;
        if open {
            return refuse("already_undone", "This change is already being undone.");
        }
        let criteria = [Criterion { kind: CriterionKind::Screen, text: format!("The change from {} is gone and everything else still works.", t.key), run: None }];
        let mut tx = self.pool.begin().await?;
        let new = insert(
            &mut tx,
            t.product_id,
            &Insert {
                title: &format!("Undo: {}", t.title),
                body: &format!("Take back the change made by {}.", t.key),
                priority: Priority::High,
                reporter: actor,
                estimate: Some(1),
                milestone: t.milestone_id,
                criteria: &criteria,
                reverts: Some(id),
                ..Insert::default()
            },
        )
        .await?;
        event(&mut tx, Some(t.product_id), Some(new), actor, "ticket.created", json!({ "undoes": t.key })).await?;
        tx.commit().await?;
        Ok(new)
    }

    /// Everything scheduling needs, in one look.
    pub async fn board(&self) -> Result<(HashMap<i64, Candidate>, Vec<(i64, i64)>)> {
        #[derive(sqlx::FromRow)]
        struct Row {
            id: i64,
            product_id: i64,
            status: Status,
            resolution: Option<Resolution>,
            assignee: Assignee,
            priority: Priority,
            rank: f64,
            criteria: Json<Vec<Criterion>>,
            held: bool,
            epic: bool,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "select t.id, t.product_id, t.status, t.resolution, t.assignee, t.priority, t.rank, t.criteria,
              coalesce(t.hold_until > now(), false) as held, t.type = 'epic' as epic
             from tickets t join products p on p.id = t.product_id where p.removed_at is null",
        )
        .fetch_all(&self.pool)
        .await?;
        let edges = sqlx::query_as("select from_ticket, to_ticket from ticket_links where kind = 'depends_on'").fetch_all(&self.pool).await?;
        Ok((
            rows.into_iter()
                .map(|r| {
                    (
                        r.id,
                        Candidate {
                            id: r.id,
                            product: r.product_id,
                            status: r.status,
                            resolution: r.resolution,
                            assignee: r.assignee,
                            priority: r.priority,
                            rank: r.rank,
                            buildable: !r.held && can_be_built(r.epic, &r.criteria),
                            epic: r.epic,
                        },
                    )
                })
                .collect(),
            edges,
        ))
    }

    /// A question that stops its ticket until it is answered.
    pub async fn ask(&self, ticket: i64, kind: QuestionKind, ask: &Ask, why: &str) -> Result<()> {
        let t = self.ticket(ticket).await?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("insert into questions (product_id, ticket_id, kind, ask, why) values ($1,$2,$3,$4,$5) on conflict do nothing")
            .bind(t.product_id)
            .bind(ticket)
            .bind(kind)
            .bind(Json(ask))
            .bind(why)
            .execute(&mut *tx)
            .await?;
        if t.status != Status::NeedsYou {
            sqlx::query("update tickets set resume_status = status where id = $1").bind(ticket).execute(&mut *tx).await?;
            set_status(&mut tx, &t, Status::NeedsYou, None, "mandalia").await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn questions(&self) -> Result<Vec<Question>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{QUESTION} where q.answered_at is null and p.removed_at is null order by q.id"))).fetch_all(&self.pool).await?)
    }

    pub async fn question(&self, id: i64) -> Result<Question> {
        found(sqlx::query_as(sqlx::AssertSqlSafe(format!("{QUESTION} where q.id = $1"))).bind(id).fetch_optional(&self.pool).await?, "That question is gone.")
    }

    /// The person's words and files, the end of the question they answer and what becomes of the
    /// ticket: all saved, or nothing. Without a question it only keeps a comment, or an answer to
    /// a ticket that waits without one.
    pub async fn say(&self, q: Option<&Question>, ticket: Option<i64>, option: Option<i32>, actor: &str, said: &Said<'_>, then: Then<'_>) -> Result<()> {
        let t = match ticket {
            Some(id) => Some(self.ticket(id).await?),
            None => None,
        };
        let mut tx = self.pool.begin().await?;
        let chose = q.zip(option).and_then(|(q, n)| q.ask.options.get(n as usize)).map(|o| o.label.as_str());
        if let Some(q) = q {
            let done = sqlx::query("update questions set answer = $2, answered_at = now() where id = $1 and answered_at is null").bind(q.id).bind(option).execute(&mut *tx).await?;
            if done.rows_affected() == 0 {
                return refuse("answered", "That question was already answered.");
            }
            let mut told = json!({ "question": q.ask.text, "answer": chose });
            if let Then::Resume { adds: Some(source), .. } = &then {
                told["adds"] = json!(source.host);
            }
            event(&mut tx, q.product_id, q.ticket_id, actor, "question.answered", told).await?;
        }
        let Some(t) = t else {
            tx.commit().await?;
            return Ok(());
        };
        if !said.words.is_empty() || !said.files.is_empty() {
            let comment: i64 = sqlx::query_scalar("insert into comments (ticket_id, author, body, asked, chose) values ($1,$2,$3,$4,$5) returning id")
                .bind(t.id)
                .bind(actor)
                .bind(said.words)
                .bind(said.asked)
                .bind(chose)
                .fetch_one(&mut *tx)
                .await?;
            for f in said.files {
                attach(&mut tx, t.id, Some(comment), f).await?;
            }
        }
        match then {
            Then::Stay => {}
            Then::Drop => set_status(&mut tx, &t, Status::Done, Some(Resolution::Dropped), actor).await?,
            Then::Resume { again, unlink_lost, adds } => {
                if unlink_lost {
                    let lost: Vec<i64> = sqlx::query_scalar(
                        "delete from ticket_links l using tickets d where l.from_ticket = $1 and l.kind = 'depends_on' and d.id = l.to_ticket and d.resolution <> 'done' returning l.to_ticket",
                    )
                    .bind(t.id)
                    .fetch_all(&mut *tx)
                    .await?;
                    for to in lost {
                        link_event(&mut tx, t.id, to, LinkKind::DependsOn, actor, "ticket.unlinked").await?;
                    }
                }
                if let Some(source) = adds {
                    crate::planning::add_sources(&mut tx, t.product_id, std::slice::from_ref(source), true).await?;
                }
                let back: Option<Status> = sqlx::query_scalar("select resume_status from tickets where id = $1").bind(t.id).fetch_one(&mut *tx).await?;
                set_status(&mut tx, &t, back.unwrap_or(Status::Todo), None, "mandalia").await?;
                if again {
                    sqlx::query("update tickets set simplified = false where id = $1").bind(t.id).execute(&mut *tx).await?;
                    restart(&mut tx, t.id, 0).await?;
                }
            }
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_status(&self, id: i64, to: Status, resolution: Option<Resolution>, actor: &str) -> Result<()> {
        let t = self.ticket(id).await?;
        let mut tx = self.pool.begin().await?;
        set_status(&mut tx, &t, to, resolution, actor).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Every update ticket for a library, oldest first.
    pub async fn updates(&self) -> Result<Vec<Ticket>> {
        self.tickets_where("and t.takes is not null and t.id > $1", 0).await
    }

    pub async fn add_update(&self, product: i64, u: &Update<'_>) -> Result<i64> {
        let criteria = [Criterion { kind: CriterionKind::Screen, text: u.works.to_owned(), run: None }];
        let mut tx = self.pool.begin().await?;
        let new = Insert { title: u.title, body: u.body, estimate: Some(1), criteria: &criteria, ..Insert::default() };
        let id = insert(&mut tx, product, &new).await?;
        sqlx::query("update tickets set takes = $2, takes_tree = $3 where id = $1").bind(id).bind(u.library).bind(u.tree).execute(&mut *tx).await?;
        event(&mut tx, Some(product), Some(id), "mandalia", "ticket.created", json!({})).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// A newer version of the library than the ticket knew.
    pub async fn renew_update(&self, id: i64, u: &Update<'_>) -> Result<()> {
        sqlx::query("update tickets set takes_tree = $2, body = $3, version = version + 1, updated_at = now() where id = $1").bind(id).bind(u.tree).bind(u.body).execute(&self.pool).await?;
        Ok(())
    }

    /// The tickets that another ticket takes back, or is about to: one that was not dropped.
    pub async fn undone(&self) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar("select reverts from tickets where reverts is not null and resolution is distinct from 'dropped'").fetch_all(&self.pool).await?)
    }

    /// An update ticket that mandalia drops itself stands for no version any more.
    pub async fn forget_update(&self, id: i64) -> Result<()> {
        sqlx::query("update tickets set takes_tree = null where id = $1").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// Starts a ticket that was set aside all over again.
    pub async fn start_afresh(&self, id: i64) -> Result<()> {
        let t = self.ticket(id).await?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("update tickets set parked = false, simplified = false where id = $1").bind(id).execute(&mut *tx).await?;
        restart(&mut tx, id, 0).await?;
        set_status(&mut tx, &t, Status::Todo, None, "mandalia").await?;
        tx.commit().await?;
        Ok(())
    }

    /// Replaces what a ticket asks for and starts its work again.
    pub async fn rewrite(&self, id: i64, body: &str, criteria: &[Criterion], rung: i32) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("update tickets set body = $2, criteria = $3, version = version + 1, updated_at = now() where id = $1").bind(id).bind(body).bind(Json(criteria)).execute(&mut *tx).await?;
        restart(&mut tx, id, rung).await?;
        complete(&mut tx, id).await?;
        let p: i64 = sqlx::query_scalar("select product_id from tickets where id = $1").bind(id).fetch_one(&mut *tx).await?;
        event(&mut tx, Some(p), Some(id), "mandalia", "ticket.rewritten", json!({})).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Makes a ticket simpler, or sets it aside when that was done before. All at once, so that a
    /// restart can neither lose nor repeat it. Also closes a question about it from an older version.
    pub async fn give_up(&self, id: i64, g: &GiveUp) -> Result<()> {
        let t = self.ticket(id).await?;
        let mut tx = self.pool.begin().await?;
        let (status, back, simplified): (Status, Option<Status>, bool) =
            sqlx::query_as("select status, resume_status, simplified from tickets where id = $1 for update").bind(id).fetch_one(&mut *tx).await?;
        sqlx::query("update questions set answered_at = now() where ticket_id = $1 and kind = 'stuck' and answered_at is null").bind(id).execute(&mut *tx).await?;
        // The person may have moved it in the meantime. Then theirs counts.
        if status == t.status && matches!(status, Status::InProgress | Status::InReview | Status::NeedsYou) {
            let comment = if simplified || g.at_once {
                set_status(&mut tx, &t, Status::Backlog, None, "mandalia").await?;
                sqlx::query("update tickets set parked = true, simplified = true where id = $1").bind(id).execute(&mut *tx).await?;
                &g.aside
            } else {
                if status == Status::NeedsYou {
                    set_status(&mut tx, &t, back.unwrap_or(Status::Todo), None, "mandalia").await?;
                }
                sqlx::query("update tickets set body = $2, criteria = $3, simplified = true, version = version + 1, updated_at = now() where id = $1")
                    .bind(id)
                    .bind(&g.body)
                    .bind(Json(&g.criteria))
                    .execute(&mut *tx)
                    .await?;
                // Two rungs up: fewer tries are left for the smaller version.
                restart(&mut tx, id, 2).await?;
                event(&mut tx, Some(t.product_id), Some(id), "mandalia", "ticket.rewritten", json!({})).await?;
                &g.simpler
            };
            sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(id).bind(comment).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn hold(&self, id: i64, until: DateTime<Utc>, reason: &str) -> Result<()> {
        sqlx::query("update tickets set hold_until = $2, hold_reason = $3 where id = $1").bind(id).bind(until).bind(reason).execute(&self.pool).await?;
        Ok(())
    }

    /// Completes the tickets that were already waiting with nothing that can be tried. Harmless to repeat.
    pub async fn complete_waiting(&self) -> Result<()> {
        let ids: Vec<i64> = sqlx::query_scalar("select id from tickets where type <> 'epic' and status not in ('backlog','done') order by id").fetch_all(&self.pool).await?;
        for id in ids {
            let mut tx = self.pool.begin().await?;
            complete(&mut tx, id).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// An epic is finished when everything inside it is.
    pub async fn close_epics(&self) -> Result<()> {
        sqlx::query(
            "update tickets e set status = 'done', resolution = 'done', closed_at = now(), updated_at = now() where e.type = 'epic' and e.status <> 'done'
             and exists (select 1 from tickets c where c.parent_id = e.id) and not exists (select 1 from tickets c where c.parent_id = e.id and c.status <> 'done')",
        )
        .execute(&self.pool)
        .await?;
        sqlx::query("update tickets e set status = 'in_progress', updated_at = now() where e.type = 'epic' and e.status in ('todo','backlog') and exists (select 1 from tickets c where c.parent_id = e.id and c.status not in ('todo','backlog'))")
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

async fn attach(c: &mut PgConnection, ticket: i64, comment: Option<i64>, f: &Kept) -> Result<()> {
    sqlx::query("insert into attachments (ticket_id, comment_id, name, media_type, size, hash) values ($1,$2,$3,$4,$5,$6)")
        .bind(ticket)
        .bind(comment)
        .bind(&f.name)
        .bind(&f.media_type)
        .bind(f.size)
        .bind(&f.hash)
        .execute(c)
        .await?;
    Ok(())
}

/// A file of the person's whose content is already on disk, under its hash.
pub struct Kept {
    pub name: String,
    pub media_type: String,
    pub size: i64,
    pub hash: String,
}

/// What the person wrote and added, and the question it answers, if any.
#[derive(Default)]
pub struct Said<'a> {
    pub words: &'a str,
    pub files: &'a [Kept],
    pub asked: Option<&'a str>,
}

/// What an answer does to its ticket.
pub enum Then<'a> {
    Stay,
    Drop,
    /// Back to work. `again` starts its tries from the first, `unlink_lost` stops it waiting for
    /// dropped tickets, `adds` lets the product reach one more site.
    Resume {
        again: bool,
        unlink_lost: bool,
        adds: Option<&'a Source>,
    },
}

const QUESTION: &str = "select q.*, p.name as product_name, p.key || '-' || t.number as ticket_key, t.title as ticket_title
  from questions q left join products p on p.id = q.product_id left join tickets t on t.id = q.ticket_id";

pub(crate) struct Insert<'a> {
    pub kind: TicketType,
    pub title: &'a str,
    pub body: &'a str,
    pub status: Status,
    pub priority: Priority,
    pub assignee: Assignee,
    pub reporter: &'a str,
    pub estimate: Option<i32>,
    pub milestone: Option<i64>,
    pub parent: Option<i64>,
    pub criteria: &'a [Criterion],
    pub reverts: Option<i64>,
}

/// A task mandalia adds itself, to be built.
impl Default for Insert<'_> {
    fn default() -> Self {
        let (kind, status, priority, assignee) = (TicketType::Task, Status::Todo, Priority::Medium, Assignee::Claude);
        Insert { kind, status, priority, assignee, title: "", body: "", reporter: "mandalia", estimate: None, milestone: None, parent: None, criteria: &[], reverts: None }
    }
}

pub(crate) async fn insert(c: &mut PgConnection, product: i64, n: &Insert<'_>) -> Result<i64> {
    let criteria = if n.kind == TicketType::Epic { n.criteria.to_vec() } else { with_something_to_try(n.title, n.criteria) };
    // The product row is locked so that two new tickets never get one number.
    sqlx::query("select 1 from products where id = $1 for update").bind(product).execute(&mut *c).await?;
    Ok(sqlx::query_scalar(
        "insert into tickets (product_id, number, rank, type, title, body, status, priority, assignee, reporter, estimate, milestone_id, parent_id, criteria, reverts)
         select $1, next_number($1), coalesce(max(rank),0)+1, $2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13 from tickets where product_id = $1 returning id",
    )
    .bind(product)
    .bind(n.kind)
    .bind(n.title)
    .bind(n.body)
    .bind(n.status)
    .bind(n.priority)
    .bind(n.assignee)
    .bind(n.reporter)
    .bind(n.estimate)
    .bind(n.milestone)
    .bind(n.parent)
    .bind(Json(criteria))
    .bind(n.reverts)
    .fetch_one(c)
    .await?)
}

pub(crate) async fn set_status(c: &mut PgConnection, t: &Ticket, to: Status, resolution: Option<Resolution>, actor: &str) -> Result<()> {
    if t.status == to {
        return Ok(());
    }
    sqlx::query(
        "update tickets set status = $2, resolution = $3, closed_at = case when $2 = 'done' then now() end, hold_until = null, hold_reason = null,
         started_at = case when $2 = 'in_progress' then coalesce(started_at, now()) else started_at end, moved_done = false, version = version + 1, updated_at = now() where id = $1",
    )
    .bind(t.id)
    .bind(to)
    .bind(resolution)
    .execute(&mut *c)
    .await?;
    event(c, Some(t.product_id), Some(t.id), actor, "ticket.moved", json!({ "from": t.status, "to": to, "resolution": resolution })).await?;
    if to == Status::Todo {
        complete(c, t.id).await?;
    }
    Ok(())
}

/// Gives a ticket something that can be tried, unless it is an epic, in Backlog or Done. Part of the
/// change that calls for it, so that it sees the ticket as that change leaves it.
async fn complete(c: &mut PgConnection, id: i64) -> Result<()> {
    let found: Option<(i64, String, Json<Vec<Criterion>>)> =
        sqlx::query_as("select product_id, title, criteria from tickets where id = $1 and type <> 'epic' and status not in ('backlog','done') for update").bind(id).fetch_optional(&mut *c).await?;
    let Some((product, title, Json(old))) = found else { return Ok(()) };
    let new = with_something_to_try(&title, &old);
    if new.len() == old.len() {
        return Ok(());
    }
    sqlx::query("update tickets set criteria = $2, version = version + 1, updated_at = now() where id = $1").bind(id).bind(Json(&new)).execute(&mut *c).await?;
    event(c, Some(product), Some(id), "mandalia", "ticket.edited", json!({ "changes": [changed("criteria", json!(old), json!(new))] })).await
}

/// Earlier attempts stay in the history but no longer count.
async fn restart(c: &mut PgConnection, id: i64, rung: i32) -> Result<()> {
    sqlx::query("update tickets set tried_since = coalesce((select max(id) from attempts where ticket_id = $1), 0), start_rung = $2, hold_until = null, hold_reason = null where id = $1")
        .bind(id)
        .bind(rung)
        .execute(c)
        .await?;
    Ok(())
}

/// Links two tickets, unless they would then wait for each other.
pub(crate) async fn insert_link(c: &mut PgConnection, from: i64, to: i64, kind: LinkKind, actor: &str) -> Result<()> {
    sqlx::query("select pg_advisory_xact_lock(7)").execute(&mut *c).await?;
    if kind == LinkKind::DependsOn {
        let edges: Vec<(i64, i64)> = sqlx::query_as("select from_ticket, to_ticket from ticket_links where kind = 'depends_on'").fetch_all(&mut *c).await?;
        if let Some(path) = cycle(&edges, from, to) {
            let names: Vec<String> = sqlx::query_scalar(
                "select p.key || '-' || t.number from unnest($1::bigint[]) with ordinality u(id, n) join tickets t on t.id = u.id join products p on p.id = t.product_id order by u.n",
            )
            .bind(&path)
            .fetch_all(&mut *c)
            .await?;
            return refuse("cycle", format!("These tickets would wait for each other: {}.", names.join(", ")));
        }
    }
    sqlx::query("insert into ticket_links values ($1,$2,$3) on conflict do nothing").bind(from).bind(to).bind(kind).execute(&mut *c).await?;
    link_event(c, from, to, kind, actor, "ticket.linked").await
}

async fn link_event(c: &mut PgConnection, from: i64, to: i64, kind: LinkKind, actor: &str, what: &str) -> Result<()> {
    let (product, key): (i64, String) = sqlx::query_as("select f.product_id, p.key || '-' || t.number from tickets f, tickets t join products p on p.id = t.product_id where f.id = $1 and t.id = $2")
        .bind(from)
        .bind(to)
        .fetch_one(&mut *c)
        .await?;
    event(c, Some(product), Some(from), actor, what, json!({ "kind": kind, "to": key })).await
}
