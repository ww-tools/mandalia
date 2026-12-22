//! The one door to the machine. Every change setup can make to a computer goes
//! through the `Machine` trait below: files and folders, the PATH and the
//! registry values, the resume entry, the container engine's objects, elevation,
//! downloads and starting a program. `RealMachine` (in `real.rs`) does them;
//! `FakeMachine` (in `fake.rs`) keeps them in memory, records every one in order
//! and can fail at effect number N as if the program had been killed just before.
//!
//! A machine's methods are of two kinds. A read looks and changes nothing. An
//! effect changes the machine, and a fake counts it. Whole-file writes, the PATH
//! edit and the rest are built here, once, out of those few effects, so that
//! there is one way to write a file and a fake can stop in the middle of it.

use crate::checks::Network;
use crate::deps::{EngineRow, Facts};
use crate::model::Log;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use crate::real::{RealMachine, open_in_browser};

pub const BINARY_NAME: &str = if cfg!(windows) {
    "mandalia.exe"
} else {
    "mandalia"
};
/// The window program, installed beside the command line.
pub const APP_NAME: &str = if cfg!(windows) {
    "mandalia-app.exe"
} else {
    "mandalia-app"
};
/// What the window program needs beside it.
pub(crate) const COMPANIONS: &[&str] = if cfg!(windows) {
    &[APP_NAME, "WebView2Loader.dll"]
} else {
    &[APP_NAME]
};
pub const RESUME_NAME: &str = "mandalia-setup-resume";
pub(crate) const PATH_BACKUP: &str = "path-before-setup.txt";
/// In the data folder: where the application is, when that is not the default.
pub(crate) const LOCATION_FILE: &str = "install-location.txt";
/// Exit code Windows gives when the person declines the administrator prompt.
pub(crate) const DECLINED: i32 = 1223;
/// Part of the name of a file that is being written and is not yet the file.
pub const TEMP_MARK: &str = ".mandalia-tmp-";
/// The folder inside the data folder where setup keeps its progress and lock.
pub(crate) const STATE_FOLDER: &str = "setup";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum System {
    Windows,
    Macos,
    Linux,
}

impl System {
    pub fn current() -> System {
        if cfg!(windows) {
            System::Windows
        } else if cfg!(target_os = "macos") {
            System::Macos
        } else {
            System::Linux
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            System::Windows => "windows",
            System::Macos => "macos",
            System::Linux => "linux",
        }
    }
}

/// Who and where the machine says it is. None of it may reach the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub user: String,
    pub home: PathBuf,
    /// The folder programs keep per-user data in (Windows: Local AppData).
    pub local_data: PathBuf,
    pub locale: String,
    /// Empty when the machine does not say.
    pub time_zone: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirItem {
    pub name: String,
    pub dir: bool,
    pub hidden: bool,
}

/// How the PATH value is stored, so it is written back the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    Plain,
    Expandable,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SysInfo {
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub build: u32,
    pub memory_mb: Option<u64>,
    pub free_disk_mb: Option<u64>,
    pub hypervisor: Option<bool>,
    pub firmware_virtualisation: Option<bool>,
}

/// Held for the whole setup run. Dropping it lets another setup start.
pub type Lock = Box<dyn Send>;

/// The message of the error a fake gives once it has been "killed".
pub(crate) const KILLED: &str = "the program was stopped here (test)";

/// Everything setup does to a machine. Methods marked (effect) change it.
pub trait Machine: Send + Sync + fmt::Debug {
    // ------------------------------------------------------------ what the machine says
    fn system(&self) -> System;
    fn identity(&self) -> Identity;
    /// Seconds since 1970.
    fn now(&self) -> u64;
    /// A token no earlier call returned, for temporary names.
    fn unique(&self) -> String;
    fn sysinfo(&self, near: &Path) -> SysInfo;
    fn path_dirs(&self) -> Vec<PathBuf>;
    fn port_free(&self, listen: &str) -> bool;
    fn next_free_port(&self, listen: &str) -> Option<u16>;
    fn reach(&self, url: &str) -> Network;
    /// The program being run and its companions, as the package holds them.
    fn package_file(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
    /// The program that is running, which a system will not let be deleted.
    fn running_program(&self) -> Option<PathBuf>;
    fn temp_dir(&self) -> PathBuf;
    /// Where an instance's data root is. A real machine keeps it in a folder
    /// (`default`); a fake keeps it in a volume of the engine.
    fn data_root(&self, instance: &str, default: &Path) -> PathBuf;

    // ------------------------------------------------------------ files
    fn stat(&self, path: &Path) -> Option<Stat>;
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn list(&self, dir: &Path) -> io::Result<Vec<DirItem>>;
    /// Takes the lock named by `path`, or says another holder has it.
    fn lock(&self, path: &Path) -> Result<Lock, String>;

    /// (effect) Makes one folder. Its parent must exist.
    fn make_dir(&self, path: &Path) -> io::Result<()>;
    /// (effect) Writes a file that is not yet there under that name.
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// (effect) Makes a written file durable.
    fn sync_file(&self, path: &Path) -> io::Result<()>;
    /// (effect) Renames over the target, replacing it.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// (effect) Makes a folder's entries durable.
    fn sync_dir(&self, dir: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// (effect) Removes an empty folder.
    fn remove_dir(&self, path: &Path) -> io::Result<()>;
    /// (effect) Removes a folder and everything in it.
    fn remove_tree(&self, path: &Path) -> io::Result<()>;
    /// (effect) Makes a file or folder readable by its owner only.
    fn restrict_to_owner(&self, path: &Path) -> io::Result<()>;
    /// (effect) Removes the running program and the folders after it ends.
    fn remove_after_exit(&self, exe: &Path, folders: &[PathBuf]) -> io::Result<()>;

    // ------------------------------------------------------------ PATH and sign-in entries
    fn path_read(&self) -> io::Result<(String, PathKind)>;
    /// (effect)
    fn path_write(&self, value: &str, kind: PathKind) -> io::Result<()>;
    /// (effect) Registers the one command to run at the next sign-in.
    fn resume_set(&self, command: &str) -> io::Result<()>;
    /// (effect)
    fn resume_clear(&self) -> io::Result<()>;
    /// True while the command is registered and no sign-in has run it.
    fn resume_waiting(&self) -> bool;

    // ------------------------------------------------------------ the container engine
    fn engine_facts(&self, row: &EngineRow) -> Facts;
    /// (effect) Starts the engine and waits for it to answer.
    fn engine_start(&self, row: &EngineRow, wait_seconds: u64, log: &Log) -> Result<(), String>;
    /// (effect) Does what the kernel will do with the image given by id: starts
    /// a container, mounts a volume, reaches the network. Never pulls.
    fn engine_prove(
        &self,
        row: &EngineRow,
        client: &str,
        image_id: &str,
        log: &Log,
    ) -> Result<(), String>;

    // ------------------------------------------------------------ installing dependencies
    /// (effect) Runs the package manager. Returns its exit code.
    fn package_install(&self, command: &[String], log: &Log) -> Result<i32, String>;
    /// (effect) Runs one program with administrator rights.
    fn elevated(&self, program: &str, args: &[String], log: &Log) -> Result<i32, String>;
    /// (effect) Downloads a file from `url` to `to`.
    fn fetch(&self, url: &str, to: &Path, log: &Log) -> Result<(), String>;
    /// Checks a file's publisher signature. Returns the signer's name.
    fn verify_signer(&self, file: &Path, expected: &str) -> Result<String, String>;
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// ---------------------------------------------------------------- the host: a machine and where things go

#[derive(Clone, Debug)]
pub struct Host {
    /// Where the application is, or will be put.
    pub install_dir: PathBuf,
    /// Where it goes when the person chooses nothing.
    pub default_install: PathBuf,
    pub data_dir: PathBuf,
    /// Where new projects go when the person chooses nothing.
    pub default_projects: PathBuf,
    /// The test root, when there is one.
    pub root: Option<PathBuf>,
    /// True for a test root: nothing outside that root is changed.
    pub sandbox: bool,
    machine: Arc<dyn Machine>,
}

/// The default folders of one system for one person. Pure.
pub struct Layout {
    pub install: PathBuf,
    pub data: PathBuf,
    pub projects: PathBuf,
}

impl Layout {
    pub fn of(system: System, who: &Identity) -> Layout {
        let projects = who.home.join("mandalia");
        match system {
            System::Windows => Layout {
                install: who.local_data.join("Programs").join("mandalia"),
                data: who.local_data.join("mandalia"),
                projects,
            },
            System::Macos => Layout {
                install: who.home.join("Applications").join("mandalia"),
                data: who
                    .home
                    .join("Library")
                    .join("Application Support")
                    .join("mandalia"),
                projects,
            },
            System::Linux => {
                let base = who.home.join(".local").join("share").join("mandalia");
                Layout {
                    install: base.join("bin"),
                    data: base.join("data"),
                    projects,
                }
            }
        }
    }
}

impl Host {
    /// A host on any machine, with the folders that machine's system uses.
    pub fn on(machine: Arc<dyn Machine>) -> Host {
        let layout = Layout::of(machine.system(), &machine.identity());
        Host {
            install_dir: layout.install.clone(),
            default_install: layout.install,
            data_dir: layout.data,
            default_projects: layout.projects,
            root: None,
            sandbox: false,
            machine,
        }
    }

    pub fn real() -> Result<Host, String> {
        Ok(Host::on(Arc::new(RealMachine::system()?)))
    }

    /// The real machine, or a test root when one is named.
    pub fn for_root(root: Option<String>) -> Result<Host, String> {
        let Some(root) = root else {
            return Host::real().map(Host::located);
        };
        let root = crate::real::prepare_root(&PathBuf::from(root))?;
        Ok(Host::sandbox(&root).located())
    }

    /// A test root on the real file system: every effect lands inside `root`.
    pub fn sandbox(root: &Path) -> Host {
        Host {
            install_dir: root.join("programs").join("mandalia"),
            default_install: root.join("programs").join("mandalia"),
            data_dir: root.join("data"),
            default_projects: root.join("projects"),
            root: Some(root.to_path_buf()),
            sandbox: true,
            machine: Arc::new(RealMachine::sandbox(root)),
        }
    }

    pub fn machine(&self) -> &dyn Machine {
        self.machine.as_ref()
    }

    /// This host, looking where an earlier setup put the application: the
    /// folder its note names, or the folder the running program is in.
    pub fn located(mut self) -> Host {
        let noted = self
            .read_text(&self.location_file())
            .ok()
            .map(|text| PathBuf::from(text.trim()));
        let beside = self
            .machine
            .running_program()
            .filter(|_| !self.sandbox)
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        let found = [noted, beside]
            .into_iter()
            .flatten()
            .find(|dir| dir.is_absolute() && self.is_file(&dir.join("manifest.json")));
        if let Some(dir) = found {
            self.install_dir = dir;
        }
        self
    }

    /// True once setup has installed the application.
    pub(crate) fn installed(&self) -> bool {
        self.is_file(&self.manifest_path())
    }

    // ------------------------------------------------------------ where things are

    pub(crate) fn location_file(&self) -> PathBuf {
        self.data_dir.join(LOCATION_FILE)
    }

    pub fn binary_path(&self) -> PathBuf {
        self.install_dir.join(BINARY_NAME)
    }

    /// Where the window keeps its web view's own files.
    pub fn webview_dir(&self) -> PathBuf {
        self.install_dir.join("webview")
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.install_dir.join("manifest.json")
    }

    pub fn record_path(&self) -> PathBuf {
        self.install_dir.join("record.json")
    }

    pub fn report_path(&self) -> PathBuf {
        self.install_dir.join("report.md")
    }

    /// Setup's progress and lock live here, never in the application folder.
    pub fn state_dir(&self) -> PathBuf {
        self.data_dir.join(STATE_FOLDER)
    }

    pub fn state_path(&self) -> PathBuf {
        self.state_dir().join("progress.json")
    }

    pub(crate) fn lock_path(&self) -> PathBuf {
        self.state_dir().join("setup.lock")
    }

    pub(crate) fn instances_dir(&self) -> PathBuf {
        self.data_dir.join("instances")
    }

    /// The instance's data root: the config, the personal file and the secrets.
    pub fn instance_dir(&self, name: &str) -> PathBuf {
        self.machine
            .data_root(name, &self.instances_dir().join(name))
    }

    // ------------------------------------------------------------ reading

    pub fn is_file(&self, path: &Path) -> bool {
        self.machine.stat(path).is_some_and(|s| !s.dir)
    }

    pub fn is_dir(&self, path: &Path) -> bool {
        self.machine.stat(path).is_some_and(|s| s.dir)
    }

    pub fn exists(&self, path: &Path) -> bool {
        self.machine.stat(path).is_some()
    }

    pub(crate) fn read_text(&self, path: &Path) -> io::Result<String> {
        String::from_utf8(self.machine.read(path)?)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not text"))
    }

    /// A folder with nothing in it. A file that is only a half-written copy
    /// of another does not count.
    pub fn is_empty_dir(&self, dir: &Path) -> bool {
        self.machine
            .list(dir)
            .is_ok_and(|items| items.iter().all(|item| is_leftover(&item.name)))
    }

    /// A folder with anything real in it.
    pub fn has_contents(&self, dir: &Path) -> bool {
        self.machine
            .list(dir)
            .is_ok_and(|items| items.iter().any(|item| !is_leftover(&item.name)))
    }

    // ------------------------------------------------------------ writing

    /// Writes a whole file or none of it, and survives a power cut: a
    /// temporary file with a unique name, flushed, renamed over the target,
    /// and the folder flushed.
    pub fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.write_whole(path, bytes, false)
    }

    /// The same for a file only its owner may read: it is restricted before it
    /// takes its name, so there is no moment when it is there and open.
    pub(crate) fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.write_whole(path, bytes, true)
    }

    fn write_whole(&self, path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let temp = path.with_file_name(format!("{name}{TEMP_MARK}{}", self.machine.unique()));
        let result = self
            .machine
            .write_new(&temp, bytes)
            .and_then(|()| match private {
                true => self.machine.restrict_to_owner(&temp),
                false => Ok(()),
            })
            .and_then(|()| self.machine.sync_file(&temp))
            .and_then(|()| self.machine.rename(&temp, path));
        if let Err(e) = result {
            let _ = self.machine.remove_file(&temp);
            return Err(e);
        }
        match path.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(dir) => self.machine.sync_dir(dir),
            None => Ok(()),
        }
    }

    /// Writes only if the file is not already these bytes. Returns true if written.
    pub(crate) fn write_if_different(&self, path: &Path, bytes: &[u8]) -> io::Result<bool> {
        if self
            .machine
            .read(path)
            .is_ok_and(|current| current == bytes)
        {
            return Ok(false);
        }
        self.write_atomic(path, bytes).map(|()| true)
    }

    /// Folders at or above `dir` that do not exist yet, outermost first.
    pub(crate) fn missing_folders(&self, dir: &Path) -> Vec<PathBuf> {
        let mut missing: Vec<PathBuf> = dir
            .ancestors()
            .take_while(|p| !p.as_os_str().is_empty() && !self.exists(p))
            .map(Path::to_path_buf)
            .collect();
        missing.reverse();
        missing
    }

    /// Makes a folder and its missing parents.
    pub fn make_dirs(&self, dir: &Path) -> io::Result<()> {
        for folder in self.missing_folders(dir) {
            self.machine.make_dir(&folder)?;
        }
        Ok(())
    }

    /// Removes things that were being written when an earlier run stopped.
    pub fn remove_leftovers(&self, dirs: &[PathBuf]) {
        for dir in dirs {
            let Ok(items) = self.machine.list(dir) else {
                continue;
            };
            for item in items.iter().filter(|i| !i.dir && is_leftover(&i.name)) {
                let _ = self.machine.remove_file(&dir.join(&item.name));
            }
        }
    }

    /// Takes the setup lock. Held until dropped.
    pub fn lock_setup(&self) -> Result<Lock, String> {
        self.machine.lock(&self.lock_path())
    }

    // ------------------------------------------------------------ PATH and sign-in

    fn path_entries(&self) -> io::Result<(String, PathKind)> {
        self.machine.path_read()
    }

    pub fn path_contains(&self, dir: &Path) -> io::Result<bool> {
        let dir = dir.to_string_lossy();
        Ok(self
            .path_entries()?
            .0
            .split(';')
            .any(|entry| same_dir(entry, &dir)))
    }

    /// How many entries the PATH setup edits holds now, and their total length.
    pub(crate) fn path_size(&self) -> io::Result<(usize, usize)> {
        let value = self.path_entries()?.0;
        let entries = value.split(';').filter(|entry| !entry.is_empty()).count();
        Ok((entries, value.chars().count()))
    }

    /// Returns true if the PATH was changed.
    pub(crate) fn path_add(&self, dir: &Path) -> io::Result<bool> {
        let (value, kind) = self.path_entries()?;
        let Some(new_value) = path_value_add(&value, &dir.to_string_lossy(), ';') else {
            return Ok(false);
        };
        self.keep_old_path(&value)?;
        self.change_path(&value, &new_value, kind).map(|()| true)
    }

    /// Returns true if the PATH was changed.
    pub fn path_remove(&self, dir: &Path) -> io::Result<bool> {
        let (value, kind) = self.path_entries()?;
        match path_value_remove(&value, &dir.to_string_lossy(), ';') {
            Some(new_value) => self.change_path(&value, &new_value, kind).map(|()| true),
            None => Ok(false),
        }
    }

    /// Writes the PATH, reads it back, and restores the old value if what
    /// came back is not what was written.
    fn change_path(&self, old: &str, new: &str, kind: PathKind) -> io::Result<()> {
        self.machine.path_write(new, kind)?;
        if self.path_entries()?.0 == new {
            return Ok(());
        }
        let _ = self.machine.path_write(old, kind);
        Err(io::Error::other(
            "your PATH did not read back as written, so the old value was put back",
        ))
    }

    /// Saves your PATH as it was before setup first changed it, so it can
    /// be put back by hand if anything ever goes wrong.
    fn keep_old_path(&self, value: &str) -> io::Result<()> {
        let file = self.install_dir.join(PATH_BACKUP);
        if self.is_file(&file) || !self.is_dir(&self.install_dir) {
            return Ok(());
        }
        self.write_atomic(&file, value.as_bytes())
    }

    pub(crate) fn resume_register(&self) -> io::Result<()> {
        let command = format!("\"{}\" setup --resume", self.binary_path().display());
        self.machine.resume_set(&command)
    }

    pub fn resume_clear(&self) -> io::Result<()> {
        self.machine.resume_clear()
    }

    pub(crate) fn resume_waiting(&self) -> bool {
        self.machine.resume_waiting()
    }
}

/// Why setup could not start, when its lock file could not be made.
pub(crate) fn not_locked(path: &Path, error: &io::Error) -> String {
    format!(
        "{}: {error}. Check that this folder can be written to and that the disk has room, then run setup again.",
        path.display()
    )
}

/// True for the name of a file a write was making when it was stopped.
pub fn is_leftover(name: &str) -> bool {
    name.contains(TEMP_MARK)
}

/// The command line to install: the running program, or, when the window
/// program is what is running, the command line beside it.
pub(crate) fn cli_beside(running: &Path) -> PathBuf {
    let is_window = running
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(APP_NAME));
    if is_window {
        running.with_file_name(BINARY_NAME)
    } else {
        running.to_path_buf()
    }
}

/// The nearest folder at or above `path` that exists.
pub(crate) fn existing_ancestor(host: &Host, path: &Path) -> PathBuf {
    path.ancestors()
        .find(|p| host.is_dir(p))
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

// ---------------------------------------------------------------- PATH text

fn normal_dir(dir: &str) -> String {
    dir.trim()
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_lowercase()
}

/// Two PATH entries name the same folder, ignoring case and a trailing slash.
pub(crate) fn same_dir(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && normal_dir(a) == normal_dir(b)
}

/// The PATH value with `dir` appended, or None if it is already there.
/// Other entries are left exactly as they were.
pub(crate) fn path_value_add(value: &str, dir: &str, sep: char) -> Option<String> {
    if value.split(sep).any(|entry| same_dir(entry, dir)) {
        return None;
    }
    if value.is_empty() {
        Some(dir.to_string())
    } else if value.ends_with(sep) {
        Some(format!("{value}{dir}"))
    } else {
        Some(format!("{value}{sep}{dir}"))
    }
}

/// The PATH value without `dir`, or None if it was not there.
pub(crate) fn path_value_remove(value: &str, dir: &str, sep: char) -> Option<String> {
    let entries: Vec<&str> = value.split(sep).collect();
    let kept: Vec<&str> = entries
        .iter()
        .copied()
        .filter(|entry| !same_dir(entry, dir))
        .collect();
    if kept.len() == entries.len() {
        None
    } else {
        Some(kept.join(&sep.to_string()))
    }
}

/// Programs named `mandalia` in `dirs` that are not the one in `own_dir`.
pub(crate) fn name_collisions(host: &Host, dirs: &[PathBuf], own_dir: &Path) -> Vec<PathBuf> {
    let names = [
        "mandalia.exe",
        "mandalia.cmd",
        "mandalia.bat",
        "mandalia.ps1",
        "mandalia.com",
        "mandalia",
    ];
    let own = own_dir.to_string_lossy();
    let mut found = Vec::new();
    for dir in dirs {
        if same_dir(&dir.to_string_lossy(), &own) {
            continue;
        }
        for name in names {
            let candidate = dir.join(name);
            if host.is_file(&candidate) && !found.contains(&candidate) {
                found.push(candidate);
            }
        }
    }
    found
}

pub(crate) fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_program_installs_the_command_line_beside_it() {
        let dir = Path::new("some").join("folder");
        assert_eq!(cli_beside(&dir.join(APP_NAME)), dir.join(BINARY_NAME));
        assert_eq!(
            cli_beside(&dir.join("mandalia-setup-1.exe")),
            dir.join("mandalia-setup-1.exe")
        );
        assert_eq!(cli_beside(&dir.join(BINARY_NAME)), dir.join(BINARY_NAME));
    }

    #[test]
    fn path_add_appends_once_and_leaves_other_entries_alone() {
        let value = r"C:\Windows;%USERPROFILE%\bin;";
        let added = path_value_add(value, r"C:\Programs\mandalia", ';').unwrap();
        assert_eq!(added, r"C:\Windows;%USERPROFILE%\bin;C:\Programs\mandalia");
        assert_eq!(path_value_add(&added, r"c:\programs\MANDALIA\", ';'), None);
        assert_eq!(path_value_add("", r"C:\x", ';').unwrap(), r"C:\x");
    }

    #[test]
    fn path_remove_takes_out_only_our_entry() {
        let value = r"C:\Windows;C:\Programs\mandalia;%USERPROFILE%\bin";
        let removed = path_value_remove(value, r"C:\Programs\mandalia\", ';').unwrap();
        assert_eq!(removed, r"C:\Windows;%USERPROFILE%\bin");
        assert_eq!(
            path_value_remove(&removed, r"C:\Programs\mandalia", ';'),
            None
        );
    }

    #[test]
    fn add_then_remove_gives_back_the_original() {
        for value in ["", r"C:\a", r"C:\a;C:\b"] {
            let added = path_value_add(value, r"C:\mandalia", ';').unwrap();
            assert_eq!(
                path_value_remove(&added, r"C:\mandalia", ';').unwrap(),
                value
            );
        }
    }

    #[test]
    fn another_program_named_mandalia_is_found() {
        let root = std::env::temp_dir().join(format!("mandalia-collide-{}", std::process::id()));
        let other = root.join("other");
        let own = root.join("own");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(other.join("mandalia.cmd"), "").unwrap();
        std::fs::write(own.join("mandalia.exe"), "").unwrap();
        let host = Host::sandbox(&root);
        let found = name_collisions(&host, &[other.clone(), own.clone()], &own);
        assert_eq!(found, vec![other.join("mandalia.cmd")]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_sandbox_path_entry_is_added_and_removed() {
        let root = std::env::temp_dir().join(format!("mandalia-path-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let host = Host::sandbox(&root);
        let dir = root.join("programs").join("mandalia");
        assert!(host.path_add(&dir).unwrap());
        assert!(!host.path_add(&dir).unwrap());
        assert!(host.path_contains(&dir).unwrap());
        assert!(host.path_remove(&dir).unwrap());
        assert!(!host.path_contains(&dir).unwrap());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// enforces: R27
    #[test]
    fn a_sandbox_start_at_sign_in_waits_until_it_is_cleared() {
        let root = std::env::temp_dir().join(format!("mandalia-resume-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let host = Host::sandbox(&root);
        assert!(!host.resume_waiting());
        host.resume_register().unwrap();
        assert!(host.resume_waiting());
        host.resume_clear().unwrap();
        assert!(!host.resume_waiting());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
