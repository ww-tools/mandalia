//! Credentials in the interface: names, kinds and fingerprints go out, values only go in.
//! The values are kept by setup's secret store under the data root; what a test found is kept
//! beside it, without the value.

use crate::auth::write_private;
use crate::error::ApiError;
use crate::logs::redact;
use config::Config;
use domain::time::Time;
use providers::{AuthOption, Catalogue, Probe, RevokeHint};
use serde::{Deserialize, Serialize};
use setup::host::Host;
use setup::model::{OptionKind, ProbeOutcome, SecretValue, valid_secret_name};
use setup::probe::run_probe;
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
    pub revoke_hint: Option<RevokeHint>,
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

    /// What can be signed in to, and how.
    pub(crate) fn catalogue(&self) -> &Catalogue {
        &self.catalogue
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

    /// The option a name belongs to: the one the account signs in with, else the first
    /// that stores a value of this name.
    fn option(&self, config: &Config, p: &Parts<'_>) -> Option<&AuthOption> {
        let rows = || {
            self.catalogue
                .options()
                .filter(|o| o.kind == p.kind && o.secret_field().is_some_and(|f| f.name == p.part))
        };
        let account = config
            .runtime_account
            .iter()
            .find(|a| p.kind == OptionKind::Runtime && a.id == p.account);
        account
            .and_then(|a| {
                rows().find(|o| {
                    o.adapter == a.runtime.as_str()
                        && a.auth.is_some_and(|m| m.as_str() == o.mode.as_str())
                })
            })
            .or_else(|| rows().next())
    }

    /// The option a key of this name belongs to.
    pub(crate) fn option_of(&self, config: &Config, name: &str) -> Option<&AuthOption> {
        self.option(config, &parts(name)?)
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
            (Some(o), Some(p)) => {
                let field = o.secret_field().map_or("Key", |f| f.label.as_str());
                format!("{field} for {}", p.account)
            }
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

    /// The name and the value as they may be stored. No message says anything about the value.
    fn readable<'a>(name: &'a str, value: &[u8]) -> Result<(Parts<'a>, SecretValue), ApiError> {
        let p = parts(name).ok_or_else(|| {
            ApiError::bad_request("The name of a key starts with runtime. or forge.")
        })?;
        Ok((p, key_value(name, value)?))
    }

    /// Asks the provider about a value that is not stored yet. A refused one, one without
    /// access to a model and no connection are each an error of their own. `None`: there is
    /// no way to try it here.
    pub(crate) fn check(
        &self,
        config: &Config,
        name: &str,
        value: &[u8],
    ) -> Result<Option<Proven>, ApiError> {
        let (p, value) = Vault::readable(name, value)?;
        match self.option(config, &p) {
            Some(option) => try_value(option, &value),
            None => Ok(None),
        }
    }

    /// Stores a value.
    pub fn put(&self, config: &Config, name: &str, value: &[u8]) -> Result<(), ApiError> {
        let (p, value) = Vault::readable(name, value)?;
        let option = self.option(config, &p);
        let meta = SecretMeta {
            name: name.to_string(),
            kind: p.kind,
            account: p.account.to_string(),
            option: option.map(|o| o.id.clone()).unwrap_or_default(),
            fingerprint: value.fingerprint(),
            revoke_hint: option.map(|o| o.revoke_hint.sentence()).unwrap_or_default(),
            expiry: option
                .map(|o| o.expiry.sentence().to_string())
                .unwrap_or_default(),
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

    /// A stored value, for a test of it.
    pub(crate) fn read(&self, name: &str) -> Result<SecretValue, ApiError> {
        let host = self.host();
        SecretStore::at(&host, &self.root)
            .read(name)
            .map_err(|_| no_such())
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
            ProbeOutcome::NoAccess { .. } => (
                false,
                "The provider knows this key, and does not allow it to do what is needed."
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

/// A value that can be a key, or why it cannot, said against `shown`. It is refused here, so
/// that a slip of the clipboard goes to no provider and is not taken for a lost connection.
pub(crate) fn key_value(shown: &str, value: &[u8]) -> Result<SecretValue, ApiError> {
    let invalid = |why: &str| ApiError::invalid(&[(shown.to_string(), why.to_string())]);
    let text = std::str::from_utf8(value).map_err(|_| invalid("That is not text."))?;
    if value.len() > VALUE_MAX {
        return Err(invalid("That is too long to be a key."));
    }
    let value = SecretValue::new(text.to_string());
    if value.is_empty() {
        return Err(invalid("Nothing was given."));
    }
    if !value.expose().bytes().all(|b| b.is_ascii_graphic()) {
        return Err(invalid(
            "That has a space, a line break or an unusual character in it, so it is not a key. Copy the key again, only the key.",
        ));
    }
    Ok(value)
}

/// What a provider said of a credential it accepts.
pub(crate) struct Proven {
    pub identity: String,
    pub models: Vec<String>,
}

/// How a refusal to store ends. A test of a stored value leaves it off.
pub(crate) const NOT_STORED: &str = "Nothing was stored.";

/// The one test of a value that may be stored, and the three plain ways it fails.
pub(crate) fn try_value(
    option: &AuthOption,
    value: &SecretValue,
) -> Result<Option<Proven>, ApiError> {
    let no_access = || {
        let (code, lacks) = match option.kind {
            OptionKind::Runtime => ("no_model_access", "it may not use any model"),
            OptionKind::Forge => ("key_refused", "it is not allowed to do what is needed"),
        };
        ApiError::new(
            422,
            code,
            format!(
                "The provider knows this key, and {lacks}. Check what the key and its \
                 account are allowed to do. {NOT_STORED}"
            ),
        )
    };
    match run_probe(&option.probe, value) {
        ProbeOutcome::Proven {
            identity, reach, ..
        } => {
            let lists = matches!(&option.probe, Probe::Http { list_pointer, .. } if !list_pointer.is_empty());
            if option.kind == OptionKind::Runtime && lists && reach.is_empty() {
                return Err(no_access());
            }
            Ok(Some(Proven {
                identity,
                models: reach,
            }))
        }
        ProbeOutcome::Unproven { .. } => Ok(None),
        ProbeOutcome::Rejected { .. } => Err(ApiError::new(
            422,
            "key_refused",
            "The provider refused this key. Check that it was copied whole and has not \
             expired. Nothing was stored.",
        )),
        ProbeOutcome::NoAccess { .. } => Err(no_access()),
        ProbeOutcome::Unreachable { .. } => Err(ApiError::new(
            503,
            "no_connection",
            "The provider did not give a usable answer, so the key could not be tried. Check \
             the internet connection and try again in a little while. Nothing was stored.",
        )),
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
