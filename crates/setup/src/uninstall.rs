//! Uninstall: remove what the install manifest lists, in reverse order, and
//! nothing else. Data is kept unless the deployer names the instance.
//! Every removal goes through the host, so it can be tested and interrupted.

use crate::host::{Host, is_leftover};
use crate::manifest::{Entry, Manifest};
use crate::model::Log;
use crate::secrets::{SecretMeta, SecretStore};
use std::io;
use std::path::{Path, PathBuf};

/// Files setup keeps in the install folder beside the program.
const OWN_FILES: [&str; 3] = [crate::host::PATH_BACKUP, "record.json", "report.md"];

#[derive(Debug, Default)]
pub struct Plan {
    pub remove: Vec<String>,
    pub keep: Vec<String>,
    pub credentials: Vec<SecretMeta>,
}

#[derive(Debug, Default)]
pub struct Outcome {
    /// Removed a moment after this program exits, because it is running.
    pub deferred: Vec<String>,
    /// Still on the machine although the manifest says setup made it.
    pub leftovers: Vec<String>,
    pub kept: Vec<String>,
    pub credentials: Vec<SecretMeta>,
}

/// A copy of the manifest, made when uninstall starts and removed with the
/// state folder at the very end. The manifest goes before the folder it is in,
/// so a stop between the two must leave something to finish from.
const JOURNAL: &str = "uninstalling.json";

fn journal_path(host: &Host) -> PathBuf {
    host.state_dir().join(JOURNAL)
}

fn load(host: &Host) -> Result<Manifest, String> {
    let path = host.manifest_path();
    if host.is_file(&path) {
        return Manifest::load(host)
            .map_err(|e| format!("the install manifest cannot be read: {e}"));
    }
    match host.read_text(&journal_path(host)) {
        Ok(text) => Manifest::from_text(&text)
            .map_err(|e| format!("the uninstall journal cannot be read: {e}")),
        Err(_) => Err(format!(
            "mandalia is not installed here: {} does not exist.",
            path.display()
        )),
    }
}

/// Makes the copy the first time uninstall runs; a second run keeps the first.
fn write_journal(host: &Host, manifest: &Manifest) -> Result<(), String> {
    let path = journal_path(host);
    if host.is_file(&path) {
        return Ok(());
    }
    let text = manifest.to_text().map_err(|e| e.to_string())?;
    host.make_dirs(&host.state_dir())
        .and_then(|()| host.write_atomic(&path, text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// What is left when a stop came after the manifest and the journal were
/// gone: setup's empty data folder and the empty folder named for the app.
/// Returns whether anything was removed.
fn finish_empty_folders(host: &Host) -> bool {
    let machine = host.machine();
    let mut removed = false;
    // Setup made the data folder for its own progress. It goes once nothing
    // else is in it: an instance that was kept keeps it in place.
    if host.is_dir(&host.data_dir) && !host.has_contents(&host.data_dir) {
        removed |= gone(machine.remove_dir(&host.data_dir)).is_ok();
    }
    // On Linux the install and data folders share a parent named for the app.
    // It is setup's by its name, and goes once nothing is left in it.
    for own in [&host.install_dir, &host.data_dir] {
        let Some(parent) = own.parent() else { continue };
        let named = parent
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(crate::folders::APP_FOLDER));
        if named && host.is_dir(parent) && !host.has_contents(parent) {
            removed |= gone(machine.remove_dir(parent)).is_ok();
        }
    }
    removed
}

fn deletes(instance: &str, delete_data: Option<&str>) -> bool {
    delete_data == Some(instance)
}

/// The programs folder of an instance that is kept, when the instance is one setup made: it
/// may hold programs the engine installed, which the manifest does not list.
fn downloads(host: &Host, instance: &str) -> Option<PathBuf> {
    let dir = host.instance_dir(instance);
    let folder = dir.join(providers::PROGRAMS_FOLDER);
    (host.is_file(&dir.join("instance.json")) && host.is_dir(&folder)).then_some(folder)
}

fn credentials(host: &Host, manifest: &Manifest) -> Vec<SecretMeta> {
    manifest
        .entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Instance { name, .. } => {
                Some(SecretStore::at(host, &host.instance_dir(name)).list())
            }
            Entry::Folder { .. }
            | Entry::File { .. }
            | Entry::ProjectsFolder { .. }
            | Entry::PathEntry { .. }
            | Entry::ResumeAtLogin { .. }
            | Entry::Dependency { .. }
            | Entry::OsFeature { .. }
            | Entry::Program { .. } => None,
        })
        .flatten()
        .collect()
}

/// What uninstall would remove and keep. Changes nothing.
pub fn plan(host: &Host, delete_data: Option<&str>) -> Result<Plan, String> {
    let manifest = load(host)?;
    let mut plan = Plan {
        credentials: credentials(host, &manifest),
        ..Plan::default()
    };
    let kept: Vec<PathBuf> = manifest
        .entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Instance { name, .. } if !deletes(name, delete_data) => {
                Some(host.instance_dir(name))
            }
            Entry::ProjectsFolder { path } if host.has_contents(Path::new(path)) => {
                Some(PathBuf::from(path))
            }
            Entry::Instance { .. }
            | Entry::Folder { .. }
            | Entry::File { .. }
            | Entry::ProjectsFolder { .. }
            | Entry::PathEntry { .. }
            | Entry::ResumeAtLogin { .. }
            | Entry::Dependency { .. }
            | Entry::OsFeature { .. }
            | Entry::Program { .. } => None,
        })
        .collect();
    for entry in manifest.entries.iter().rev() {
        let text = entry.describe();
        match entry {
            // A folder that holds kept data stays with it.
            Entry::Folder { path } if kept.iter().any(|dir| dir.starts_with(path)) => {}
            Entry::Instance { name, .. } if !deletes(name, delete_data) => {
                if let Some(folder) = downloads(host, name) {
                    plan.remove
                        .push(format!("The downloaded programs in {}", folder.display()));
                }
                plan.keep.push(format!(
                    "{text}: its configuration and stored credentials. To delete it too, add --delete-data {name}"
                ));
            }
            Entry::Dependency { .. } | Entry::OsFeature { .. } => plan
                .keep
                .push(format!("{text}: other software may rely on it by now")),
            Entry::ProjectsFolder { path } if host.has_contents(Path::new(path)) => {
                plan.keep.push(format!("{text}: your projects are in it"))
            }
            Entry::ProjectsFolder { .. } => plan.remove.push(format!("{text}, which is empty")),
            Entry::Instance { .. }
            | Entry::Folder { .. }
            | Entry::File { .. }
            | Entry::PathEntry { .. }
            | Entry::ResumeAtLogin { .. }
            | Entry::Program { .. } => plan.remove.push(text),
        }
    }
    plan.remove.push(
        "Setup's own files: the manifest, the record, saved progress and the report".to_string(),
    );
    Ok(plan)
}

fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        Ok(()) | Err(_) => Ok(()),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        (Ok(_), Err(_)) | (Err(_), Ok(_)) | (Err(_), Err(_)) => false,
    }
}

/// Removes one instance's data root, but only if it is the one setup made.
fn remove_instance(
    host: &Host,
    name: &str,
    text: &str,
    outcome: &mut Outcome,
) -> Result<(), String> {
    let dir = host.instance_dir(name);
    // The marker is written first inside it, so a folder with no marker and
    // nothing else in it is one that setup made and was stopped in.
    if !host.is_file(&dir.join("instance.json")) && host.has_contents(&dir) {
        // Never delete a folder that does not look like ours.
        if host.exists(&dir) {
            outcome.leftovers.push(format!(
                "{text}: not deleted, because it does not look like a mandalia instance folder"
            ));
        }
        return Ok(());
    }
    // A stop part-way must leave a folder that is still known as ours, so the
    // marker goes last: everything else first, then the folder with it.
    let machine = host.machine();
    if let Ok(items) = machine.list(&dir) {
        for item in items
            .into_iter()
            .filter(|item| item.name != "instance.json")
        {
            let path = dir.join(&item.name);
            let removed = if item.dir {
                machine.remove_tree(&path)
            } else {
                machine.remove_file(&path)
            };
            gone(removed).map_err(|e| e.to_string())?;
        }
    }
    gone(machine.remove_tree(&dir)).map_err(|e| e.to_string())
}

/// Removes everything in the state folder.
fn remove_state(host: &Host, outcome: &mut Outcome) {
    if let Err(e) = gone(host.machine().remove_tree(&host.state_dir())) {
        outcome
            .leftovers
            .push(format!("{}: {e}", host.state_dir().display()));
    }
}

/// What the walk over the manifest leaves for the steps after it.
struct Walked {
    folders: Vec<PathBuf>,
    kept_data: Vec<PathBuf>,
    deferred_exe: Option<PathBuf>,
}

/// Handles each entry, newest first.
fn walk_entries(
    host: &Host,
    entries: &[Entry],
    delete_data: Option<&str>,
    log: &Log,
    outcome: &mut Outcome,
) -> Walked {
    let machine = host.machine();
    let running = machine.running_program();
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut kept_data: Vec<PathBuf> = Vec::new();
    let mut deferred_exe: Option<PathBuf> = None;

    for entry in entries.iter().rev() {
        let text = entry.describe();
        let result: Result<(), String> = match entry {
            Entry::ResumeAtLogin { .. } => host.resume_clear().map_err(|e| e.to_string()),
            Entry::PathEntry { dir } => host
                .path_remove(Path::new(dir))
                .map(|_| ())
                .map_err(|e| e.to_string()),
            Entry::Instance { name, .. } => {
                if deletes(name, delete_data) {
                    remove_instance(host, name, &text, outcome)
                } else {
                    let dir = host.instance_dir(name);
                    let removed = downloads(host, name)
                        .map_or(Ok(()), |folder| gone(machine.remove_tree(&folder)));
                    if host.is_dir(&dir) {
                        outcome.kept.push(text.clone());
                        kept_data.push(dir);
                    }
                    removed.map_err(|e| e.to_string())
                }
            }
            Entry::File { path } => {
                let file = PathBuf::from(path);
                if running.as_deref().is_some_and(|exe| same_file(exe, &file)) {
                    deferred_exe = Some(file);
                    Ok(())
                } else {
                    gone(machine.remove_file(&file)).map_err(|e| e.to_string())
                }
            }
            Entry::Program { path, .. } => {
                gone(machine.remove_tree(Path::new(path))).map_err(|e| e.to_string())
            }
            Entry::Folder { path } => {
                folders.push(PathBuf::from(path));
                Ok(())
            }
            Entry::ProjectsFolder { path } => {
                let dir = PathBuf::from(path);
                if host.has_contents(&dir) {
                    // The person's projects are never removed.
                    outcome
                        .kept
                        .push(format!("{text}: your projects are in it"));
                    kept_data.push(dir);
                    Ok(())
                } else {
                    gone(machine.remove_dir(&dir)).map_err(|e| e.to_string())
                }
            }
            Entry::Dependency { .. } | Entry::OsFeature { .. } => {
                outcome.kept.push(text.clone());
                Ok(())
            }
        };
        match result {
            Ok(()) => log.line(format!("Handled: {text}")),
            Err(e) => outcome.leftovers.push(format!("{text}: {e}")),
        }
    }

    Walked {
        folders,
        kept_data,
        deferred_exe,
    }
}

/// Removes the install. Each instance's data is kept unless `delete_data`
/// names it.
pub fn run(host: &Host, delete_data: Option<&str>, log: &Log) -> Result<Outcome, String> {
    let manifest = match load(host) {
        Ok(manifest) => manifest,
        // Stopped after everything was gone but an empty folder or two.
        Err(e) => {
            if !host.exists(&host.state_dir()) && finish_empty_folders(host) {
                return Ok(Outcome::default());
            }
            return Err(e);
        }
    };
    write_journal(host, &manifest)?;
    let mut outcome = Outcome {
        credentials: credentials(host, &manifest),
        ..Outcome::default()
    };
    let machine = host.machine();
    // Folders made just before the manifest could list them are in the saved
    // progress, which is still here. They are listed after what the manifest
    // holds, so they are removed first, as the innermost.
    let mut entries = manifest.entries.clone();
    if let Ok(Some(state)) = crate::model::State::load(host) {
        for folder in state.folders_to_record {
            let entry = Entry::Folder { path: folder };
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
    }
    let Walked {
        folders,
        kept_data,
        deferred_exe,
    } = walk_entries(host, &entries, delete_data, log, &mut outcome);
    for name in OWN_FILES {
        let _ = gone(machine.remove_file(&host.install_dir.join(name)));
    }
    if let Ok(items) = machine.list(&host.install_dir) {
        for item in items.into_iter().filter(|item| is_leftover(&item.name)) {
            let _ = gone(machine.remove_file(&host.install_dir.join(item.name)));
        }
    }
    // The window's web view keeps its own files here; nothing else writes to it.
    if let Err(e) = gone(machine.remove_tree(&host.webview_dir())) {
        outcome
            .leftovers
            .push(format!("{}: {e}", host.webview_dir().display()));
    }
    if let Err(e) = gone(machine.remove_file(&host.manifest_path())) {
        outcome
            .leftovers
            .push(format!("{}: {e}", host.manifest_path().display()));
    }

    // Entries are walked newest first, so the folders come innermost first.
    // remove_dir only removes an empty folder, so nothing of anyone else's goes.
    let mut waiting: Vec<PathBuf> = Vec::new();
    for folder in &folders {
        let holds_kept_data = kept_data.iter().any(|kept| kept.starts_with(folder));
        let holds_running_exe = deferred_exe
            .as_deref()
            .is_some_and(|exe| exe.starts_with(folder));
        if holds_kept_data || !host.exists(folder) {
            continue;
        }
        if holds_running_exe {
            waiting.push(folder.clone());
        } else if let Err(e) = machine.remove_dir(folder) {
            outcome
                .leftovers
                .push(format!("Folder {}: {e}", folder.display()));
        }
    }

    // Setup's own state goes after the folders, and with it the journal.
    remove_state(host, &mut outcome);
    finish_empty_folders(host);
    if let Some(exe) = deferred_exe {
        match machine.remove_after_exit(&exe, &waiting) {
            Ok(()) => {
                outcome.deferred.push(exe.display().to_string());
                outcome
                    .deferred
                    .extend(waiting.iter().map(|f| f.display().to_string()));
            }
            Err(e) => outcome.leftovers.push(format!(
                "{}: could not be scheduled for removal ({e}). Delete it yourself.",
                exe.display()
            )),
        }
    }
    Ok(outcome)
}
