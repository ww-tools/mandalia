//! Credentials in the interface: names, kinds and fingerprints go out, values only go in.
//! The values are kept by setup's secret store under the data root; what a test found is kept
//! beside it, without the value.

use crate::auth::write_private;
use crate::error::ApiError;
use crate::logs::redact;
use config::Config;
use domain::time::Time;
use serde::{Deserialize, Serialize};
use setup::catalogue::{AuthOption, Catalogue, run_probe};
use setup::host::Host;
use setup::model::{OptionKind, ProbeOutcome, SecretValue, valid_secret_name};
use setup::secrets::{SecretMeta, SecretStore};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

const TESTS_FILE: &str = "secret-tests.json";
const VALUE_MAX: usize = 16 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tested {
    pub at: Time,
    pub ok: bool,
    pub message: String,
}

/// One credential as the person sees it.
#[derive(Debug)]
pub struct Credential {
    pub name: String,
    pub kind: &'static str,
    pub label: String,
    /// Absent when the settings name it and nothing is stored.
    pub fingerprint: Option<String>,
    pub revoke_hint: Option<String>,
    pub last_tested: Option<Tested>,
}

pub struct Vault {
    root: PathBuf,
    catalogue: Catalogue,
    lock: Mutex<()>,
}

/// `runtime.<account>.<part>` or `forge.<connection>.<part>`.
struct Parts<'a> {
    kind: OptionKind,
    account: &'a str,
    part: &'a str,
}

fn parts(name: &str) -> Option<Parts<'_>> {
    let mut pieces = name.splitn(3, '.');
    let kind = match pieces.next()? {
        "runtime" => OptionKind::Runtime,
        "forge" => OptionKind::Forge,
        _ => return None,
    };
    let account = pieces.next().filter(|a| !a.is_empty())?;
    let part = pieces.next().filter(|p| !p.is_empty())?;
    valid_secret_name(name).then_some(Parts {
        kind,
        account,
        part,
    })
}

/// True for a name a key can be stored under.
pub(crate) fn is_key_name(name: &str) -> bool {
    parts(name).is_some()
}

fn no_such() -> ApiError {
    ApiError::not_found("There is no stored key by that name.")
}

fn unkept(_: std::io::Error) -> ApiError {
    ApiError::server("The key store could not be read or written.")
}

impl Vault {
    pub fn new(root: &Path, catalogue: Catalogue) -> Vault {
        Vault {
            root: root.to_path_buf(),
            catalogue,
            lock: Mutex::new(()),
        }
    }

    fn locked(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn host(&self) -> Host {
        // A host rooted at the data root: nothing outside it is touched.
        Host::sandbox(&self.root)
    }

    /// The names of the values that are stored.
    pub fn stored(&self) -> Result<Vec<String>, ApiError> {
        let host = self.host();
        let list = SecretStore::at(&host, &self.root)
            .try_list()
            .map_err(|_| ApiError::server("The key store could not be read."))?;
        Ok(list.into_iter().map(|m| m.name).collect())
    }

    /// The catalogue row a name belongs to: the one the account signs in with, else the first
    /// that stores a value of this name.
    fn option(&self, config: &Config, p: &Parts<'_>) -> Option<&AuthOption> {
        let rows = || {
            self.catalogue
                .option
                .iter()
                .filter(|o| o.kind == p.kind && o.secret_name == p.part)
        };
        let account = config
            .runtime_account
            .iter()
            .find(|a| p.kind == OptionKind::Runtime && a.id == p.account);
        account
            .and_then(|a| {
                rows().find(|o| {
                    o.adapter == a.runtime.as_str() && a.auth.is_some_and(|m| m.as_str() == o.mode)
                })
            })
            .or_else(|| rows().next())
    }

    fn tests(&self) -> BTreeMap<String, Tested> {
        std::fs::read(self.root.join(TESTS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save_tests(&self, all: &BTreeMap<String, Tested>) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec(all)
            .map_err(|_| ApiError::server("The result of the test could not be kept."))?;
        write_private(&self.root.join(TESTS_FILE), &bytes).map_err(unkept)
    }

    fn credential(
        &self,
        config: &Config,
        name: &str,
        fingerprint: Option<String>,
        tests: &BTreeMap<String, Tested>,
    ) -> Credential {
        let p = parts(name);
        let option = p.as_ref().and_then(|p| self.option(config, p));
        let kind = match p.as_ref().map(|p| p.kind) {
            Some(OptionKind::Runtime) => "runtime",
            Some(OptionKind::Forge) => "forge",
            None => "other",
        };
        let label = match (option, &p) {
            (Some(o), Some(p)) => format!("{} for {}", o.field_label, p.account),
            _ => name.to_string(),
        };
        Credential {
            name: name.to_string(),
            kind,
            label,
            fingerprint,
            revoke_hint: option.map(|o| o.revoke_hint.clone()),
            last_tested: tests.get(name).cloned(),
        }
    }

    /// What is stored, and what the settings name and is missing.
    pub fn list(&self, config: &Config) -> Result<Vec<Credential>, ApiError> {
        let _held = self.locked();
        let host = self.host();
        let stored = SecretStore::at(&host, &self.root)
            .try_list()
            .map_err(|_| ApiError::server("The key store could not be read."))?;
        let tests = self.tests();
        let mut names: BTreeSet<String> = crate::settings::references(config)
            .into_iter()
            .filter_map(|(_, r)| r.strip_prefix("secret:").map(str::to_string))
            .collect();
        names.extend(stored.iter().map(|m| m.name.clone()));
        Ok(names
            .iter()
            .map(|name| {
                let fingerprint = stored
                    .iter()
                    .find(|m| &m.name == name)
                    .map(|m| m.fingerprint.clone());
                self.credential(config, name, fingerprint, &tests)
            })
            .collect())
    }

    pub fn one(&self, config: &Config, name: &str) -> Result<Credential, ApiError> {
        self.list(config)?
            .into_iter()
            .find(|c| c.name == name)
            .ok_or_else(no_such)
    }

    /// Stores a value. No message here says anything about the value.
    pub fn put(&self, config: &Config, name: &str, value: &[u8]) -> Result<(), ApiError> {
        let invalid = |why: &str| ApiError::invalid(&[(name.to_string(), why.to_string())]);
        let p = parts(name).ok_or_else(|| {
            ApiError::bad_request("The name of a key starts with runtime. or forge.")
        })?;
        let text = std::str::from_utf8(value).map_err(|_| invalid("That is not text."))?;
        if value.len() > VALUE_MAX || text.contains('\0') {
            return Err(invalid("That is too long to be a key."));
        }
        let value = SecretValue::new(text.to_string());
        if value.is_empty() {
            return Err(invalid("Nothing was given."));
        }
        let option = self.option(config, &p);
        let meta = SecretMeta {
            name: name.to_string(),
            kind: p.kind,
            account: p.account.to_string(),
            option: option.map(|o| o.id.clone()).unwrap_or_default(),
            fingerprint: value.fingerprint(),
            revoke_hint: option.map(|o| o.revoke_hint.clone()).unwrap_or_default(),
            expiry: option.map(|o| o.expiry.clone()).unwrap_or_default(),
        };
        let _held = self.locked();
        let host = self.host();
        SecretStore::at(&host, &self.root)
            .set(meta, &value)
            .map_err(unkept)?;
        // What was found about the old value says nothing about the new one.
        let mut tests = self.tests();
        if tests.remove(name).is_some() {
            self.save_tests(&tests)?;
        }
        Ok(())
    }

    pub fn remove(&self, name: &str) -> Result<(), ApiError> {
        if !valid_secret_name(name) {
            return Err(no_such());
        }
        let _held = self.locked();
        let host = self.host();
        let had = SecretStore::at(&host, &self.root)
            .remove(name)
            .map_err(unkept)?;
        if !had {
            return Err(no_such());
        }
        let mut tests = self.tests();
        if tests.remove(name).is_some() {
            self.save_tests(&tests)?;
        }
        Ok(())
    }

    /// Asks the provider whether a stored value works. `secrets` are removed from the words.
    pub fn test(
        &self,
        config: &Config,
        name: &str,
        secrets: &[String],
        at: Time,
    ) -> Result<Tested, ApiError> {
        if !self.stored()?.iter().any(|s| s == name) {
            return Err(no_such());
        }
        let p = parts(name).ok_or_else(no_such)?;
        let host = self.host();
        let value = SecretStore::at(&host, &self.root)
            .read(name)
            .map_err(|_| no_such())?;
        let outcome = match self.option(config, &p) {
            Some(option) => run_probe(&option.probe, &value),
            None => ProbeOutcome::Unproven {
                reason: "This version cannot test this kind of key.".to_string(),
            },
        };
        let (ok, message) = match &outcome {
            ProbeOutcome::Proven { .. } => (true, outcome.sentence()),
            ProbeOutcome::Unproven { reason } => (false, reason.clone()),
            ProbeOutcome::Rejected { .. } => (
                false,
                "The provider refused this key. Check that it was copied whole and has not expired."
                    .to_string(),
            ),
            ProbeOutcome::Unreachable { .. } => (
                false,
                "The provider could not be reached, so the key could not be tested.".to_string(),
            ),
        };
        let message = String::from_utf8_lossy(&redact(message.as_bytes(), secrets)).into_owned();
        let tested = Tested { at, ok, message };
        let _held = self.locked();
        let mut tests = self.tests();
        tests.insert(name.to_string(), tested.clone());
        self.save_tests(&tests)?;
        Ok(tested)
    }

    /// What the last test of each stored value found.
    pub(crate) fn last_tests(&self) -> BTreeMap<String, Tested> {
        self.tests()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_its_kind_and_account_or_is_refused() {
        let p = parts("forge.own.token").unwrap();
        assert_eq!((p.account, p.part), ("own", "token"));
        for bad in [
            "token",
            "runtime.main",
            "other.a.b",
            "runtime../x",
            "runtime.a.b/c",
        ] {
            assert!(parts(bad).is_none(), "{bad}");
        }
    }
}
