//! Moving a ticket to another product. It gets a number there; the old one stays its own.
use crate::*;

impl Store {
    pub async fn change_product(&self, id: i64, to: &str, actor: &str) -> Result<()> {
        let into = self.product(to).await?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("select 1 from products where id = $1 or id = (select product_id from tickets where id = $2) order by id for update").bind(into.id).bind(id).execute(&mut *tx).await?;
        sqlx::query("select 1 from tickets where id = $1 for update").bind(id).execute(&mut *tx).await?;
        let t = self.ticket(id).await?;
        if t.product_id == into.id {
            return Ok(());
        }
        // Each reason not to, the first that holds is said.
        let why: Option<String> = sqlx::query_scalar(
            "select case
               when t.type = 'epic' then 'A group cannot move. Move the tickets in it one at a time.'
               when t.takes is not null or t.reverts is not null then 'This ticket belongs to its product: it updates or undoes something there.'
               when exists (select 1 from tickets u where u.reverts = t.id and u.status <> 'done') then 'Its change is being undone. Move it once that is finished.'
               when exists (select 1 from attempts a where a.ticket_id = t.id and a.state = 'running') or t.assignee = 'claude' and t.status in ('in_progress','in_review','needs_you')
                 then 'This ticket is being worked on. Move it back to To do first.'
               when t.resolution = 'done' and t.merged_commit is not null and not exists (select 1 from releases r where r.id = t.release_id and r.released_at is not null)
                 then 'Its change has no version number yet. Move it once it has one.'
             end from tickets t where t.id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if let Some(why) = why {
            return refuse("cannot_move", why);
        }
        if into.main_commit.is_none() {
            return refuse("cannot_move", format!("{} has nothing built yet. Move the ticket once it has.", into.name));
        }
        // Back where it was before, it has that number again.
        let had: Option<i32> = sqlx::query_scalar("delete from old_numbers where ticket_id = $1 and product_id = $2 returning number").bind(id).bind(into.id).fetch_optional(&mut *tx).await?;
        sqlx::query("insert into old_numbers (product_id, number, ticket_id) values ($1,$2,$3)").bind(t.product_id).bind(t.number).bind(id).execute(&mut *tx).await?;
        // What was the old product's stays there: its places, its code and the tries at it.
        sqlx::query(
            "update tickets set product_id = $2, number = coalesce($3, next_number($2)), rank = (select coalesce(max(rank),0)+1 from tickets where product_id = $2),
               release_id = null, milestone_id = null, no_milestone = false, component_id = null, parent_id = null, branch_commit = null, merged_commit = null,
               moved_done = status = 'done', labels = case when status = 'done' then labels else array_remove(labels, $4) end,
               tried_since = coalesce((select max(id) from attempts where ticket_id = $1), 0), start_rung = 0, simplified = false, hold_until = null, hold_reason = null,
               version = version + 1, updated_at = now() where id = $1",
        )
        .bind(id)
        .bind(into.id)
        .bind(had)
        .bind(crate::hunts::LABEL)
        .execute(&mut *tx)
        .await?;
        sqlx::query("update questions set product_id = $2 where ticket_id = $1").bind(id).bind(into.id).execute(&mut *tx).await?;
        let number: i32 = sqlx::query_scalar("select number from tickets where id = $1").bind(id).fetch_one(&mut *tx).await?;
        event(&mut tx, Some(into.id), Some(id), actor, "ticket.product_changed", json!({ "from": t.key, "to": format!("{}-{number}", into.key) })).await?;
        tx.commit().await?;
        Ok(())
    }
}
