//! PostgreSQL. The only place with SQL.
mod addresses;
pub mod areas;
pub mod fields;
pub mod github;
pub mod hunts;
pub mod keys;
pub mod looks;
pub mod milestones;
mod moves;
pub mod planning;
pub mod repeats;
pub mod rows;
pub mod sorting;
pub mod system;
pub mod tickets;
pub mod versions;
mod wanted;
pub mod work;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgConnection, PgPool};

pub use rows::*;
pub use sqlx::types::Json;

const LOCK: i64 = 0x6d61_6e64;

#[derive(Clone)]
pub struct Store {
    pub pool: PgPool,
}

/// A refusal a person can act on. Anything else is a fault.
#[derive(Debug)]
pub struct Refused {
    pub code: &'static str,
    pub message: String,
}
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Refused {}

pub fn refuse<T>(code: &'static str, message: impl Into<String>) -> Result<T> {
    Err(Refused { code, message: message.into() }.into())
}

/// The row asked for, or the words for its not being there.
pub(crate) fn found<T>(row: Option<T>, gone: impl Into<String>) -> Result<T> {
    row.map_or_else(|| refuse("not_found", gone), Ok)
}

impl Store {
    /// Connects and brings the schema up to date.
    pub async fn open(url: &str) -> Result<Store> {
        let options: PgConnectOptions = url.parse()?;
        let pool = PgPoolOptions::new().max_connections(12).connect_with(options).await.context("The database did not answer")?;
        sqlx::migrate!().run(&pool).await.context("The database could not be brought up to date")?;
        let store = Store { pool };
        store.short_keys().await.context("The products' keys could not be shortened")?;
        Ok(store)
    }

    /// Held for the life of the engine, so that two never write at once. Keep the connection.
    pub async fn lock(&self) -> Result<PgConnection> {
        let mut c = self.pool.acquire().await?.detach();
        let got: bool = sqlx::query_scalar("select pg_try_advisory_lock($1)").bind(LOCK).fetch_one(&mut c).await?;
        if !got {
            bail!("Another mandalia engine is already using this database");
        }
        Ok(c)
    }
}

/// Records what happened, in the same transaction as the change.
pub async fn event(c: &mut PgConnection, product: Option<i64>, ticket: Option<i64>, actor: &str, kind: &str, payload: Value) -> Result<()> {
    sqlx::query("insert into events (product_id, ticket_id, actor, kind, payload) values ($1,$2,$3,$4,$5)").bind(product).bind(ticket).bind(actor).bind(kind).bind(payload).execute(c).await?;
    Ok(())
}

pub(crate) fn changed(field: &str, from: Value, to: Value) -> Value {
    json!({ "field": field, "from": from, "to": to })
}

#[cfg(test)]
mod tests {
    /// Two with one number stop the database from being set up.
    #[test]
    fn every_migration_has_its_own_number() {
        let all = sqlx::migrate!();
        let numbers: std::collections::BTreeSet<i64> = all.iter().map(|m| m.version).collect();
        assert_eq!(numbers.len(), all.iter().count());
    }
}
