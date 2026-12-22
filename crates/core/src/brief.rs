//! The mark of each role's brief text: the first 12 hex digits of its sha-256, so that a
//! changed text is a new line in the figures. The version of the templates themselves is the
//! kernel's own version.

use crate::types::Role;
use sha2::{Digest, Sha256};

fn text(role: Role) -> &'static str {
    match role {
        Role::Intake => include_str!("../../agents/briefs/intake.md"),
        Role::Onboard => include_str!("../../agents/briefs/onboard.md"),
        Role::Implement => include_str!("../../agents/briefs/implement.md"),
        Role::Review => include_str!("../../agents/briefs/review.md"),
        Role::Diagnose => include_str!("../../agents/briefs/diagnose.md"),
        Role::Perform => include_str!("../../agents/briefs/perform.md"),
    }
}

/// The mark of any template text.
pub fn brief_mark(template: &str) -> String {
    Sha256::digest(template.as_bytes())
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The mark of the brief a role is given by this release.
pub fn brief_of(role: Role) -> String {
    brief_mark(text(role))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_twelve_hex_digits_of_the_sha_256() {
        assert_eq!(brief_mark("abc"), "ba7816bf8f01");
        assert_ne!(brief_of(Role::Implement), brief_of(Role::Review));
    }
}
