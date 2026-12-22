//! The engine: the loop around the pure domain (ADR 0001 point 3). It owns the state behind
//! one writer and the store, applies each command and writes what it changed in one
//! transaction before it answers, runs the tick with a failure boundary around each phase,
//! executes the outbox on its own threads, records every input for replay, and records
//! incidents. It decides nothing about the work: that is `domain`.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod adapters;
pub mod clock;
pub mod config;
mod core;
mod engine;
pub mod error;
pub mod executor;
pub mod phases;
pub mod record;

#[cfg(test)]
mod tests;

pub use adapters::{AdapterError, Adapters, AgentRuntime, Forge, Host, MainSeen, MergeAnswer};
pub use clock::{Clock, SystemClock};
pub use config::{EngineConfig, Housekeeping};
#[cfg(any(test, feature = "test-hooks"))]
pub use core::FailMode;
pub use engine::Engine;
pub use error::{EngineError, Result};
#[cfg(any(test, feature = "test-hooks"))]
pub use executor::CrashPoint;
pub use executor::OutboxStep;
pub use phases::{Phase, PhaseOutcome, PhaseReport, TickReport};
pub use record::{
    Comparison, Input, Note, ReplayError, differences, replay, replay_and_compare, same_bytes,
};
