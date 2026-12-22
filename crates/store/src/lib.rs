//! The only crate that talks to the database: the audit events, one table per kind of row,
//! the outbox, the blob store, backups and migrations (ADR 0001 point 2, ADR 0006 section 4).
//!
//! The in-memory `domain::state::State` is the working copy and the tables are the durable
//! one. After each command the engine calls `Store::persist` with what `take_changes` named,
//! and on start it calls `Store::load`. Raw SQL appears in this crate and nowhere else.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod backup;
pub mod blobs;
pub mod error;
mod figures;
pub mod history;
mod load;
pub mod migrate;
pub mod outbox;
pub mod persist;
pub mod store;
mod tables;

pub use backup::{BackupInfo, Verified, restore, verify_backup};
pub use blobs::{BlobReport, Blobs};
pub use error::{Result, StoreError};
pub use figures::{FigureLine, Figures, InputUse};
pub use history::{EventQuery, Order, Page, SpendGroup, SpendTotal, StoredEvent};
pub use migrate::SCHEMA_VERSION;
pub use outbox::OutboxCounts;
pub use persist::{Idempotency, Persisted, ReplayRow};
pub use store::{Durability, Layout, Options, Store};

#[cfg(test)]
mod tests;
