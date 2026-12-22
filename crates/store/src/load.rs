//! Reading the state back: every row of every kind, in the order it was first written.

use crate::error::{Result, StoreError};
use crate::store::Store;
use crate::tables::{self, TABLES};
use domain::state::{Entity, State};

impl Store {
    /// The state the stored rows describe. A new root gives an empty state.
    pub fn load(&self) -> Result<State> {
        let mut rows = Vec::new();
        for table in TABLES {
            let mut stmt = self.conn.prepare_cached(&format!(
                "SELECT schema, body FROM {} ORDER BY seq",
                table.table
            ))?;
            let found =
                stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for row in found {
                let (schema, text) = row?;
                rows.push(read_row(table.kind, schema, &text)?);
            }
        }
        Ok(State::load(rows))
    }
}

fn read_row(kind: &str, schema: i64, text: &str) -> Result<Entity> {
    let unreadable = |why: &str| StoreError::Unreadable(format!("a {kind} row: {why}"));
    let body: serde_json::Value =
        serde_json::from_str(text).map_err(|e| unreadable(&e.to_string()))?;
    let schema = u32::try_from(schema).map_err(|_| unreadable("its version is not a number"))?;
    let body = tables::upgrade_body(schema, body)
        .ok_or_else(|| unreadable(&format!("it was saved in format {schema}")))?;
    let mut wrapped = serde_json::Map::new();
    wrapped.insert(kind.to_string(), body);
    serde_json::from_value(serde_json::Value::Object(wrapped))
        .map_err(|e| unreadable(&e.to_string()))
}
