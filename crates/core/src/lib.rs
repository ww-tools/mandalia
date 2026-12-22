//! The pure domain: types, state machines and rules, with no clock, file, network or randomness.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
pub mod apply;
mod brief;
pub use brief::{brief_mark, brief_of};
pub mod command;
pub mod cron;
pub mod escalation;
pub mod invariants;
pub mod manifest;
pub mod model;
pub mod names;
pub mod output;
pub mod pipeline;
pub mod policy;
pub mod state;
pub mod time;
pub mod types;
pub mod verify_plan;

#[cfg(test)]
mod attacks;
#[cfg(test)]
mod credential_scenarios;
#[cfg(test)]
mod draft_scenarios;
#[cfg(test)]
mod finding_scenarios;
#[cfg(test)]
mod lifecycle_scenarios;
#[cfg(test)]
mod pipeline_scenarios;
#[cfg(test)]
mod properties;
#[cfg(test)]
mod scenarios;
#[cfg(test)]
mod sim;
#[cfg(test)]
mod task_scenarios;
#[cfg(test)]
mod workflow_scenarios;
