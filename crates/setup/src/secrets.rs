//! The instance's secret store: one owner-only file per value, and an index
//! that holds everything stable about a credential except the credential.
//! When it was set and what its last test found are history and live in the
//! record (`record.rs`), not here, so the index is the same every time.
//!
//! The promise is narrow. A secret does not leak through config, state, the
//! manifest, the report, logs or the wizard. It is not protected from someone
//! who can read this folder as you.

use crate::host::Host;
use crate::model::{
    OptionKind, SCHEMA, SecretRef, SecretValue, check_schema, first_schema, parse_file,
    valid_secret_name,
};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretMeta {
    pub name: String,
    pub kind: OptionKind,
    pub account: String,
    pub option: String,
    pub fingerprint: String,
    pub revoke_hint: String,
    pub expiry: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Index {
    #[serde(default = "first_schema")]
    schema: u32,
    secrets: Vec<SecretMeta>,
}

impl Default for Index {
    fn default() -> Self {
        Index {
            schema: SCHEMA,
            secrets: Vec::new(),
        }
    }
}

pub struct SecretStore<'a> {
    host: &'a Host,
    dir: PathBuf,
}

fn bad_name() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "not a valid secret name")
}

impl<'a> SecretStore<'a> {
    pub fn at(host: &'a Host, instance_dir: &Path) -> SecretStore<'a> {
        SecretStore {
            host,
            dir: instance_dir.join("secrets"),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn value_path(&self, name: &str) -> io::Result<PathBuf> {
        if valid_secret_name(name) && name != "index.json" {
            Ok(self.dir.join(name))
        } else {
            Err(bad_name())
        }
    }

    fn index(&self) -> Result<Index, String> {
        let text = match self.host.read_text(&self.index_path()) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Index::default()),
            Err(e) => return Err(format!("the secret index cannot be read: {e}")),
        };
        let index: Index = parse_file("The secret index", &text)?;
        check_schema("The secret index", index.schema)?;
        Ok(index)
    }

    /// Names and metadata. There is no call that lists values.
    pub fn list(&self) -> Vec<SecretMeta> {
        self.index().map(|index| index.secrets).unwrap_or_default()
    }

    /// The same, but says why the index could not be read.
    pub fn try_list(&self) -> Result<Vec<SecretMeta>, String> {
        self.index().map(|index| index.secrets)
    }

    fn save_index(&self, secrets: Vec<SecretMeta>) -> io::Result<()> {
        let index = Index {
            schema: SCHEMA,
            secrets,
        };
        let text = serde_json::to_string_pretty(&index)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        self.host
            .write_atomic(&self.index_path(), (text + "\n").as_bytes())
    }

    /// Returns false, and writes nothing, when the store already holds exactly
    /// this.
    pub fn set(&self, meta: SecretMeta, value: &SecretValue) -> io::Result<bool> {
        let path = self.value_path(&meta.name)?;
        if self.list().contains(&meta)
            && self
                .read(&meta.name)
                .is_ok_and(|held| held.expose() == value.expose())
        {
            return Ok(false);
        }
        self.host.make_dirs(&self.dir)?;
        // Every time something is written: an earlier run may have been
        // stopped between making the folder and restricting it.
        self.host.machine().restrict_to_owner(&self.dir)?;
        // The index first: a value on the machine that the index does not list
        // is one uninstall could not name for revocation, and an index that
        // cannot be read must stop everything before a value is written.
        let mut list = self.try_list().map_err(io::Error::other)?;
        list.retain(|m| m.name != meta.name);
        list.push(meta);
        list.sort_by(|a, b| a.name.cmp(&b.name));
        self.save_index(list)?;
        self.host.write_private(&path, value.expose().as_bytes())?;
        Ok(true)
    }

    /// For probes and, later, the kernel. Never for display.
    pub fn read(&self, name: &str) -> io::Result<SecretValue> {
        let path = self.value_path(name)?;
        Ok(SecretValue::new(self.host.read_text(&path)?))
    }

    /// Returns true if there was a secret by that name.
    pub fn remove(&self, name: &str) -> io::Result<bool> {
        let path = self.value_path(name)?;
        let mut list = self.try_list().map_err(io::Error::other)?;
        let before = list.len();
        list.retain(|m| m.name != name);
        let listed = list.len() != before;
        if listed {
            self.save_index(list)?;
        }
        match self.host.machine().remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(listed),
            Err(e) => Err(e),
        }
    }
}

/// Reads the value a reference points at. No error repeats a value.
pub(crate) fn resolve(
    host: &Host,
    reference: &SecretRef,
    store: &SecretStore<'_>,
) -> Result<SecretValue, String> {
    let value = match reference {
        SecretRef::Store(name) => store
            .read(name)
            .map_err(|_| format!("secret {name} is not in the store"))?,
        SecretRef::Env(name) => SecretValue::new(
            std::env::var(name).map_err(|_| format!("environment variable {name} is not set"))?,
        ),
        SecretRef::File(path) => SecretValue::new(
            host.read_text(path)
                .map_err(|e| format!("file {} cannot be read: {}", path.display(), e.kind()))?,
        ),
    };
    if value.is_empty() {
        Err(format!("{reference} is empty"))
    } else {
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProbeOutcome;

    fn meta(name: &str, value: &SecretValue) -> SecretMeta {
        SecretMeta {
            name: name.to_string(),
            kind: OptionKind::Runtime,
            account: "main".to_string(),
            option: "x.api_key".to_string(),
            fingerprint: value.fingerprint(),
            revoke_hint: "somewhere".to_string(),
            expiry: String::new(),
        }
    }

    #[test]
    fn the_index_never_holds_the_value_or_a_date() {
        let dir = std::env::temp_dir().join(format!("mandalia-secrets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host::sandbox(&dir);
        let store = SecretStore::at(&host, &dir);
        let value = SecretValue::new("sk-canary-0123456789".to_string());
        store
            .set(meta("runtime.main.api_key", &value), &value)
            .unwrap();

        let index = std::fs::read_to_string(store.index_path()).unwrap();
        assert!(!index.contains("sk-canary-0123456789"));
        assert!(!index.contains("_at"), "{index}");
        assert_eq!(
            store.read("runtime.main.api_key").unwrap().expose(),
            "sk-canary-0123456789"
        );
        assert_eq!(store.list().len(), 1);

        assert!(store.remove("runtime.main.api_key").unwrap());
        assert!(!store.remove("runtime.main.api_key").unwrap());
        assert!(store.list().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        let _ = ProbeOutcome::Unproven {
            reason: String::new(),
        };
    }

    #[test]
    fn a_name_cannot_leave_the_store() {
        let host = Host::sandbox(Path::new("nowhere"));
        let store = SecretStore::at(&host, Path::new("nowhere"));
        for name in ["../x", "a/b", "a\\b", "index.json", ""] {
            assert!(store.read(name).is_err(), "{name}");
        }
    }

    #[test]
    fn a_newer_index_is_refused_in_plain_words() {
        let dir = std::env::temp_dir().join(format!("mandalia-secrets-new-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("secrets")).unwrap();
        std::fs::write(
            dir.join("secrets").join("index.json"),
            r#"{"schema": 9, "secrets": []}"#,
        )
        .unwrap();
        let host = Host::sandbox(&dir);
        let store = SecretStore::at(&host, &dir);
        let error = store.try_list().unwrap_err();
        assert!(error.contains("newer version"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("mandalia-secrets-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host::sandbox(&dir);
        let store = SecretStore::at(&host, &dir);
        let value = SecretValue::new("v".to_string());
        store.set(meta("a.b", &value), &value).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(store.dir()), 0o700);
        assert_eq!(mode(&store.dir().join("a.b")), 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
