//! Areas, the parts of a product (`components` in the database): what belongs to each, how much
//! work is there, and renaming, joining and removing them.
use crate::*;
use domain::fields::{LINE, NAME};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;
use ts_rs::TS;

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct AreaRow {
    pub id: i64,
    pub name: String,
    pub description: String,
    /// Tickets not finished, finished ones, and open bugs. Groups and dropped tickets are not counted.
    pub open: i64,
    pub done: i64,
    pub bugs: i64,
    /// When one of those tickets last changed.
    pub changed_at: Option<Time>,
}

#[derive(Clone, Debug, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(default, deny_unknown_fields)]
pub struct AreaEdit {
    pub name: Option<String>,
    pub description: Option<String>,
}

impl Store {
    pub async fn areas(&self, product: i64) -> Result<Vec<AreaRow>> {
        Ok(sqlx::query_as(
            "select c.id, c.name, c.description, count(t.id) filter (where t.status <> 'done') as open, count(t.id) filter (where t.status = 'done') as done,
               count(t.id) filter (where t.status <> 'done' and t.type = 'bug') as bugs, max(t.updated_at) as changed_at
             from components c left join tickets t on t.component_id = c.id and t.type <> 'epic' and coalesce(t.resolution, 'done') = 'done'
             where c.product_id = $1 group by c.id order by c.name",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The product of the area, so that its pages can be told.
    pub async fn edit_area(&self, id: i64, e: &AreaEdit) -> Result<i64> {
        let product: Option<i64> = sqlx::query_scalar("select product_id from components where id = $1").bind(id).fetch_optional(&self.pool).await?;
        let product = crate::found(product, "That area is gone.")?;
        let name = e.name.as_deref().map(str::trim);
        if name.is_some_and(|n| n.is_empty() || n.chars().count() > NAME) {
            return refuse("bad_name", format!("An area's name has 1 to {NAME} characters."));
        }
        let line = e.description.as_deref().map(str::trim);
        if line.is_some_and(|l| l.chars().count() > LINE) {
            return refuse("too_long", format!("Say what belongs to it in at most {LINE} characters."));
        }
        let taken: bool = sqlx::query_scalar("select exists (select 1 from components where product_id = $1 and id <> $2 and lower(name) = lower($3))")
            .bind(product)
            .bind(id)
            .bind(name)
            .fetch_one(&self.pool)
            .await?;
        if taken {
            return refuse("taken", "Another area has this name. To put the two together, join one into the other.");
        }
        sqlx::query("update components set name = coalesce($2, name), description = coalesce($3, description) where id = $1").bind(id).bind(name).bind(line).execute(&self.pool).await?;
        Ok(product)
    }

    /// Removes an area. Every ticket in it, finished ones too, goes to `to`, another area of the
    /// same product: none is left without one. Joining two areas is this.
    pub async fn remove_area(&self, id: i64, to: Option<i64>) -> Result<i64> {
        let mut tx = self.pool.begin().await?;
        // Locked, so that no ticket is put in between the look and the removal.
        let product: Option<i64> = sqlx::query_scalar("select product_id from components where id = $1 for update").bind(id).fetch_optional(&mut *tx).await?;
        let product = crate::found(product, "That area is gone.")?;
        if let Some(to) = to {
            let there: Option<i64> =
                sqlx::query_scalar("select id from components where id = $1 and product_id = $2 and id <> $3 for update").bind(to).bind(product).bind(id).fetch_optional(&mut *tx).await?;
            crate::found(there, "Choose another area of this product.")?;
            sqlx::query("update tickets set component_id = $2 where component_id = $1").bind(id).bind(to).execute(&mut *tx).await?;
        } else if sqlx::query_scalar("select exists (select 1 from tickets where component_id = $1)").bind(id).fetch_one(&mut *tx).await? {
            return refuse("has_tickets", "It has tickets. Say which area they go to.");
        }
        sqlx::query("delete from components where id = $1").bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(product)
    }

    /// Areas that have tickets and no line yet, each with the titles to write it from.
    pub async fn undescribed(&self, product: i64) -> Result<Vec<Value>> {
        let found: Vec<(i64, String, Vec<String>)> = sqlx::query_as(
            "select c.id, c.name, (array_agg(t.title order by t.id desc))[1:40] from components c join tickets t on t.component_id = c.id
             where c.product_id = $1 and c.description = '' group by c.id order by c.id limit 20",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?;
        Ok(found.into_iter().map(|(id, name, tickets)| json!({ "id": id, "name": name, "tickets": tickets })).collect())
    }

    /// Writes a line where there is none: never over one.
    pub async fn describe_area(&self, product: i64, id: i64, line: &str) -> Result<()> {
        sqlx::query("update components set description = $3 where id = $2 and product_id = $1 and description = ''").bind(product).bind(id).bind(line.trim()).execute(&self.pool).await?;
        Ok(())
    }
}
