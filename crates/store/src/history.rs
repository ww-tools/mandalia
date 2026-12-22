//! The reads the interface needs that the in-memory state does not keep: the audit events, by
//! stream or by time, a page at a time, and what was spent over a time.

use crate::error::{Result, StoreError};
use crate::persist::ReplayRow;
use crate::store::Store;
use domain::model::event::{Actor, Event};
use domain::time::{Money, Time};
use rusqlite::params_from_iter;
use rusqlite::types::Value as Sql;

pub(crate) const MAX_PAGE: usize = 1_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// Oldest first: how a stream is followed from a `Last-Event-ID`.
    #[default]
    Oldest,
    /// Newest first: how an activity list is shown.
    Newest,
}

/// Which events. Every part that is empty or `None` matches everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventQuery {
    /// An event is about one of these (`ticket/APP-1`, `project/app`).
    pub streams: Vec<String>,
    pub kinds: Vec<String>,
    /// From this moment on (included).
    pub from: Option<Time>,
    /// Until this moment (not included).
    pub until: Option<Time>,
    pub order: Order,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEvent {
    /// The place of the event in the log; the cursor of a page.
    pub seq: u64,
    pub event: Event,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Pass this as `after` to get the next page; `None` when this was the last.
    pub next: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpendGroup {
    Project,
    Account,
    Profile,
    Brief,
    /// By calendar day (UTC), as `YYYY-MM-DD`.
    Day,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpendTotal {
    pub key: String,
    pub cost: Money,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// False when an attempt in the group never said its cost: `cost` reads "at least".
    pub cost_known: bool,
    pub attempts: u64,
}

impl Store {
    /// One page of events. `after` is the cursor of the previous page (`next`), or `None` for
    /// the first; `limit` is clamped to 1 to `MAX_PAGE`.
    pub fn events(
        &self,
        query: &EventQuery,
        after: Option<u64>,
        limit: usize,
    ) -> Result<Page<StoredEvent>> {
        let limit = limit.clamp(1, MAX_PAGE);
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<Sql> = Vec::new();
        let mut add_list = |column: &str, list: &[String]| {
            if !list.is_empty() {
                let marks = vec!["?"; list.len()].join(", ");
                clauses.push(format!("{column} IN ({marks})"));
                values.extend(list.iter().cloned().map(Sql::Text));
            }
        };
        add_list("stream", &query.streams);
        add_list("kind", &query.kinds);
        if let Some(from) = query.from {
            clauses.push("at >= ?".to_string());
            values.push(Sql::Integer(from.millis()));
        }
        if let Some(until) = query.until {
            clauses.push("at < ?".to_string());
            values.push(Sql::Integer(until.millis()));
        }
        if let Some(after) = after {
            let cursor = i64::try_from(after).unwrap_or(i64::MAX);
            clauses.push(
                if query.order == Order::Oldest {
                    "seq > ?"
                } else {
                    "seq < ?"
                }
                .to_string(),
            );
            values.push(Sql::Integer(cursor));
        }
        let wher = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        let direction = if query.order == Order::Oldest {
            "ASC"
        } else {
            "DESC"
        };
        let sql = format!(
            "SELECT seq, stream, kind, schema, actor, at, payload FROM events{wher} ORDER BY seq {direction} LIMIT {}",
            limit + 1
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let raw: Vec<Raw> = stmt
            .query_map(params_from_iter(values), |r| {
                Ok(Raw {
                    seq: r.get(0)?,
                    stream: r.get(1)?,
                    kind: r.get(2)?,
                    schema: r.get(3)?,
                    actor: r.get(4)?,
                    at: r.get(5)?,
                    payload: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        let more = raw.len() > limit;
        let items = raw
            .into_iter()
            .take(limit)
            .map(Raw::into_event)
            .collect::<Result<Vec<_>>>()?;
        let next = if more {
            items.last().map(|e| e.seq)
        } else {
            None
        };
        Ok(Page { items, next })
    }

    /// One page of the recorded inputs of the ticks `from_tick` to `to_tick` (both included),
    /// oldest first, from the ring the engine keeps for an incident to capture. `after` is the
    /// cursor of the previous page (`next`), or `None` for the first.
    pub fn replay_rows(
        &self,
        from_tick: u64,
        to_tick: u64,
        after: Option<u64>,
        limit: usize,
    ) -> Result<Page<ReplayRow>> {
        let limit = limit.clamp(1, MAX_PAGE);
        let tick = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, tick, at, input FROM replay WHERE tick >= ?1 AND tick <= ?2 AND seq > ?3 \
             ORDER BY seq LIMIT ?4",
        )?;
        let raw: Vec<(i64, i64, i64, String)> = stmt
            .query_map(
                (
                    tick(from_tick),
                    tick(to_tick),
                    tick(after.unwrap_or(0)),
                    i64::try_from(limit + 1).unwrap_or(i64::MAX),
                ),
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?
            .collect::<std::result::Result<_, _>>()?;
        let more = raw.len() > limit;
        let mut items = Vec::new();
        let mut next = None;
        for (seq, tick, at, input) in raw.into_iter().take(limit) {
            next = u64::try_from(seq).ok();
            items.push(ReplayRow {
                tick: u64::try_from(tick).unwrap_or(0),
                at: Time::from_millis(at),
                input,
            });
        }
        Ok(Page {
            items,
            next: if more { next } else { None },
        })
    }

    /// What was spent between two moments (`from` included, `until` not), grouped, biggest
    /// group first. It reads the permanent log, so it reaches back beyond what the state keeps.
    pub fn spend_totals(
        &self,
        from: Time,
        until: Time,
        group: SpendGroup,
    ) -> Result<Vec<SpendTotal>> {
        let key = match group {
            SpendGroup::Project => "COALESCE(project, '')",
            SpendGroup::Account => "COALESCE(account, '')",
            SpendGroup::Profile => "COALESCE(profile, '')",
            SpendGroup::Brief => "COALESCE(brief, '')",
            SpendGroup::Day => "CAST(at / 86400000 AS TEXT)",
        };
        let sql = format!(
            "SELECT {key} AS k, sum(cost), sum(tokens_in), sum(tokens_out), count(*), min(cost_known) FROM spend_log \
             WHERE at >= ?1 AND at < ?2 GROUP BY k ORDER BY sum(cost) DESC, k"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([from.millis(), until.millis()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, bool>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (k, cost, tokens_in, tokens_out, attempts, cost_known) = row?;
            let key = if group == SpendGroup::Day {
                day_name(k.parse::<i64>().unwrap_or(0))
            } else {
                k
            };
            out.push(SpendTotal {
                key,
                cost: Money::from_micros(cost),
                tokens_in: u64::try_from(tokens_in).unwrap_or(0),
                tokens_out: u64::try_from(tokens_out).unwrap_or(0),
                cost_known,
                attempts: u64::try_from(attempts).unwrap_or(0),
            });
        }
        if group == SpendGroup::Day {
            out.sort_by(|a, b| a.key.cmp(&b.key));
        }
        Ok(out)
    }
}

fn day_name(days: i64) -> String {
    let civil = Time::from_millis(days.saturating_mul(86_400_000)).civil();
    format!("{:04}-{:02}-{:02}", civil.year, civil.month, civil.day)
}

struct Raw {
    seq: i64,
    stream: String,
    kind: String,
    schema: i64,
    actor: String,
    at: i64,
    payload: String,
}

impl Raw {
    fn into_event(self) -> Result<StoredEvent> {
        let actor: Actor = serde_json::from_str(&self.actor)?;
        let payload: serde_json::Value = serde_json::from_str(&self.payload)?;
        Ok(StoredEvent {
            seq: u64::try_from(self.seq).map_err(|_| {
                StoreError::Unreadable("an event with a negative number".to_string())
            })?,
            event: Event {
                stream: self.stream,
                kind: self.kind,
                schema: u32::try_from(self.schema).unwrap_or(0),
                payload,
                actor,
                at: Time::from_millis(self.at),
            },
        })
    }
}
