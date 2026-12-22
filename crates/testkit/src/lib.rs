//! Shared test support: the state-space explorer for the formal models, and the simulation
//! of the whole kernel (spec 07 section 3, spec 09 sections 2.7, 2.10 and 2.11).
//!
//! The simulation runs the real engine on a real store in a temporary folder with a clock
//! that moves when told, a fake forge that holds toy repositories, a fake host, a scripted
//! agent runtime and a fake runner that follows the domain's verify plan. Faults are
//! injected from a seed. After every step the world asserts every invariant of the domain,
//! and a failed assertion prints the seed.
//!
//! This crate is test support: a check that fails must stop the test with a message, so the
//! lints that forbid `panic!` and `unwrap` do not apply here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod chaos;
pub mod clock;
pub mod explore;
pub mod reference;
pub mod repo;
pub mod rng;
pub mod runner;
pub mod scenario;
pub mod universe;
pub mod world;

#[cfg(test)]
mod t_crash;
#[cfg(test)]
mod t_faults;
#[cfg(test)]
mod t_flow;
#[cfg(test)]
mod t_model;
#[cfg(test)]
mod t_regress_a;
#[cfg(test)]
mod t_regress_b;
#[cfg(test)]
mod t_replay;
#[cfg(test)]
mod t_review;
