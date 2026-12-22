//! Adapters: the one place a vendor's tool, service or API is named and spoken to.
//!
//! * [`containers`]: the container engine's HTTP interface, over its socket.
//! * [`repos`] and [`workspace`]: the project repositories and the ticket workspaces,
//!   through the `git` program (ADR 0003).
//! * [`forge_local`] and [`smart_http`]: the forge that lives in the data folder.
//! * [`remote`]: a worker of its own reaching that forge over git.
//! * [`conformance`]: what every forge has to do.
//! * `conformance_roles`: what every role of a runtime is held to, for the runner's tests.
//! * [`host`]: the engine's view of this computer.
//! * [`program`]: installing the program a runtime needs (ADR 0013).
//! * [`runtime`]: what an agent runtime is, with [`runtime_scripted`], which plays a script,
//!   and [`runtime_claude`], the Claude Code program (ADR 0011).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

#[cfg(test)]
pub(crate) mod conformance;
#[cfg(any(test, feature = "role-suite"))]
pub mod conformance_roles;
pub mod containers;
pub mod credential;
pub mod diff;
pub mod forge_local;
mod git;
pub mod host;
pub mod leak;
mod proc;
pub mod program;
pub mod remote;
pub mod repos;
pub mod runtime;
pub mod runtime_claude;
pub mod runtime_scripted;
pub mod sign_in;
pub mod smart_http;
pub mod workspace;

#[cfg(test)]
mod testutil;
