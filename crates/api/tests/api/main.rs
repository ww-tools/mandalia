//! The interface, over real sockets, with a real engine and store on a temporary folder and
//! adapters that always succeed.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access;
mod accounts;
mod attack;
mod care;
mod changes;
mod drafts;
mod fuzz;
mod git;
mod golden;
mod ids;
mod resources;
mod secrets;
mod settings;
mod support;
mod worker;
