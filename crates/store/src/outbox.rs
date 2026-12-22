//! The outbox as the executor uses it. The effects live in the state as rows of the `outbox`
//! table. An executor claims the next due one, runs it, and records the result here before the
//! engine applies the result to the state; the result is recorded once. A claim lasts for the
//! run of the program: on the next start every claim is let go, so an effect that was being
//! executed when the program stopped is executed again (at least once).

use crate::error::{Result, StoreError};
use crate::store::Store;
use crate::tables;
use domain::model::effect::{Effect, EffectResult, EffectState};
use domain::state::EntityRef;
use domain::time::Time;
use domain::types::EffectId;
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutboxCounts {
    pub pending: u64,
    pub claimed: u64,
    /// Executed, with the result recorded and not yet applied by the engine.
    pub done: u64,
    pub applied: u64,
}

fn key(id: EffectId) -> String {
    tables::key_of(&EntityRef::Effect(id))
}

fn parse(text: &str) -> Result<Effect> {
    Ok(serde_json::from_str(text)?)
}

impl Store {
    /// Takes the next pending effect that is due at `now` (earliest `next_try`, then the
    /// order it was queued) and marks it claimed; `None` when nothing is due.
    pub fn claim_next(&self, now: Time) -> Result<Option<Effect>> {
        let body: Option<String> = self
            .conn
            .query_row(
                "UPDATE outbox SET claimed = 1 WHERE id = ( \
                   SELECT id FROM outbox WHERE state = 'pending' AND claimed = 0 AND next_try <= ?1 \
                   ORDER BY next_try, seq LIMIT 1) RETURNING body",
                [now.millis()],
                |r| r.get(0),
            )
            .optional()?;
        body.map(|text| parse(&text)).transpose()
    }

    /// Records the result of an effect. True the first time; false when a result was
    /// already recorded (or the effect is not in the outbox), which changes nothing.
    pub fn mark_done(&mut self, id: EffectId, result: &EffectResult) -> Result<bool> {
        #[cfg(any(test, feature = "test-hooks"))]
        if self.fail_record {
            return Err(StoreError::Db("a failure made on purpose".to_string()));
        }
        let tx = self.conn.transaction()?;
        let text: Option<String> = tx
            .query_row("SELECT body FROM outbox WHERE id = ?1", [key(id)], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(text) = text else {
            return Ok(false);
        };
        let mut effect = parse(&text)?;
        if effect.state != EffectState::Pending {
            return Ok(false);
        }
        effect.state = EffectState::Done(result.clone());
        tx.execute(
            "UPDATE outbox SET body = ?2, state = 'done', claimed = 0 WHERE id = ?1",
            params![key(id), serde_json::to_string(&effect)?],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// An attempt failed for a reason that may pass: counts the try, sets the next time and
    /// lets the claim go. False when the effect is not pending.
    pub fn retry_later(&mut self, id: EffectId, next_try: Time) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let text: Option<String> = tx
            .query_row("SELECT body FROM outbox WHERE id = ?1", [key(id)], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(text) = text else {
            return Ok(false);
        };
        let mut effect = parse(&text)?;
        if effect.state != EffectState::Pending {
            return Ok(false);
        }
        effect.tries = effect.tries.saturating_add(1);
        effect.next_try = next_try;
        tx.execute(
            "UPDATE outbox SET body = ?2, tries = ?3, next_try = ?4, claimed = 0 WHERE id = ?1",
            params![
                key(id),
                serde_json::to_string(&effect)?,
                i64::from(effect.tries),
                next_try.millis()
            ],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Lets the claim on a pending effect go and puts its next try at `next_try`, without
    /// counting a try: the effect was not carried out, only made to wait for something (an earlier
    /// call for the same ticket that is still running). False when the effect is not pending.
    pub fn defer(&mut self, id: EffectId, next_try: Time) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let text: Option<String> = tx
            .query_row("SELECT body FROM outbox WHERE id = ?1", [key(id)], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(text) = text else {
            return Ok(false);
        };
        let mut effect = parse(&text)?;
        if effect.state != EffectState::Pending {
            return Ok(false);
        }
        effect.next_try = next_try;
        tx.execute(
            "UPDATE outbox SET body = ?2, next_try = ?3, claimed = 0 WHERE id = ?1",
            params![key(id), serde_json::to_string(&effect)?, next_try.millis()],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Effects whose result is recorded but not yet applied to the state, oldest first: after a
    /// restart the engine applies these before anything else.
    pub fn results_to_apply(&self) -> Result<Vec<(EffectId, EffectResult)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT body FROM outbox WHERE state = 'done' ORDER BY seq")?;
        let bodies: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = Vec::new();
        for text in bodies {
            let effect = parse(&text)?;
            if let EffectState::Done(result) = effect.state {
                out.push((effect.id, result));
            }
        }
        Ok(out)
    }

    pub fn outbox_counts(&self) -> Result<OutboxCounts> {
        let count = |sql: &str| -> Result<u64> {
            let n: i64 = self.conn.query_row(sql, [], |r| r.get(0))?;
            u64::try_from(n).map_err(|_| StoreError::Db("a negative count".to_string()))
        };
        Ok(OutboxCounts {
            pending: count("SELECT count(*) FROM outbox WHERE state = 'pending'")?,
            claimed: count("SELECT count(*) FROM outbox WHERE state = 'pending' AND claimed = 1")?,
            done: count("SELECT count(*) FROM outbox WHERE state = 'done'")?,
            applied: count("SELECT count(*) FROM outbox WHERE state = 'applied'")?,
        })
    }

    /// Lets every claim go (done at every start).
    pub(crate) fn release_claims(&self) -> Result<()> {
        self.conn
            .execute("UPDATE outbox SET claimed = 0 WHERE claimed <> 0", [])?;
        Ok(())
    }
}
