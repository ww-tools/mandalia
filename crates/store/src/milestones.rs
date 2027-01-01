//! Milestones. The database finishes one with its last ticket and opens it again when a ticket is
//! added (migration 0014); here is what a person does with one.
use crate::tickets::{Edit, given};
use crate::*;
use chrono::{NaiveDate, Utc};
use domain::milestones::{PACE_DAYS, ready_on, state};
use serde::Deserialize;
use std::collections::HashMap;
use ts_rs::TS;

#[derive(Clone, Debug, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(default, deny_unknown_fields)]
pub struct NewMilestone {
    pub name: String,
    pub description: String,
    pub starts_on: Option<NaiveDate>,
    pub due_on: Option<NaiveDate>,
}

impl NewMilestone {
    pub fn named(name: &str) -> Self {
        NewMilestone { name: name.into(), ..NewMilestone::default() }
    }
}

/// What is left out stays; a day given as null is cleared.
#[derive(Clone, Debug, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(default, deny_unknown_fields)]
pub struct MilestoneEdit {
    pub name: Option<String>,
    pub description: Option<String>,
    #[serde(deserialize_with = "given")]
    pub starts_on: Option<Option<NaiveDate>>,
    #[serde(deserialize_with = "given")]
    pub due_on: Option<Option<NaiveDate>>,
    /// True finishes it, false opens it again.
    pub finished: Option<bool>,
    /// The person tried what it brings, so Home stops asking.
    pub tried: Option<bool>,
    /// Where its open tickets go when it is finished: a milestone, or null for none.
    #[serde(deserialize_with = "given")]
    pub open_to: Option<Option<i64>>,
}

fn named(name: &str) -> Result<&str> {
    match name.trim() {
        "" => refuse("empty_name", "Give it a name."),
        name => Ok(name),
    }
}

impl Store {
    /// In the person's order, product by product.
    pub async fn milestones(&self, product: Option<i64>) -> Result<Vec<MilestoneRow>> {
        let mut all: Vec<MilestoneRow> = sqlx::query_as(
            "select m.*,
               count(t.id) filter (where t.status <> 'done') as open,
               count(t.id) filter (where t.resolution = 'done') as done,
               count(t.id) filter (where t.status in ('in_progress','in_review','needs_you')) as building,
               coalesce(sum(coalesce(t.estimate,1)) filter (where t.resolution = 'done'),0)::bigint as points_done,
               coalesce(sum(coalesce(t.estimate,1)) filter (where t.status in ('in_progress','in_review','needs_you')),0)::bigint as points_building,
               coalesce(sum(coalesce(t.estimate,1)) filter (where t.status in ('backlog','todo')),0)::bigint as points_waiting,
               coalesce(bool_or(t.started_at is not null or t.status in ('in_progress','in_review','needs_you') or t.resolution = 'done'), false) as begun
             from milestones m left join tickets t on t.milestone_id = m.id and t.type <> 'epic'
             where ($1::bigint is null or m.product_id = $1) group by m.id order by m.product_id, m.position, m.id",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?;
        // Per product: points finished in the last two weeks, and how many days it has had tickets.
        let paces: Vec<(i64, i64, i64)> = sqlx::query_as(
            "select product_id, coalesce(sum(coalesce(estimate,1)) filter (where resolution = 'done' and closed_at > now() - make_interval(days => $1)),0)::bigint,
               floor(extract(epoch from now() - min(created_at)) / 86400)::bigint + 1
             from tickets where type <> 'epic' group by product_id",
        )
        .bind(PACE_DAYS as i32)
        .fetch_all(&self.pool)
        .await?;
        let paces: HashMap<i64, (i64, i64)> = paces.into_iter().map(|p| (p.0, (p.1, p.2))).collect();
        let today = Utc::now().date_naive();
        let mut ahead: HashMap<i64, i64> = HashMap::new();
        for m in &mut all {
            m.state = state(m.finished_at.is_some(), m.starts_on, today, m.begun);
            let left = m.points_building + m.points_waiting;
            let ahead = ahead.entry(m.product_id).or_default();
            *ahead += left;
            if let Some(&(finished, age)) = paces.get(&m.product_id).filter(|_| left > 0) {
                m.ready_on = ready_on(*ahead, finished, age, today);
            }
        }
        Ok(all)
    }

    /// Those finished with work done that the person has not tried since, of products not removed.
    pub async fn milestones_to_try(&self) -> Result<Vec<MilestoneRow>> {
        let there: Vec<i64> = sqlx::query_scalar("select id from products where removed_at is null").fetch_all(&self.pool).await?;
        Ok(self.milestones(None).await?.into_iter().filter(|m| there.contains(&m.product_id) && m.finished_at.is_some() && m.done > 0 && m.tried_at < m.finished_at).collect())
    }

    pub async fn milestone(&self, id: i64) -> Result<MilestoneRow> {
        let product: Option<i64> = sqlx::query_scalar("select product_id from milestones where id = $1").bind(id).fetch_optional(&self.pool).await?;
        let row = match product {
            Some(p) => self.milestones(Some(p)).await?.into_iter().find(|m| m.id == id),
            None => None,
        };
        crate::found(row, "That milestone is gone.")
    }

    /// Refuses a milestone that is not this product's.
    pub(crate) async fn milestone_of(&self, id: i64, product: i64) -> Result<()> {
        let there: bool = sqlx::query_scalar("select exists (select 1 from milestones where id = $1 and product_id = $2)").bind(id).bind(product).fetch_one(&self.pool).await?;
        if there { Ok(()) } else { refuse("not_found", "That milestone is gone.") }
    }

    pub async fn add_milestone(&self, product: i64, n: &NewMilestone) -> Result<i64> {
        let name = named(&n.name)?;
        Ok(sqlx::query_scalar(
            "insert into milestones (product_id, name, description, starts_on, due_on, position) select $1, $2, $3, $4, $5, coalesce(max(position),0)+1 from milestones where product_id = $1 returning id",
        )
        .bind(product)
        .bind(name)
        .bind(n.description.trim())
        .bind(n.starts_on)
        .bind(n.due_on)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn edit_milestone(&self, id: i64, e: &MilestoneEdit) -> Result<()> {
        let m = self.milestone(id).await?;
        let name = named(e.name.as_deref().unwrap_or(&m.name))?;
        if e.finished == Some(true) && m.finished_at.is_none() {
            self.move_open(&m, e.open_to).await?;
        }
        sqlx::query(
            "update milestones set name = $2, description = $3, starts_on = $4, due_on = $5,
               finished_at = case when $6 then coalesce(finished_at, now()) when not $6 then null else finished_at end,
               tried_at = case when $7 then now() else tried_at end where id = $1",
        )
        .bind(id)
        .bind(name)
        .bind(e.description.as_deref().map_or(m.description.as_str(), str::trim))
        .bind(e.starts_on.unwrap_or(m.starts_on))
        .bind(e.due_on.unwrap_or(m.due_on))
        .bind(e.finished)
        .bind(e.tried)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Sends a milestone's open tickets where the person said, as the person's own choice.
    async fn move_open(&self, m: &MilestoneRow, to: Option<Option<i64>>) -> Result<()> {
        let open: Vec<i64> = sqlx::query_scalar("select id from tickets where milestone_id = $1 and status <> 'done' and type <> 'epic' order by id").bind(m.id).fetch_all(&self.pool).await?;
        if open.is_empty() {
            return Ok(());
        }
        let Some(to) = to else { return refuse("has_open_tickets", format!("\"{}\" has open tickets. Say where they go.", m.name)) };
        if to == Some(m.id) {
            return refuse("same_milestone", "Choose another milestone for its open tickets.");
        }
        if let Some(into) = to {
            self.milestone_of(into, m.product_id).await?;
        }
        for t in open {
            self.edit_ticket(t, &Edit { milestone_id: Some(to), ..Edit::default() }, "person").await?;
        }
        Ok(())
    }

    /// `ids` are a product's milestones in their new order. Those left out come after them.
    pub async fn order_milestones(&self, product: i64, ids: &[i64]) -> Result<()> {
        sqlx::query(
            "update milestones m set position = n.position from
               (select id, row_number() over (order by array_position($2, id) nulls last, position, id) as position from milestones where product_id = $1) n
             where m.id = n.id",
        )
        .bind(product)
        .bind(ids)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// `open_to` says where its open tickets go; needed only when it has some.
    pub async fn remove_milestone(&self, id: i64, open_to: Option<Option<i64>>) -> Result<()> {
        let m = self.milestone(id).await?;
        self.move_open(&m, open_to).await?;
        let mut tx = self.pool.begin().await?;
        // What was in it stays out: mandalia does not spread it over the others.
        sqlx::query("update tickets set milestone_id = null, no_milestone = true where milestone_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("delete from milestones where id = $1").bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}
