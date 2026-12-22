//! What the state says about sign-ins: what is held, what is to be probed now and what the
//! person has to look at. All of it is read from the records and the time handed in.

use super::State;
use crate::command::ProbeSubject;
use crate::model::credential::{
    Credential, CredentialNeed, DueProbe, NeedReason, REFUSED_PROBE_EVERY,
};
use crate::model::effect::{EffectKind, EffectState};
use crate::time::Time;
use std::collections::BTreeSet;

impl State {
    pub(crate) fn credentials_of<'a>(
        &'a self,
        subject: &'a ProbeSubject,
    ) -> impl Iterator<Item = &'a Credential> {
        self.credentials()
            .values()
            .filter(move |c| &c.subject == subject)
    }

    /// True while an install of this program is asked for and has not ended.
    pub fn program_installing(&self, name: &str) -> bool {
        self.effects().values().any(|e| {
            e.state != EffectState::Applied
                && matches!(&e.kind, EffectKind::ProgramInstall { name: n, .. } if n == name)
        })
    }

    /// Why the last install of this program failed, in words for the person.
    pub fn program_failure(&self, name: &str) -> Option<&str> {
        self.meta().program_failures.get(name).map(String::as_str)
    }

    /// The epoch a probe of this subject is for; its answer carries it back.
    pub fn probe_epoch(&self, subject: &ProbeSubject) -> u64 {
        self.check(subject).map_or(0, |c| c.epoch)
    }

    /// True while the sign-in of this subject is refused: nothing that uses it goes on.
    pub fn is_refused(&self, subject: &ProbeSubject) -> bool {
        self.check(subject).is_some_and(|c| c.refused)
    }

    /// True when nothing may use this subject yet: it is refused, or it has a credential
    /// that no probe has answered for today.
    pub fn sign_in_blocks(&self, subject: &ProbeSubject, now: Time) -> bool {
        self.check(subject)
            .is_some_and(|c| c.refused || !c.answered_on_day_of(now))
    }

    /// The probes to make now: every subject that was set and not answered, or not answered
    /// today, and every refused one a minute after its last answer.
    pub fn probes_due(&self, now: Time) -> Vec<DueProbe> {
        self.checks()
            .values()
            .filter(|c| {
                if c.refused {
                    // An answer from after now means the clock was set back.
                    c.answered
                        .is_none_or(|at| at.plus(REFUSED_PROBE_EVERY) <= now || at > now)
                } else {
                    !c.answered_on_day_of(now)
                }
            })
            .map(|c| DueProbe {
                subject: c.subject.clone(),
                epoch: c.epoch,
            })
            .collect()
    }

    /// What "Needs you" shows: every refused sign-in, and every working one that ends within
    /// 14 days.
    pub fn credential_needs(&self, now: Time) -> Vec<CredentialNeed> {
        let mut out = Vec::new();
        let mut refused = BTreeSet::new();
        for check in self.checks().values().filter(|c| c.refused) {
            refused.insert(&check.subject);
            let waits = crate::model::wait::WaitSubject::Credential(check.subject.clone());
            let since = self
                .incidents()
                .values()
                .filter(|i| i.is_open() && self.wait_for(&waits).is_some())
                .filter(|i| i.kind == crate::model::infra::IncidentKind::Credential)
                .filter(|i| i.subjects.contains(&check.subject.to_string()))
                .map(|i| i.last)
                .min()
                .or(check.answered)
                .unwrap_or(now);
            out.push(CredentialNeed {
                subject: check.subject.clone(),
                name: self
                    .credentials_of(&check.subject)
                    .next()
                    .map(|c| c.name.clone()),
                why: NeedReason::Refused { since },
            });
        }
        for c in self.credentials().values() {
            if let Some(at) = c.expires_at
                && c.ends_soon(now)
                && !refused.contains(&c.subject)
            {
                out.push(CredentialNeed {
                    subject: c.subject.clone(),
                    name: Some(c.name.clone()),
                    why: NeedReason::Ends { at },
                });
            }
        }
        out
    }
}
