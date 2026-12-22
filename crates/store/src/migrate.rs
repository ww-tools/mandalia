//! Numbered, forward-only migrations, embedded in the program. The version lives in the
//! database's `user_version`. A migration is never edited after a release; a change is a
//! new file and a new line in `MIGRATIONS`.

use crate::error::{Result, StoreError};
use rusqlite::Connection;

pub(crate) struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Every migration, in order, with consecutive versions from 1.
pub(crate) const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "base",
    sql: include_str!("../migrations/001_base.sql"),
}];

/// The version of the records this program reads and writes.
pub const SCHEMA_VERSION: u32 = 1;

/// The version the given list ends at.
pub(crate) fn latest(list: &[Migration]) -> u32 {
    list.last().map_or(0, |m| m.version)
}

pub(crate) fn user_version(conn: &Connection) -> Result<u32> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok(u32::try_from(v).unwrap_or(u32::MAX))
}

/// True when the file holds no table at all (a new file).
pub(crate) fn is_empty(conn: &Connection) -> Result<bool> {
    let n: i64 = conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
    Ok(n == 0)
}

/// True when the file holds the table that this program's migrations write.
pub(crate) fn has_migration_table(conn: &Connection) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
        [],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Applies every migration after `from`, each in its own transaction that also moves the
/// version, so a failure leaves the records at the last version that went through whole.
pub(crate) fn apply_from(conn: &mut Connection, list: &[Migration], from: u32) -> Result<()> {
    for m in list.iter().filter(|m| m.version > from) {
        let step = |conn: &mut Connection| -> Result<()> {
            let tx = conn.transaction()?;
            tx.execute_batch(m.sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (m.version, m.name),
            )?;
            tx.pragma_update(None, "user_version", m.version)?;
            tx.commit()?;
            Ok(())
        };
        step(conn).map_err(|e| StoreError::MigrationFailed {
            to: m.version,
            detail: e.detail().unwrap_or_else(|| e.plain()),
        })?;
    }
    Ok(())
}

#[cfg(test)]
/// The schema as text, one block per table or index, for the golden file and for comparing a
/// migrated database with a new one.
pub(crate) fn schema_text(conn: &Connection) -> Result<String> {
    let mut out = format!("user_version = {}\n", user_version(conn)?);
    let mut stmt = conn.prepare(
        "SELECT type, name, sql FROM sqlite_master \
         WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY type DESC, name",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (kind, name, sql) = row?;
        let sql = sql.replace('\r', "");
        out.push_str(&format!("\n-- {kind} {name}\n{sql};\n"));
    }
    Ok(out)
}
