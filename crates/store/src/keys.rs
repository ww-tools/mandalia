//! The keys of products: the ones they have, the ones they had, and the one change to short ones.
use crate::*;
use domain::keys::{choose, is_key};
use std::collections::HashSet;

/// Noted in the settings once the products there were then have short keys. A backup from before
/// lacks it, so that is changed the same way when it is put back.
const SHORT: &str = "short_keys";

/// The keys chosen for the products that were there before keys were short: by name, else by key.
const BY_NAME: [(&str, &str); 2] = [("poroscope", "PSC"), ("porophet", "PHT")];
const BY_KEY: [(&str, &str); 6] = [("MAND", "MDL"), ("PAPER", "PPR"), ("NASH", "PGY"), ("PETAL", "PTL"), ("RIFT2", "PDX"), ("RIFT", "PHT")];

/// Every key that another product than this one has or had. Holds off others that choose one
/// until the change this is part of is through.
pub(crate) async fn taken(c: &mut PgConnection, but: i64) -> Result<HashSet<String>> {
    sqlx::query("select pg_advisory_xact_lock(8)").execute(&mut *c).await?;
    let all: Vec<String> = sqlx::query_scalar("select key from products where id <> $1 union select key from old_keys where product_id <> $1").bind(but).fetch_all(c).await?;
    Ok(all.into_iter().collect())
}

/// Gives a product another key. The one it had stays its own for good.
pub(crate) async fn rename(c: &mut PgConnection, product: i64, to: &str, actor: &str) -> Result<()> {
    let from: String = sqlx::query_scalar("select key from products where id = $1 for update").bind(product).fetch_one(&mut *c).await?;
    if from == to {
        return Ok(());
    }
    // One it had before is its key again.
    sqlx::query("delete from old_keys where key = $1 and product_id = $2").bind(to).bind(product).execute(&mut *c).await?;
    sqlx::query("insert into old_keys (key, product_id) values ($1,$2) on conflict do nothing").bind(&from).bind(product).execute(&mut *c).await?;
    sqlx::query("update products set key = $2, updated_at = now() where id = $1").bind(product).bind(to).execute(&mut *c).await?;
    event(c, Some(product), None, actor, "product.key_changed", json!({ "from": from, "to": to })).await
}

impl Store {
    /// Changes the keys of the products that are there, once. Ticket numbers stay.
    pub(crate) async fn short_keys(&self) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("select pg_advisory_xact_lock(8)").execute(&mut *tx).await?;
        let done = sqlx::query("insert into settings values ($1, 'true') on conflict (key) do nothing").bind(SHORT).execute(&mut *tx).await?.rows_affected() == 0;
        if done {
            return Ok(());
        }
        let all: Vec<(i64, String, String)> = sqlx::query_as("select id, key, name from products where removed_at is null order by id").fetch_all(&mut *tx).await?;
        let listed = |key: &str, name: &str| {
            let by_name = BY_NAME.iter().find(|x| name.trim().eq_ignore_ascii_case(x.0));
            by_name.or_else(|| BY_KEY.iter().find(|x| x.0 == key)).map(|x| x.1)
        };
        // The listed ones first, so that no other takes a key meant for one of them.
        let (first, then): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| listed(&p.1, &p.2).is_some());
        for (id, key, name) in first.into_iter().chain(then) {
            let wanted = match listed(&key, &name) {
                Some(k) => k,
                None if is_key(&key) => continue,
                None => "",
            };
            let used = taken(&mut tx, id).await?;
            let new = choose(wanted, &name, |k| used.contains(k));
            rename(&mut tx, id, &new, "mandalia").await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// A change by the person, on the product's page.
    pub async fn set_key(&self, product: i64, key: &str) -> Result<()> {
        let key = key.trim().to_ascii_uppercase();
        if !is_key(&key) {
            return refuse("bad_key", "Use 2 or 3 letters from A to Z.");
        }
        let mut tx = self.pool.begin().await?;
        let used = taken(&mut tx, product).await?;
        if used.contains(&key) {
            let name: String = sqlx::query_scalar("select name from products where id = $1").bind(product).fetch_one(&mut *tx).await?;
            return refuse("taken", format!("{key} is or was another product's. {} is free.", choose("", &name, |k| used.contains(k))));
        }
        rename(&mut tx, product, &key, "person").await?;
        tx.commit().await?;
        Ok(())
    }

    /// The key a ticket has now, for one that may be written the old way. Anything else as it is.
    pub async fn current_key(&self, key: &str) -> String {
        self.ticket_by_key(key).await.map_or_else(|_| key.to_owned(), |t| t.key)
    }
}
