//! One transaction per command: the rows the command touched, the rows it removed, the audit
//! events it made, the replay row and the request key, all or nothing.

use crate::error::{Result, StoreError};
use crate::store::Store;
use crate::tables::{self, BODY_SCHEMA, SPEND_LOG, Table};
use domain::state::{Changes, Entity, EntityRef, State};
use domain::time::Time;
use rusqlite::types::Value as Sql;
use rusqlite::{Params, Transaction, TransactionBehavior, params_from_iter};
use std::collections::BTreeMap;

/// The recorded input of one command, for the ring buffer the replay tool reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayRow {
    pub tick: u64,
    pub at: Time,
    /// The command, as the engine wrote it down (JSON text).
    pub input: String,
}

/// A request key with the answer to give if it comes again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idempotency {
    pub key: String,
    /// A fingerprint of the request the key came with (a digest of its text). The same key
    /// with another request is a mistake of the caller, not a repeat.
    pub request: String,
    pub at: Time,
    pub response: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Persisted {
    /// How many audit events were appended.
    pub appended: usize,
    /// The number of the last audit event this call appended (0 when it appended none).
    pub last_event: u64,
}

/// The statements of one transaction, counted so that a test can make any one of them fail.
struct Unit<'a> {
    tx: Transaction<'a>,
    count: usize,
    fail_at: Option<usize>,
}

impl Unit<'_> {
    fn step(&mut self) -> Result<()> {
        if self.fail_at == Some(self.count) {
            return Err(StoreError::Db("a write was made to fail".to_string()));
        }
        self.count += 1;
        Ok(())
    }

    fn exec<P: Params>(&mut self, sql: &str, params: P) -> Result<usize> {
        self.step()?;
        Ok(self.tx.prepare_cached(sql)?.execute(params)?)
    }
}

impl Store {
    /// Writes what one command did, in one transaction. On an error nothing is written, and
    /// `changes` (already taken out of the state) is still the caller's to keep or drop.
    ///
    /// The `Meta` row is written every time: the clock moves with every command and is not
    /// always named as a change.
    pub fn persist(
        &mut self,
        changes: &Changes,
        state: &State,
        replay: Option<&ReplayRow>,
        idempotency: Option<&Idempotency>,
    ) -> Result<Persisted> {
        let touched = in_creation_order(changes, state);
        let mut unit = Unit {
            tx: self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?,
            count: 0,
            fail_at: self.fail_at,
        };
        let outcome = write_all(&mut unit, changes, &touched, state, replay, idempotency);
        let outcome = match outcome {
            Ok(done) => unit.step().map(|()| done),
            Err(e) => Err(e),
        };
        self.statements = unit.count;
        outcome.and_then(|done| {
            unit.tx.commit()?;
            Ok(done)
        })
    }
}

impl Store {
    /// Saves a request key with its answer and changes nothing else, in one transaction: for a
    /// request the state refused, so that the same key is answered the same way later, whatever
    /// has happened to the state in between. Fails like `persist` does when the key was used.
    pub fn remember_key(&mut self, idempotency: &Idempotency) -> Result<()> {
        let mut unit = Unit {
            tx: self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?,
            count: 0,
            fail_at: self.fail_at,
        };
        let outcome = write_key(&mut unit, idempotency).and_then(|()| unit.step());
        self.statements = unit.count;
        outcome.and_then(|()| Ok(unit.tx.commit()?))
    }
}

fn write_all(
    unit: &mut Unit<'_>,
    changes: &Changes,
    touched: &[EntityRef],
    state: &State,
    replay: Option<&ReplayRow>,
    idempotency: Option<&Idempotency>,
) -> Result<Persisted> {
    if let Some(idem) = idempotency {
        write_key(unit, idem)?;
    }
    for gone in &changes.removed {
        delete_row(unit, gone)?;
    }
    for what in touched {
        match state.entity(what) {
            Some(entity) => upsert_row(unit, what, &entity)?,
            None => delete_row(unit, what)?,
        }
    }
    let mut last_event = 0;
    for event in &changes.events {
        let actor = serde_json::to_string(&event.actor)?;
        unit.exec(
            "INSERT INTO events (stream, kind, schema, actor, at, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            (
                &event.stream,
                &event.kind,
                event.schema,
                actor,
                event.at.millis(),
                event.payload.to_string(),
            ),
        )?;
        last_event = u64::try_from(unit.tx.last_insert_rowid()).unwrap_or(0);
    }
    if let Some(row) = replay {
        write_replay(unit, row, state.policy().replay_buffer_ticks)?;
    }
    Ok(Persisted {
        appended: changes.events.len(),
        last_event,
    })
}

/// Saves a request key with its answer; a key used before is `KeyUsed` (the same request) or
/// `KeyConflict` (another one).
fn write_key(unit: &mut Unit<'_>, idem: &Idempotency) -> Result<()> {
    let added = unit.exec(
        "INSERT INTO idempotency (id, request, at, response) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (id) DO NOTHING",
        (&idem.key, &idem.request, idem.at.millis(), &idem.response),
    )?;
    if added == 0 {
        let first: String = unit.tx.query_row(
            "SELECT request FROM idempotency WHERE id = ?1",
            [&idem.key],
            |r| r.get(0),
        )?;
        return Err(if first == idem.request {
            StoreError::KeyUsed(idem.key.clone())
        } else {
            StoreError::KeyConflict(idem.key.clone())
        });
    }
    Ok(())
}

fn write_replay(unit: &mut Unit<'_>, row: &ReplayRow, keep_ticks: u32) -> Result<()> {
    unit.exec(
        "INSERT INTO replay (tick, at, input) VALUES (?1, ?2, ?3)",
        (to_i64(row.tick), row.at.millis(), &row.input),
    )?;
    if let Some(oldest_dropped) = row.tick.checked_sub(u64::from(keep_ticks)) {
        unit.exec(
            "DELETE FROM replay WHERE tick <= ?1",
            [to_i64(oldest_dropped)],
        )?;
    }
    Ok(())
}

fn to_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// `Meta` always, then what the command touched. Rows of a kind the state keeps in order are
/// written in the order the state holds them, so that new rows get their place in the table
/// in the order they have in memory (the touched set itself is sorted by name).
fn in_creation_order(changes: &Changes, state: &State) -> Vec<EntityRef> {
    let mut out = vec![EntityRef::Meta];
    out.extend(
        changes
            .touched
            .iter()
            .filter(|r| **r != EntityRef::Meta)
            .cloned(),
    );
    let in_order =
        |r: &EntityRef| tables::by_kind(tables::kind_of_ref(r)).is_some_and(|t| t.ordered);
    if out.iter().filter(|r| in_order(r)).count() >= 2 {
        let position: BTreeMap<EntityRef, usize> = state
            .entity_refs()
            .into_iter()
            .enumerate()
            .map(|(i, r)| (r, i))
            .collect();
        out.sort_by_key(|r| position.get(r).copied().unwrap_or(usize::MAX));
    }
    out
}

fn table_of(what: &EntityRef) -> Result<&'static Table> {
    tables::by_kind(tables::kind_of_ref(what))
        .ok_or_else(|| StoreError::Unreadable("a kind of row with no table".to_string()))
}

fn delete_row(unit: &mut Unit<'_>, what: &EntityRef) -> Result<()> {
    if *what == EntityRef::Meta {
        return Ok(());
    }
    let table = table_of(what)?;
    unit.exec(
        &format!("DELETE FROM {} WHERE id = ?1", table.table),
        [tables::key_of(what)],
    )?;
    Ok(())
}

fn upsert_row(unit: &mut Unit<'_>, what: &EntityRef, entity: &Entity) -> Result<()> {
    let table = table_of(what)?;
    let (kind, body) = tables::split(entity)
        .ok_or_else(|| StoreError::Unreadable("a row would not turn into text".to_string()))?;
    if kind != table.kind {
        return Err(StoreError::Unreadable(format!(
            "a {kind} row was named as a {}",
            table.kind
        )));
    }
    let mut names = vec!["id", "schema", "body"];
    let mut values = vec![
        Sql::Text(tables::key_of(what)),
        Sql::Integer(i64::from(BODY_SCHEMA)),
        Sql::Text(body.to_string()),
    ];
    for col in table.cols {
        names.push(col.name);
        values.push(tables::column_value(&body, col));
    }
    let marks: Vec<String> = (1..=names.len()).map(|i| format!("?{i}")).collect();
    let sets: Vec<String> = names
        .iter()
        .skip(1)
        .map(|n| format!("{n} = excluded.{n}"))
        .collect();
    let guard = table
        .guard
        .map_or_else(String::new, |g| format!(" WHERE {g}"));
    let sql = format!(
        "INSERT INTO {t} ({cols}) VALUES ({marks}) ON CONFLICT (id) DO UPDATE SET {sets}{guard}",
        t = table.table,
        cols = names.join(", "),
        marks = marks.join(", "),
        sets = sets.join(", "),
    );
    unit.exec(&sql, params_from_iter(values))?;
    if let Entity::Spend(_) = entity {
        log_spend(unit, what, &body)?;
    }
    Ok(())
}

/// The permanent copy of a spend row.
fn log_spend(unit: &mut Unit<'_>, what: &EntityRef, body: &serde_json::Value) -> Result<()> {
    let mut names = vec!["id"];
    let mut values = vec![Sql::Text(tables::key_of(what))];
    for col in SPEND_LOG {
        names.push(col.name);
        values.push(tables::column_value(body, col));
    }
    let marks: Vec<String> = (1..=names.len()).map(|i| format!("?{i}")).collect();
    let sql = format!(
        "INSERT OR REPLACE INTO spend_log ({}) VALUES ({})",
        names.join(", "),
        marks.join(", ")
    );
    unit.exec(&sql, params_from_iter(values))?;
    Ok(())
}

impl Store {
    /// The answer given the first time a request key was used; `None` when it never was.
    pub fn idempotent(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .conn
            .query_row(
                "SELECT response FROM idempotency WHERE id = ?1",
                [key],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Forgets the request keys used before `before`; returns how many.
    pub fn forget_keys_before(&self, before: Time) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM idempotency WHERE at < ?1", [before.millis()])?)
    }
}
