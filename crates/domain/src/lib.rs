//! Pure rules. No I/O and no clock: time is always an argument.
pub mod fields;
pub mod hours;
pub mod icon;
pub mod keys;
pub mod kinds;
pub mod ladder;
pub mod libraries;
pub mod matching;
pub mod milestones;
pub mod repeats;
pub mod results;
pub mod sources;
pub mod tickets;
pub mod tools;
pub mod uses;
pub mod versions;
pub mod wanted;

pub use kinds::*;

/// The sites every step can reach, beside its product's own sources: the relay lets these
/// through, and whoever asks the person something is told them.
pub const HOSTS: &[&str] = &["api.anthropic.com", "platform.claude.com", "registry.npmjs.org"];
