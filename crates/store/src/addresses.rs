//! A product's short name, in its address. It follows the name; the ones it had stay its own, the
//! way keys do (`keys.rs`).
use crate::planning::slug;
use crate::*;
use std::collections::HashSet;

/// Every short name another product than this one has or had. Holds off others that choose one.
pub(crate) async fn slugs_taken(c: &mut PgConnection, but: i64) -> Result<HashSet<String>> {
    sqlx::query("select pg_advisory_xact_lock(8)").execute(&mut *c).await?;
    let all: Vec<String> = sqlx::query_scalar("select slug from products where id <> $1 union select slug from old_slugs where product_id <> $1").bind(but).fetch_all(c).await?;
    Ok(all.into_iter().collect())
}

/// The short name `p` would get under this name, and whether that one is free. None where the
/// address has nothing to change: it fits already, or there is none yet.
async fn wanted(c: &mut PgConnection, p: &Product, name: &str) -> Result<Option<(String, bool)>> {
    let new = slug(name);
    let numbered = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let fits = p.slug == new || (p.name == name && p.slug.strip_prefix(&new).and_then(|r| r.strip_prefix('-')).is_some_and(numbered));
    if fits || p.slug == format!("new-{}", p.id) {
        return Ok(None);
    }
    // `new-7` is the working name of an idea.
    let free = !slugs_taken(c, p.id).await?.contains(&new) && !new.strip_prefix("new-").is_some_and(numbered);
    Ok(Some((new, free)))
}

impl Store {
    pub async fn new_address(&self, p: &Product, name: &str) -> Result<Option<(String, bool)>> {
        wanted(&mut *self.pool.begin().await?, p, name.trim()).await
    }

    /// The name and, when the new one's is free, the short name: both or neither. `seen` is the
    /// short name the person was told it would have.
    pub async fn rename_product(&self, id: i64, name: &str, seen: Option<&str>) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return refuse("bad_name", "Give it a name of 1 to 60 characters.");
        }
        let p = self.product_by_id(id).await?;
        let mut tx = self.pool.begin().await?;
        let new = wanted(&mut tx, &p, name).await?.filter(|w| w.1).map(|w| w.0);
        if seen.is_some_and(|s| s != new.as_deref().unwrap_or(&p.slug)) {
            return refuse("address_changed", "The address it would get has changed meanwhile. Look again, then rename it.");
        }
        sqlx::query("update products set name = $2, updated_at = now() where id = $1").bind(id).bind(name).execute(&mut *tx).await?;
        if let Some(new) = new {
            // One it had before is its own again.
            sqlx::query("delete from old_slugs where slug = $1 and product_id = $2").bind(&new).bind(id).execute(&mut *tx).await?;
            sqlx::query("insert into old_slugs (slug, product_id) values ($1,$2) on conflict do nothing").bind(&p.slug).bind(id).execute(&mut *tx).await?;
            sqlx::query("update products set slug = $2, home = coalesce(home, slug), folder = coalesce(folder, slug), folder_due = true where id = $1").bind(id).bind(&new).execute(&mut *tx).await?;
            event(&mut tx, Some(id), None, "person", "product.address_changed", json!({ "from": p.slug, "to": new })).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The person's folder has been looked at: it is named like the product now, or stays as `kept`.
    pub async fn folder_settled(&self, id: i64, kept: Option<&str>) -> Result<()> {
        sqlx::query("update products set folder = $2, folder_due = false where id = $1").bind(id).bind(kept).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn published_as(&self, id: i64, name: &str) -> Result<()> {
        sqlx::query("update products set published_as = $2 where id = $1").bind(id).bind(name).execute(&self.pool).await?;
        Ok(())
    }
}
