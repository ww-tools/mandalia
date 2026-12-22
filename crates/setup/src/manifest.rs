//! The install manifest: every host-side thing setup created, in order.
//! An entry is written before the change it describes, and uninstall reads
//! this file instead of guessing.

use crate::host::Host;
use crate::model::{SCHEMA, VERSION, check_schema, first_schema, parse_file};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    Folder {
        path: String,
    },
    File {
        path: String,
    },
    PathEntry {
        dir: String,
    },
    ResumeAtLogin {
        name: String,
    },
    /// The folder new projects go in. Removed at uninstall only when empty.
    ProjectsFolder {
        path: String,
    },
    /// An instance's folder: its config and its secret store.
    Instance {
        name: String,
        path: String,
    },
    /// A dependency setup installed. Listed at uninstall, not removed.
    Dependency {
        id: String,
        how: String,
    },
    /// The folder of a program an AI account needs. A download, not the person's data:
    /// uninstall removes it even when the instance is kept.
    Program {
        name: String,
        path: String,
    },
    /// An operating-system feature setup turned on. Listed, not turned off.
    OsFeature {
        id: String,
    },
}

impl Entry {
    pub(crate) fn describe(&self) -> String {
        match self {
            Entry::Folder { path } => format!("Folder {path}"),
            Entry::File { path } => format!("File {path}"),
            Entry::ProjectsFolder { path } => format!("Projects folder {path}"),
            Entry::PathEntry { dir } => format!("PATH entry {dir}"),
            Entry::ResumeAtLogin { name } => format!("One-time start at next sign-in ({name})"),
            Entry::Instance { name, path } => format!("Instance \"{name}\" in {path}"),
            Entry::Program { name, path } => format!("The downloaded program {name} in {path}"),
            Entry::Dependency { id, how } => format!("Dependency {id}, installed by {how}"),
            Entry::OsFeature { id } => format!("Operating-system feature {id}"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    #[serde(default = "first_schema")]
    pub schema: u32,
    /// The version that first installed. A Record: it says when, not what.
    pub version: String,
    pub entries: Vec<Entry>,
}

impl Default for Manifest {
    fn default() -> Self {
        Manifest {
            schema: SCHEMA,
            version: VERSION.to_string(),
            entries: Vec::new(),
        }
    }
}

impl Manifest {
    /// A missing file is an empty manifest: nothing has been installed. A file
    /// from a newer release is refused in plain words.
    pub fn load(host: &Host) -> Result<Manifest, String> {
        let path = host.manifest_path();
        let text = match host.read_text(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Manifest::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Manifest::from_text(&text)
    }

    pub fn from_text(text: &str) -> Result<Manifest, String> {
        let manifest: Manifest = parse_file("The install manifest", text)?;
        check_schema("The install manifest", manifest.schema)?;
        Ok(manifest)
    }

    pub(crate) fn to_text(&self) -> io::Result<String> {
        serde_json::to_string_pretty(self)
            .map(|text| text + "\n")
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    pub fn save(&self, host: &Host) -> io::Result<()> {
        host.write_atomic(&host.manifest_path(), self.to_text()?.as_bytes())
    }

    /// Adds an entry and saves, unless the entry is already there.
    pub fn record(&mut self, host: &Host, entry: Entry) -> io::Result<()> {
        if self.entries.contains(&entry) {
            return Ok(());
        }
        self.entries.push(entry);
        self.save(host)
    }

    pub fn forget(&mut self, host: &Host, entry: &Entry) -> io::Result<()> {
        let before = self.entries.len();
        self.entries.retain(|e| e != entry);
        if self.entries.len() == before {
            Ok(())
        } else {
            self.save(host)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_recorded_once_and_survives_a_reload() {
        let dir = std::env::temp_dir().join(format!("mandalia-manifest-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("programs").join("mandalia")).unwrap();
        let host = Host::sandbox(&dir);
        let entry = Entry::PathEntry {
            dir: "C:\\x".to_string(),
        };
        let mut manifest = Manifest::load(&host).unwrap();
        manifest.record(&host, entry.clone()).unwrap();
        manifest.record(&host, entry.clone()).unwrap();
        let again = Manifest::load(&host).unwrap();
        assert_eq!(again.entries, vec![entry.clone()]);
        manifest.forget(&host, &entry).unwrap();
        assert!(Manifest::load(&host).unwrap().entries.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
