//! What the kernel keeps about sign-ins (spec 10 section 5): which credential it holds and for
//! what, whether it still works, and which terms were accepted. Never a value.

use crate::command::ProbeSubject;
use crate::time::{Span, Time};
use serde::{Deserialize, Serialize};

/// How far ahead a known end is told to the person.
const EXPIRY_NOTICE: Span = Span::from_days(14);
/// How often a refused sign-in is looked at again.
pub(crate) const REFUSED_PROBE_EVERY: Span = Span::from_minutes(1);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    pub name: String,
    /// How it signs in, as the provider's declaration names it (`api_key`, `subscription`).
    pub kind: String,
    pub subject: ProbeSubject,
    /// A short digest of the value, to tell one value from the next.
    pub fingerprint: String,
    pub set_at: Time,
    pub last_passed: Option<Time>,
    pub expires_at: Option<Time>,
    /// Where a person cancels it.
    pub revoke_hint: String,
}

impl Credential {
    pub(crate) fn ends_soon(&self, now: Time) -> bool {
        self.expires_at
            .is_some_and(|end| end <= now.plus(EXPIRY_NOTICE))
    }
}

/// Terms the person agreed to: kept once for each item and each text of the terms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermsAccepted {
    pub option: String,
    /// The digest of the text that was shown.
    pub digest: String,
    pub at: Time,
}

/// What the kernel knows of whether a subject's sign-in works. There is one for every subject
/// with a credential, and for one that was refused without any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialCheck {
    pub subject: ProbeSubject,
    /// Changes whenever the credentials of the subject do, so that an answer about an earlier
    /// one is known as late. Never used twice.
    pub epoch: u64,
    /// The subject was refused and nothing has passed since: it is held.
    pub refused: bool,
    /// When a probe of this epoch last answered, or the subject was refused.
    pub answered: Option<Time>,
}

impl CredentialCheck {
    /// True when it was answered on the day `now` is in (UTC).
    pub(crate) fn answered_on_day_of(&self, now: Time) -> bool {
        const DAY: i64 = 86_400_000;
        self.answered
            .is_some_and(|at| at.millis().div_euclid(DAY) == now.millis().div_euclid(DAY))
    }
}

/// A probe the engine is to make now, and the epoch its answer is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueProbe {
    pub subject: ProbeSubject,
    pub epoch: u64,
}

/// A sign-in the person has to look at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialNeed {
    pub subject: ProbeSubject,
    /// The credential, when one is recorded.
    pub name: Option<String>,
    pub why: NeedReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeedReason {
    /// Refused: nothing that uses it runs.
    Refused { since: Time },
    /// Works, and ends (or ended) at `at`.
    Ends { at: Time },
}
