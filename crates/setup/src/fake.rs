//! A whole machine in memory, for tests. It is described by one `Place`: the
//! system, the person, the folders that already exist, whether a package manager
//! is there, and the state of the container engine. Every effect setup has on it
//! is recorded in order, and the machine can fail at effect number N as if the
//! program had been killed just before that effect. `dump()` lists everything
//! setup owns on it, so two runs can be compared for equality.
//!
//! Paths on a fake are plain `/`-separated paths on every system, so the same
//! tests run on a Linux build host; a Windows fake looks like `C:/Users/example`.

use crate::checks::Network;
use crate::deps::{EngineRow, Facts};
use crate::host::{
    APP_NAME, BINARY_NAME, DECLINED, DirItem, Host, Identity, Lock, Machine, PathKind, Stat,
    SysInfo, System,
};
use crate::model::Log;

/// The message of the error a fake gives once it has been "killed".
const KILLED: &str = "the program was stopped here (test)";
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// What the container engine is on the machine at the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineSeed {
    Absent,
    Stopped { version: String },
    Running { version: String },
}

/// Everything that makes one machine differ from another.
#[derive(Clone, Debug)]
pub struct Place {
    pub system: System,
    pub user: String,
    pub home: PathBuf,
    pub local_data: PathBuf,
    pub locale: String,
    pub time_zone: String,
    /// The clock, in seconds since 1970. It only moves when a test moves it.
    pub now: u64,
    /// Folders that exist before setup runs, and are not setup's.
    pub existing_folders: Vec<PathBuf>,
    pub package_manager: bool,
    pub engine: EngineSeed,
    /// Ids of the images the engine already holds.
    pub engine_images: Vec<String>,
    /// The engine is installed and refuses to start.
    pub engine_will_not_start: bool,
    /// The version a package manager or the vendor installer puts on the machine.
    pub installable_engine: String,
    /// Whether the operating-system feature the engine runs on is on.
    pub os_feature: bool,
    /// Whether turning that feature on makes a restart necessary.
    pub feature_needs_restart: bool,
    pub restart_pending: bool,
    /// The person says no to the administrator prompt.
    pub decline_elevation: bool,
    /// The bytes of the mandalia program and of its window program.
    pub program: Vec<u8>,
    pub window_program: Vec<u8>,
    /// What the vendor's address serves, and who signed it.
    pub installer: Vec<u8>,
    pub installer_signer: String,
    pub online: bool,
    pub path_value: String,
    pub path_dirs: Vec<PathBuf>,
    pub ports_taken: Vec<u16>,
    pub memory_mb: u64,
    pub free_disk_mb: u64,
    /// How many files can still be written before the disk is full. None: there
    /// is room.
    pub disk_room: Option<usize>,
}

impl Place {
    pub fn new(system: System) -> Place {
        let (user, home, local_data, locale, time_zone) = match system {
            System::Windows => (
                "Example",
                "C:/Users/Example",
                "C:/Users/Example/AppData/Local",
                "en-GB",
                "GMT Standard Time",
            ),
            System::Macos => (
                "example",
                "/Users/example",
                "/Users/example",
                "en_US",
                "America/New_York",
            ),
            System::Linux => (
                "example",
                "/home/example",
                "/home/example",
                "de_DE",
                "Europe/Berlin",
            ),
        };
        let mut existing: Vec<PathBuf> = [home, local_data, "/volume", "/tmp"]
            .iter()
            .map(PathBuf::from)
            .collect();
        // Folders every real account of that system already has.
        match system {
            System::Macos => existing.extend(
                [
                    "/Users/example/Library",
                    "/Users/example/Library/Application Support",
                ]
                .map(PathBuf::from),
            ),
            System::Linux => existing
                .extend(["/home/example/.local", "/home/example/.local/share"].map(PathBuf::from)),
            System::Windows => {}
        }
        if system == System::Windows {
            existing.extend(["C:/Users", "C:/Windows"].map(PathBuf::from));
        }
        Place {
            system,
            user: user.to_string(),
            home: PathBuf::from(home),
            local_data: PathBuf::from(local_data),
            locale: locale.to_string(),
            time_zone: time_zone.to_string(),
            now: 1_800_000_000,
            existing_folders: existing,
            package_manager: true,
            engine: EngineSeed::Running {
                version: "29.10.2".to_string(),
            },
            engine_images: vec![STEP_IMAGE.to_string()],
            engine_will_not_start: false,
            installable_engine: "29.10.2".to_string(),
            os_feature: true,
            feature_needs_restart: system == System::Windows,
            restart_pending: false,
            decline_elevation: false,
            program: b"the mandalia program".to_vec(),
            window_program: b"the mandalia window".to_vec(),
            installer: b"the vendor installer".to_vec(),
            installer_signer: "CN=Docker Inc".to_string(),
            online: true,
            path_value: match system {
                System::Windows => "C:/Windows;C:/Windows/System32".to_string(),
                System::Macos | System::Linux => "/usr/bin;/bin".to_string(),
            },
            path_dirs: Vec::new(),
            ports_taken: Vec::new(),
            memory_mb: 16_000,
            free_disk_mb: 200_000,
            disk_room: None,
        }
    }

    pub fn windows() -> Place {
        Place::new(System::Windows)
    }

    pub fn macos() -> Place {
        Place::new(System::Macos)
    }

    pub fn linux() -> Place {
        Place::new(System::Linux)
    }

    /// The same machine with no container engine and no operating-system feature.
    pub fn without_engine(mut self) -> Place {
        self.engine = EngineSeed::Absent;
        self.os_feature = self.system != System::Windows;
        self
    }
}

/// The id of the step image a fake engine already holds. A stand-in for the
/// image that will come in the package.
pub const STEP_IMAGE: &str =
    "sha256:5eed0000000000000000000000000000000000000000000000000000000000aa";

#[derive(Clone, Debug)]
enum Node {
    Dir,
    File(Vec<u8>),
}

struct Inner {
    place: Place,
    nodes: BTreeMap<PathBuf, Node>,
    seeded: BTreeSet<PathBuf>,
    path: (String, PathKind),
    resume: Option<String>,
    /// What was made readable by its owner only.
    owner_only: BTreeSet<PathBuf>,
    containers: BTreeSet<String>,
    locks: BTreeSet<PathBuf>,
    effects: Vec<String>,
    /// The effect that fails, counted from 1.
    fail_at: Option<usize>,
    counted: usize,
    dead: bool,
    counter: u64,
}

#[derive(Clone)]
pub struct FakeMachine {
    inner: Arc<Mutex<Inner>>,
}

impl std::fmt::Debug for FakeMachine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FakeMachine")
    }
}

fn killed() -> io::Error {
    io::Error::other(KILLED)
}

fn not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "no such file or folder")
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl Inner {
    /// Counts one effect, or fails it. Once failed the machine stays dead.
    fn tick(&mut self, what: String) -> io::Result<()> {
        if self.dead {
            return Err(killed());
        }
        self.counted += 1;
        if self.fail_at == Some(self.counted) {
            self.dead = true;
            return Err(killed());
        }
        self.effects.push(what);
        Ok(())
    }

    fn parent_is_dir(&self, path: &Path) -> bool {
        match path.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(parent) => matches!(self.nodes.get(parent), Some(Node::Dir)),
            None => true,
        }
    }

    fn engine_version(&self) -> Option<&str> {
        match &self.place.engine {
            EngineSeed::Running { version } => Some(version),
            EngineSeed::Absent | EngineSeed::Stopped { .. } => None,
        }
    }

    fn remove_node_tree(&mut self, path: &Path) {
        self.nodes.retain(|key, _| !key.starts_with(path));
        self.owner_only.retain(|key| !key.starts_with(path));
    }

    /// What a real machine does before it can lock a file: make the folders
    /// above it and the file itself. Each is an effect, so a stop can come
    /// between them.
    fn make_lock_file(&mut self, path: &Path) -> io::Result<()> {
        let mut missing: Vec<&Path> = path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty() && !self.nodes.contains_key(*p))
            .collect();
        missing.reverse();
        for dir in missing {
            self.tick(format!("make_dir {}", shown(dir)))?;
            self.nodes.insert(dir.to_path_buf(), Node::Dir);
        }
        if !self.nodes.contains_key(path) {
            self.tick(format!("write_new {}", shown(path)))?;
            self.nodes
                .insert(path.to_path_buf(), Node::File(Vec::new()));
        }
        Ok(())
    }
}

impl FakeMachine {
    pub fn new(place: Place) -> FakeMachine {
        let mut nodes = BTreeMap::new();
        let mut seeded = BTreeSet::new();
        for folder in &place.existing_folders {
            for ancestor in folder.ancestors().filter(|p| !p.as_os_str().is_empty()) {
                nodes.insert(ancestor.to_path_buf(), Node::Dir);
                seeded.insert(ancestor.to_path_buf());
            }
        }
        let path = (place.path_value.clone(), PathKind::Expandable);
        FakeMachine {
            inner: Arc::new(Mutex::new(Inner {
                place,
                nodes,
                seeded,
                path,
                resume: None,
                owner_only: BTreeSet::new(),
                containers: BTreeSet::new(),
                locks: BTreeSet::new(),
                effects: Vec::new(),
                fail_at: None,
                counted: 0,
                dead: false,
                counter: 0,
            })),
        }
    }

    fn state(&self) -> MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// A host on this machine. The machine stays in the test's hands.
    pub fn host(&self) -> Host {
        Host::on(Arc::new(self.clone()))
    }

    /// Makes effect number `n` (counted from 1) fail, and every one after it,
    /// as if the program had been killed just before it.
    pub fn fail_at(&self, n: usize) {
        let mut inner = self.state();
        inner.fail_at = Some(n);
        inner.counted = 0;
        inner.dead = false;
        inner.effects.clear();
    }

    /// The program runs again after being killed: effects count from 1 again,
    /// nothing fails, and everything it left behind is still there.
    pub fn revive(&self) {
        let mut inner = self.state();
        inner.fail_at = None;
        inner.counted = 0;
        inner.dead = false;
        inner.effects.clear();
    }

    pub fn is_dead(&self) -> bool {
        self.state().dead
    }

    /// The effects that happened since the machine was last revived or told to
    /// fail, in order, as short sentences.
    pub fn effects(&self) -> Vec<String> {
        self.state().effects.clone()
    }

    pub fn effect_count(&self) -> usize {
        self.state().effects.len()
    }

    /// The computer restarts: a restart that was needed is done, and the
    /// command registered for the next sign-in runs once and is removed.
    /// Returns that command.
    pub fn sign_in_again(&self) -> Option<String> {
        let mut inner = self.state();
        inner.place.restart_pending = false;
        inner.resume.take()
    }

    pub fn resume_command(&self) -> Option<String> {
        self.state().resume.clone()
    }

    pub fn set_now(&self, now: u64) {
        self.state().place.now = now;
    }

    pub fn set_engine(&self, engine: EngineSeed) {
        self.state().place.engine = engine;
    }

    /// Someone else changes a file behind setup's back (a hand edit).
    pub fn put_file(&self, path: &Path, bytes: &[u8]) {
        let mut inner = self.state();
        inner
            .nodes
            .insert(path.to_path_buf(), Node::File(bytes.to_vec()));
    }

    pub fn file(&self, path: &Path) -> Option<Vec<u8>> {
        match self.state().nodes.get(path) {
            Some(Node::File(bytes)) => Some(bytes.clone()),
            Some(Node::Dir) | None => None,
        }
    }

    pub fn place(&self) -> Place {
        self.state().place.clone()
    }

    /// Everything setup owns on this machine, as an ordered map from a name to
    /// bytes: each file and folder it made (a volume's files appear as
    /// `volume:<name>/...`), the PATH and sign-in registry values, and the
    /// engine's state, images, containers and volumes. Folders and files that
    /// were there before setup, and are unchanged, are left out.
    pub fn dump(&self) -> BTreeMap<String, Vec<u8>> {
        let inner = self.state();
        let mut out = BTreeMap::new();
        for (path, node) in &inner.nodes {
            let text = shown(path);
            let name = match text.strip_prefix("/volume/") {
                Some(rest) => format!("volume:{rest}"),
                None => match node {
                    Node::Dir => format!("dir:{text}"),
                    Node::File(_) => format!("file:{text}"),
                },
            };
            match node {
                Node::Dir if inner.seeded.contains(path) => {}
                Node::Dir => {
                    out.insert(name, Vec::new());
                }
                Node::File(bytes) => {
                    out.insert(name, bytes.clone());
                }
            }
        }
        out.insert(
            "registry:PATH".to_string(),
            inner.path.0.clone().into_bytes(),
        );
        if let Some(command) = &inner.resume {
            out.insert(
                "registry:RunOnce/mandalia-setup-resume".to_string(),
                command.clone().into_bytes(),
            );
        }
        let engine = match &inner.place.engine {
            EngineSeed::Absent => "absent".to_string(),
            EngineSeed::Stopped { version } => format!("stopped {version}"),
            EngineSeed::Running { version } => format!("running {version}"),
        };
        out.insert("engine:state".to_string(), engine.into_bytes());
        out.insert(
            "system:os-feature".to_string(),
            inner.place.os_feature.to_string().into_bytes(),
        );
        for image in &inner.place.engine_images {
            out.insert(format!("engine:image/{image}"), Vec::new());
        }
        for path in &inner.owner_only {
            if inner.nodes.contains_key(path) {
                out.insert(format!("owner-only:{}", shown(path)), Vec::new());
            }
        }
        for container in &inner.containers {
            out.insert(format!("engine:container/{container}"), Vec::new());
        }
        out
    }
}

struct FakeLock {
    inner: Arc<Mutex<Inner>>,
    path: PathBuf,
}

impl Drop for FakeLock {
    fn drop(&mut self) {
        let mut inner = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        inner.locks.remove(&self.path);
    }
}

impl Machine for FakeMachine {
    fn system(&self) -> System {
        self.state().place.system
    }

    fn identity(&self) -> Identity {
        let place = self.state().place.clone();
        Identity {
            user: place.user,
            home: place.home,
            local_data: place.local_data,
            locale: place.locale,
            time_zone: place.time_zone,
        }
    }

    fn now(&self) -> u64 {
        self.state().place.now
    }

    fn unique(&self) -> String {
        let mut inner = self.state();
        inner.counter += 1;
        format!("{:06}", inner.counter)
    }

    fn sysinfo(&self, _near: &Path) -> SysInfo {
        let place = self.state().place.clone();
        SysInfo {
            os: place.system.as_str().to_string(),
            build: 26_000,
            memory_mb: Some(place.memory_mb),
            free_disk_mb: Some(place.free_disk_mb),
            hypervisor: Some(true),
            firmware_virtualisation: Some(true),
        }
    }

    fn path_dirs(&self) -> Vec<PathBuf> {
        self.state().place.path_dirs.clone()
    }

    fn port_free(&self, listen: &str) -> bool {
        let taken = self.state().place.ports_taken.clone();
        listen
            .rsplit(':')
            .next()
            .and_then(|port| port.parse::<u16>().ok())
            .is_some_and(|port| !taken.contains(&port))
    }

    fn next_free_port(&self, listen: &str) -> Option<u16> {
        let taken = self.state().place.ports_taken.clone();
        let port = listen.rsplit(':').next()?.parse::<u16>().ok()?;
        (1..=50u16)
            .filter_map(|step| port.checked_add(step))
            .find(|port| !taken.contains(port))
    }

    fn reach(&self, _url: &str) -> Network {
        if self.state().place.online {
            Network::Reached {
                skew_seconds: Some(0),
            }
        } else {
            Network::Failed {
                reason: "no network".to_string(),
            }
        }
    }

    fn package_file(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        let place = self.state().place.clone();
        Ok(if name == BINARY_NAME {
            Some(place.program)
        } else if name == APP_NAME {
            Some(place.window_program)
        } else {
            None
        })
    }

    fn running_program(&self) -> Option<PathBuf> {
        None
    }

    fn temp_dir(&self) -> PathBuf {
        PathBuf::from("/tmp").join("mandalia-setup")
    }

    fn data_root(&self, instance: &str, _default: &Path) -> PathBuf {
        PathBuf::from("/volume").join(format!("mandalia-{instance}-data"))
    }

    fn stat(&self, path: &Path) -> Option<Stat> {
        let inner = self.state();
        if inner.dead {
            return None;
        }
        inner.nodes.get(path).map(|node| Stat {
            dir: matches!(node, Node::Dir),
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let inner = self.state();
        if inner.dead {
            return Err(killed());
        }
        match inner.nodes.get(path) {
            Some(Node::File(bytes)) => Ok(bytes.clone()),
            Some(Node::Dir) => Err(io::Error::other("is a folder")),
            None => Err(not_found()),
        }
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<DirItem>> {
        let inner = self.state();
        if inner.dead {
            return Err(killed());
        }
        if !matches!(inner.nodes.get(dir), Some(Node::Dir)) {
            return Err(not_found());
        }
        Ok(inner
            .nodes
            .iter()
            .filter(|(path, _)| path.parent() == Some(dir))
            .map(|(path, node)| DirItem {
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                dir: matches!(node, Node::Dir),
                hidden: false,
            })
            .collect())
    }

    fn lock(&self, path: &Path) -> Result<Lock, String> {
        let mut inner = self.state();
        inner
            .make_lock_file(path)
            .map_err(|e| crate::host::not_locked(path, &e))?;
        if !inner.locks.insert(path.to_path_buf()) {
            return Err(
                "Another setup is already running. Finish it or close it, then try again."
                    .to_string(),
            );
        }
        Ok(Box::new(FakeLock {
            inner: Arc::clone(&self.inner),
            path: path.to_path_buf(),
        }))
    }

    fn make_dir(&self, path: &Path) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("make_dir {}", shown(path)))?;
        if inner.nodes.contains_key(path) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists"));
        }
        if !inner.parent_is_dir(path) {
            return Err(not_found());
        }
        inner.nodes.insert(path.to_path_buf(), Node::Dir);
        Ok(())
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut inner = self.state();
        let was_dead = inner.dead;
        let stopped = inner.tick(format!("write_new {}", shown(path)));
        if !inner.parent_is_dir(path) || matches!(inner.nodes.get(path), Some(Node::Dir)) {
            return Err(not_found());
        }
        if let (Err(e), false) = (&stopped, was_dead) {
            // A power cut in the middle of a write leaves half of the bytes.
            let half = bytes.get(..bytes.len() / 2).unwrap_or_default().to_vec();
            inner.nodes.insert(path.to_path_buf(), Node::File(half));
            return Err(io::Error::new(e.kind(), e.to_string()));
        }
        stopped?;
        match inner.place.disk_room {
            Some(0) => {
                // A full disk leaves the name with nothing in it.
                inner
                    .nodes
                    .insert(path.to_path_buf(), Node::File(Vec::new()));
                return Err(io::Error::new(
                    io::ErrorKind::StorageFull,
                    "no space left on the disk",
                ));
            }
            Some(room) => inner.place.disk_room = Some(room - 1),
            None => {}
        }
        // A new file is readable as any other until it is restricted.
        inner.owner_only.remove(path);
        inner
            .nodes
            .insert(path.to_path_buf(), Node::File(bytes.to_vec()));
        Ok(())
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("sync_file {}", shown(path)))?;
        match inner.nodes.get(path) {
            Some(Node::File(_)) => Ok(()),
            Some(Node::Dir) | None => Err(not_found()),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("rename {} {}", shown(from), shown(to)))?;
        if !inner.parent_is_dir(to) || matches!(inner.nodes.get(to), Some(Node::Dir)) {
            return Err(not_found());
        }
        match inner.nodes.remove(from) {
            Some(node) => {
                if inner.owner_only.remove(from) {
                    inner.owner_only.insert(to.to_path_buf());
                } else {
                    inner.owner_only.remove(to);
                }
                inner.nodes.insert(to.to_path_buf(), node);
                Ok(())
            }
            None => Err(not_found()),
        }
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("sync_dir {}", shown(dir)))?;
        match inner.nodes.get(dir) {
            Some(Node::Dir) => Ok(()),
            Some(Node::File(_)) | None => Err(not_found()),
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("remove_file {}", shown(path)))?;
        match inner.nodes.get(path) {
            Some(Node::File(_)) => {
                inner.nodes.remove(path);
                inner.owner_only.remove(path);
                Ok(())
            }
            Some(Node::Dir) | None => Err(not_found()),
        }
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("remove_dir {}", shown(path)))?;
        let has_children = inner.nodes.keys().any(|k| k.parent() == Some(path));
        match inner.nodes.get(path) {
            Some(Node::Dir) if !has_children => {
                inner.nodes.remove(path);
                inner.owner_only.remove(path);
                Ok(())
            }
            Some(Node::Dir) => Err(io::Error::other("the folder is not empty")),
            Some(Node::File(_)) | None => Err(not_found()),
        }
    }

    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        let mut inner = self.state();
        let was_dead = inner.dead;
        let stopped = inner.tick(format!("remove_tree {}", shown(path)));
        if !inner.nodes.contains_key(path) {
            return Err(stopped.err().unwrap_or_else(not_found));
        }
        if let (Err(e), false) = (&stopped, was_dead) {
            // A stop in the middle leaves the folders and some of the files.
            let files: Vec<PathBuf> = inner
                .nodes
                .iter()
                .filter(|(key, node)| key.starts_with(path) && matches!(node, Node::File(_)))
                .map(|(key, _)| key.clone())
                .collect();
            for file in files.iter().take(files.len() / 2 + 1) {
                inner.nodes.remove(file);
            }
            return Err(io::Error::new(e.kind(), e.to_string()));
        }
        stopped?;
        inner.remove_node_tree(path);
        Ok(())
    }

    fn restrict_to_owner(&self, path: &Path) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("restrict_to_owner {}", shown(path)))?;
        inner.owner_only.insert(path.to_path_buf());
        Ok(())
    }

    fn remove_after_exit(&self, exe: &Path, folders: &[PathBuf]) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick(format!("remove_after_exit {}", shown(exe)))?;
        inner.nodes.remove(exe);
        for folder in folders {
            inner.nodes.remove(folder);
        }
        Ok(())
    }

    fn path_read(&self) -> io::Result<(String, PathKind)> {
        let inner = self.state();
        if inner.dead {
            return Err(killed());
        }
        Ok(inner.path.clone())
    }

    fn path_write(&self, value: &str, kind: PathKind) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick("path_write".to_string())?;
        inner.path = (value.to_string(), kind);
        Ok(())
    }

    fn resume_set(&self, command: &str) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick("resume_set".to_string())?;
        inner.resume = Some(command.to_string());
        Ok(())
    }

    fn resume_clear(&self) -> io::Result<()> {
        let mut inner = self.state();
        inner.tick("resume_clear".to_string())?;
        inner.resume = None;
        Ok(())
    }

    fn resume_waiting(&self) -> bool {
        self.state().resume.is_some()
    }

    fn engine_facts(&self, row: &EngineRow) -> Facts {
        let inner = self.state();
        let place = &inner.place;
        match &place.engine {
            EngineSeed::Absent => Facts {
                client: None,
                server_version: None,
                app_path: None,
                os_feature_ok: place.os_feature,
                package_manager_ok: place.package_manager,
            },
            EngineSeed::Stopped { .. } => Facts {
                client: Some(row.client.clone()),
                server_version: None,
                app_path: Some("the engine's program".to_string()),
                os_feature_ok: true,
                package_manager_ok: false,
            },
            EngineSeed::Running { version } => Facts {
                client: Some(row.client.clone()),
                server_version: Some(version.clone()),
                app_path: Some("the engine's program".to_string()),
                os_feature_ok: true,
                package_manager_ok: false,
            },
        }
    }

    fn engine_start(&self, row: &EngineRow, _wait: u64, _log: &Log) -> Result<(), String> {
        let mut inner = self.state();
        match inner.place.engine.clone() {
            EngineSeed::Running { .. } => Ok(()),
            EngineSeed::Absent => Err(format!("{} is not installed.", row.name)),
            EngineSeed::Stopped { version } => {
                inner
                    .tick("engine_start".to_string())
                    .map_err(|e| e.to_string())?;
                if inner.place.restart_pending {
                    return Err(format!(
                        "{} cannot start until the computer has restarted.",
                        row.name
                    ));
                }
                if inner.place.engine_will_not_start {
                    return Err(format!("{} stopped while starting.", row.name));
                }
                inner.place.engine = EngineSeed::Running { version };
                Ok(())
            }
        }
    }

    fn engine_prove(
        &self,
        row: &EngineRow,
        _client: &str,
        image_id: &str,
        _log: &Log,
    ) -> Result<(), String> {
        let mut inner = self.state();
        if inner.engine_version().is_none() {
            return Err("the engine is not running".to_string());
        }
        if !inner.place.engine_images.iter().any(|id| id == image_id) {
            return Err(
                "the engine does not hold that image, and setup never pulls one".to_string(),
            );
        }
        let volume = PathBuf::from("/volume").join(&row.probe_volume);
        let io = |e: io::Error| e.to_string();
        if inner.nodes.contains_key(&volume) {
            inner
                .tick(format!("volume_remove {}", row.probe_volume))
                .map_err(io)?;
            inner.remove_node_tree(&volume);
        }
        inner
            .tick(format!("volume_create {}", row.probe_volume))
            .map_err(io)?;
        inner.nodes.insert(volume.clone(), Node::Dir);
        inner
            .tick(format!("container_run {image_id}"))
            .map_err(io)?;
        inner
            .tick(format!("volume_remove {}", row.probe_volume))
            .map_err(io)?;
        inner.remove_node_tree(&volume);
        Ok(())
    }

    fn package_install(&self, command: &[String], _log: &Log) -> Result<i32, String> {
        let mut inner = self.state();
        inner
            .tick(format!("package_install {}", command.join(" ")))
            .map_err(|e| e.to_string())?;
        if !inner.place.package_manager {
            return Err("there is no package manager on this machine".to_string());
        }
        let version = inner.place.installable_engine.clone();
        inner.place.engine = EngineSeed::Stopped { version };
        Ok(0)
    }

    fn elevated(&self, program: &str, args: &[String], _log: &Log) -> Result<i32, String> {
        let mut inner = self.state();
        inner
            .tick(format!("elevated {program} {}", args.join(" ")))
            .map_err(|e| e.to_string())?;
        if inner.place.decline_elevation {
            return Ok(DECLINED);
        }
        if program == "wsl" {
            inner.place.os_feature = true;
            inner.place.restart_pending = inner.place.feature_needs_restart;
        } else {
            let version = inner.place.installable_engine.clone();
            inner.place.engine = EngineSeed::Stopped { version };
        }
        Ok(0)
    }

    fn fetch(&self, url: &str, to: &Path, _log: &Log) -> Result<(), String> {
        let mut inner = self.state();
        inner
            .tick(format!("fetch {url}"))
            .map_err(|e| e.to_string())?;
        if !inner.place.online {
            return Err("download failed: no network".to_string());
        }
        if !inner.parent_is_dir(to) {
            return Err("the download folder does not exist".to_string());
        }
        let bytes = inner.place.installer.clone();
        inner.nodes.insert(to.to_path_buf(), Node::File(bytes));
        Ok(())
    }

    fn verify_signer(&self, file: &Path, expected: &str) -> Result<String, String> {
        let inner = self.state();
        match inner.nodes.get(file) {
            Some(Node::File(bytes)) if *bytes == inner.place.installer => {
                if inner.place.installer_signer.contains(expected) {
                    Ok(inner.place.installer_signer.clone())
                } else {
                    Err(format!(
                        "the file is signed by \"{}\", not by \"{expected}\"",
                        inner.place.installer_signer
                    ))
                }
            }
            Some(Node::File(_)) | Some(Node::Dir) | None => {
                Err("the file's signature is not valid".to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_killed_machine_stays_dead_until_it_is_revived() {
        let machine = FakeMachine::new(Place::linux());
        machine.fail_at(2);
        let host = machine.host();
        let dir = PathBuf::from("/home/example/a");
        assert!(host.machine().make_dir(&dir).is_ok());
        assert!(host.machine().make_dir(&dir.join("b")).is_err());
        assert!(machine.is_dead());
        assert!(host.machine().make_dir(&dir.join("c")).is_err());
        machine.revive();
        assert!(host.machine().make_dir(&dir.join("c")).is_ok());
        assert_eq!(machine.effects().len(), 1);
    }

    #[test]
    fn what_was_there_before_is_not_in_the_dump_and_what_setup_makes_is() {
        let machine = FakeMachine::new(Place::windows());
        let host = machine.host();
        let before = machine.dump();
        assert!(!before.keys().any(|k| k.starts_with("dir:")));
        host.write_atomic(Path::new("C:/Users/Example/x.txt"), b"hi")
            .unwrap();
        let after = machine.dump();
        assert_eq!(after["file:C:/Users/Example/x.txt"], b"hi");
        assert!(!after.keys().any(|k| k.contains(crate::host::TEMP_MARK)));
    }
}
