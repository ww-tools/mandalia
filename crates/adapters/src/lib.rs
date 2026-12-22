//! Adapters: the one place a vendor's tool, service or API is named and spoken to.
//!
//! * [`containers`]: the container engine's HTTP interface, over its socket.
//! * [`repos`] and [`workspace`]: the project repositories and the ticket workspaces,
//!   through the `git` program (ADR 0003).
//! * [`forge_local`] and [`smart_http`]: the forge that lives in the data folder.
//! * [`remote`]: a worker of its own reaching that forge over git.
//! * [`conformance`]: what every forge has to do.
//! * [`host`]: the engine's view of this computer.
//! * [`runtime_scripted`]: the agent runtime that plays a script.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

#[cfg(test)]
pub(crate) mod conformance;
pub mod containers;
pub mod forge_local;
mod git;
pub mod host;
mod proc;
pub mod remote;
pub mod repos;
pub mod runtime_scripted;
pub mod smart_http;
pub mod workspace;

#[cfg(test)]
mod testutil;
