//! mandalia setup: gets a fresh machine to an installed, credentialed mandalia, and back
//! to a clean machine again. The installer is this same program.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod answers;
pub mod checks;
pub mod deps;
pub mod doctor;
#[cfg(feature = "test-hooks")]
pub mod fake;
pub mod fetch;
pub mod folders;
pub mod host;
pub mod manifest;
pub mod model;
pub mod probe;
pub mod programs;
pub mod real;
pub mod record;
pub mod render;
pub mod secrets;
pub mod settings;
pub mod steps;
pub mod uninstall;
pub mod wizard;

#[cfg(windows)]
mod windows;
