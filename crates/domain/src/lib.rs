//! Pure rules. No I/O and no clock: time is always an argument.
pub mod kinds;
pub mod ladder;
pub mod repeats;
pub mod results;
pub mod tickets;
pub mod uses;

pub use kinds::*;

/// The only sites a step can reach: the relay lets these through, and whoever asks the person
/// something is told them.
pub const HOSTS: &[&str] = &["api.anthropic.com", "platform.claude.com", "registry.npmjs.org"];
