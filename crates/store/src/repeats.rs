//! Review findings of a product, and the kinds of them that have a ticket for a check.
use crate::{sorting::insert_found, *};
use domain::results::Finding;

/// One finished review: its attempt, its ticket and what it found.
pub type Reviewed = (i64, i64, Json<Vec<Finding>>);

impl Store {
    /// Newest first.
    pub async fn reviews(&self, product: i64) -> Result<Vec<Reviewed>> {
        Ok(sqlx::query_as(
            "select id, ticket_id, findings from attempts where product_id = $1 and kind = 'review' and findings is not null and ticket_id is not null order by finished_at desc, id desc",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn filed_kinds(&self, product: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar("select first from repeated_findings where product_id = $1").bind(product).fetch_all(&self.pool).await?)
    }

    /// Files the check for one kind, or adds it to an open ticket that covers it, unless it ever was.
    /// The ticket and the note of it are saved together.
    pub async fn file_repeat(&self, from: &Ticket, first: &str, title: &str, body: &str) -> Result<Option<i64>> {
        let mut tx = self.pool.begin().await?;
        let id = insert_found(&mut tx, from, from.product_id, title, body).await?.id;
        let new =
            sqlx::query("insert into repeated_findings (product_id, first, ticket_id) values ($1,$2,$3) on conflict do nothing").bind(from.product_id).bind(first).bind(id).execute(&mut *tx).await?;
        if new.rows_affected() == 0 {
            // Dropping the transaction takes the ticket back.
            return Ok(None);
        }
        tx.commit().await?;
        Ok(Some(id))
    }
}
