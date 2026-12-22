//! `record.json`: the history of an install. When and by whom terms were
//! accepted, what each credential's last test found and when, and what engine
//! was found. It may differ from one machine and one day to the next, and it is
//! never an input to the settings, the places or the personal file (A27).
//!
//! Terms are kept once for each item, version of the terms and person, so a
//! second run never adds a line.

use crate::host::{Host, sha256_hex};
use crate::model::{ProbeOutcome, SCHEMA, check_schema, first_schema, parse_file};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accepted {
    pub item: String,
    /// Names the wording that was shown, so new wording is asked again.
    pub terms_version: String,
    pub person: String,
    pub accepted_at: u64,
}

/// What is known about one stored credential besides the credential.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialSeen {
    pub set_at: u64,
    pub last_probe: ProbeOutcome,
    /// When `last_probe` was first found, not when it was last checked.
    pub last_probe_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineSeen {
    pub name: String,
    /// What was found. It cannot be the same on every machine.
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    #[serde(default = "first_schema")]
    pub schema: u32,
    pub terms: Vec<Accepted>,
    /// By the name of the secret.
    pub credentials: BTreeMap<String, CredentialSeen>,
    pub engine: Option<EngineSeen>,
}

impl Default for Record {
    fn default() -> Self {
        Record {
            schema: SCHEMA,
            terms: Vec::new(),
            credentials: BTreeMap::new(),
            engine: None,
        }
    }
}

/// Names the wording of a set of terms, so that changed wording is a new version.
pub(crate) fn terms_version(text: &str) -> String {
    sha256_hex(text.as_bytes()).chars().take(12).collect()
}

impl Record {
    /// A missing file is an empty record. A file from a newer release is refused.
    pub fn load(host: &Host) -> Result<Record, String> {
        let path = host.record_path();
        let text = match host.read_text(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Record::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let record: Record = parse_file("The record of this install", &text)?;
        check_schema("The record of this install", record.schema)?;
        Ok(record)
    }

    /// Saves the record when there is an application folder to keep it in.
    /// Returns true if the file was written.
    pub fn save(&self, host: &Host) -> io::Result<bool> {
        if !host.is_dir(&host.install_dir) {
            return Ok(false);
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        host.write_if_different(&host.record_path(), (text + "\n").as_bytes())
    }

    /// Notes an acceptance unless that person already accepted that wording of
    /// that item. The first date is kept. Returns true if a line was added.
    pub fn accept(&mut self, item: &str, terms_version: &str, person: &str, at: u64) -> bool {
        let known = self
            .terms
            .iter()
            .any(|t| t.item == item && t.terms_version == terms_version && t.person == person);
        if !known {
            self.terms.push(Accepted {
                item: item.to_string(),
                terms_version: terms_version.to_string(),
                person: person.to_string(),
                accepted_at: at,
            });
        }
        !known
    }

    /// Notes what a credential's test found. The date it was first set is
    /// kept, and so is the date of a result that has not changed: a second run
    /// that finds the same thing writes nothing (spec 10 section 11.1, Again).
    pub(crate) fn note_probe(&mut self, name: &str, outcome: ProbeOutcome, at: u64) {
        let (set_at, since) = match self.credentials.get(name) {
            Some(seen) if seen.last_probe == outcome => (seen.set_at, seen.last_probe_at),
            Some(seen) => (seen.set_at, at),
            None => (at, at),
        };
        self.credentials.insert(
            name.to_string(),
            CredentialSeen {
                set_at,
                last_probe: outcome,
                last_probe_at: since,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_are_kept_once_for_each_item_wording_and_person() {
        let mut record = Record::default();
        assert!(record.accept("docker-desktop", "aaa", "wren", 1));
        assert!(!record.accept("docker-desktop", "aaa", "wren", 2));
        assert!(record.accept("docker-desktop", "bbb", "wren", 3));
        assert!(record.accept("docker-desktop", "aaa", "sam", 4));
        assert_eq!(record.terms.len(), 3);
        assert_eq!(record.terms[0].accepted_at, 1);
    }

    #[test]
    fn a_probe_that_finds_the_same_thing_again_changes_nothing() {
        let proven = ProbeOutcome::Proven {
            identity: String::new(),
            reach: vec!["model-a".to_string()],
            note: String::new(),
        };
        let mut record = Record::default();
        record.note_probe("k", proven.clone(), 10);
        let once = record.clone();
        record.note_probe("k", proven, 99);
        assert_eq!(record, once);
        record.note_probe(
            "k",
            ProbeOutcome::Unproven {
                reason: "x".to_string(),
            },
            120,
        );
        assert_eq!(record.credentials["k"].set_at, 10);
        assert_eq!(record.credentials["k"].last_probe_at, 120);
    }

    #[test]
    fn changed_wording_is_a_new_version() {
        assert_eq!(terms_version("a"), terms_version("a"));
        assert_ne!(terms_version("a"), terms_version("b"));
    }
}
