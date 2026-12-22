//! Signing in with the program itself (ADR 0011). Each sign-in account has a folder
//! `logins/<account>` below the data root, the program's own configuration folder. Nothing
//! here opens, copies or hashes the files the program keeps there: they are only removed, and
//! mounted into a container. The code a person types goes to the program's input and nowhere
//! else.

use crate::containers::{
    ContainerEngine, ContainerSpec, DataRoot, ImageId, Mount, Owner, RelayFor, Relayed, STEP_GROUP,
    STEP_USER, SubPath, Terminal, TerminalInput, TerminalOutput,
};
use crate::program;
use crate::runtime::{Ended, Runtime};
use crate::runtime_claude::{ClaudeCode, QUIET, SignIn};
use crate::runtime_scripted::PracticeMeters;
use domain::command::AgentEnd;
use domain::model::account::Reading;
use domain::time::Time;
use domain::types::{AccountId, AttemptId, Network};
use engine::{AdapterError, AgentRuntime, SignInState, SignedIn};
use providers::{AuthOption, Catalogue, Login, Probe};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wire::Target;

/// The folder below the data root with one folder for each sign-in account. Backups and
/// anything handed out for help never take it.
const FOLDER: &str = "logins";
/// The files of the program that stay between two uses of a folder.
const KEPT: [&str; 2] = [".credentials.json", ".claude.json"];
/// Where the folder and the program are inside a container.
const LOGIN: &str = "/run/login";
const PROGRAM: &str = "/opt/program";
/// The settings that turn the program's hooks off; no project or step can change them.
const MANAGED: &str = ".managed-settings.json";
const MANAGED_AT: &str = "/etc/claude-code/managed-settings.json";
const MANAGED_TEXT: &str = "{\"disableAllHooks\": true}\n";
const OPTION: &str = "claude-code.subscription";
const OUTPUT_CAP: usize = 64 * 1024;
const CODE_MAX: usize = 512;
const PAUSE: Duration = Duration::from_millis(100);

/// How long a person has to finish signing in.
pub const SIGN_IN_LIMIT: Duration = Duration::from_secs(600);
/// How long a test of a sign-in is waited for before it is left to finish on its own. It is
/// below the engine's limit for one call.
pub const PROBE_ANSWER: Duration = Duration::from_secs(20);
/// An answer asked for longer ago than this is not used any more.
const ANSWER_KEPT: Duration = Duration::from_secs(300);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn option() -> Result<AuthOption, String> {
    let catalogue = Catalogue::load().map_err(|_| "The list of AI providers cannot be read.")?;
    let found = catalogue.find(OPTION).cloned();
    found.ok_or_else(|| "This version has no sign-in of this kind.".to_string())
}

fn folder(data_root: &Path, account: &AccountId) -> PathBuf {
    data_root.join(FOLDER).join(account.to_string())
}

/// How the secrets of a sign-in begin, when one of `accounts` has a sign-in on this computer.
/// Their values are not known, so work is searched for this shape, after a restart too.
pub fn token_shapes(data_root: &Path, accounts: &[AccountId]) -> Vec<String> {
    let signed_in = accounts.iter().any(|a| folder(data_root, a).is_dir());
    let found = signed_in.then(|| option().ok()).flatten();
    found.map(|o| o.token_shapes).unwrap_or_default()
}

fn marker_file(data_root: &Path, account: &AccountId) -> PathBuf {
    data_root.join(FOLDER).join(format!("{account}.state.json"))
}

/// What is kept beside a folder about its sign-in. No secret.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Marker {
    since: i64,
    ends: Option<i64>,
}

fn marker(data_root: &Path, account: &AccountId) -> Option<Marker> {
    let text = fs::read(marker_file(data_root, account)).ok()?;
    serde_json::from_slice(&text).ok()
}

fn keep_marker(data_root: &Path, account: &AccountId, marker: Marker) -> Result<(), String> {
    let text = serde_json::to_vec(&marker).map_err(|_| "The sign-in could not be written down.")?;
    write_whole(&marker_file(data_root, account), &text)
        .map_err(|_| "The data folder could not be written to.".to_string())
}

/// Puts a file there in one move, so that nobody reads half of it.
fn write_whole(path: &Path, text: &[u8]) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let part = path.with_extension(format!("{}-{n}.part", std::process::id()));
    fs::write(&part, text)?;
    fs::rename(&part, path)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn file_of_lock(data_root: &Path, account: &AccountId) -> std::io::Result<File> {
    fs::create_dir_all(data_root.join(FOLDER))?;
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data_root.join(FOLDER).join(format!("{account}.lock")))
}

/// A lock on an account's folder. It is let go by name, not only by closing the file: a
/// program started by another thread at that moment holds a copy of the file for an instant,
/// and the lock would stay with the copy.
struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// The folder for one use of it: made, with only the program's own files left, and given to
/// the step's user.
fn tidy(data_root: &Path, account: &AccountId) -> std::io::Result<()> {
    let folder = folder(data_root, account);
    if !fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
        let _ = fs::remove_file(&folder);
        fs::create_dir_all(&folder)?;
    }
    for entry in fs::read_dir(&folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_file() && KEPT.iter().any(|k| entry.file_name() == *k) {
            continue;
        }
        let removed = if kind.is_dir() {
            fs::remove_dir_all(entry.path())
        } else {
            fs::remove_file(entry.path())
        };
        // Another step of the same account may be clearing it too.
        if let Err(e) = removed
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e);
        }
    }
    #[cfg(unix)]
    std::os::unix::fs::lchown(&folder, Some(STEP_USER), Some(STEP_GROUP))?;
    #[cfg(not(unix))]
    let _ = (STEP_USER, STEP_GROUP);
    write_whole(
        &data_root.join(FOLDER).join(MANAGED),
        MANAGED_TEXT.as_bytes(),
    )
}

fn mounts(account: &AccountId) -> Result<Vec<Mount>, String> {
    let mount = |from: String, to: &str, read_only| {
        Ok::<_, String>(Mount {
            from: SubPath::parse(&from).map_err(|e| e.to_string())?,
            to: to.to_string(),
            read_only,
        })
    };
    Ok(vec![
        mount(format!("{FOLDER}/{account}"), LOGIN, false)?,
        mount(format!("{FOLDER}/{MANAGED}"), MANAGED_AT, true)?,
    ])
}

/// What an agent step on a sign-in account is given. Keep it until the step's container is
/// gone: while it is kept, no sign-in and no probe uses the folder.
pub struct StepSignIn {
    pub mounts: Vec<Mount>,
    pub env: Vec<(String, String)>,
    /// How the secrets of this kind of sign-in begin, to take them out of what a step says.
    pub token_shapes: Vec<String>,
    _held: Lock,
}

/// Readies the sign-in folder of `account` for a step, waiting while a sign-in or a probe
/// uses it; other steps share it, as many as the scheduler lets run. `None` when `give_up`
/// said to stop waiting.
pub fn for_step(
    data_root: &Path,
    account: &AccountId,
    give_up: &dyn Fn() -> bool,
) -> Result<Option<StepSignIn>, String> {
    let unready = |_| "The sign-in of this account could not be made ready.".to_string();
    let held = file_of_lock(data_root, account).map_err(unready)?;
    while held.try_lock_shared().is_err() {
        if give_up() {
            return Ok(None);
        }
        std::thread::sleep(PAUSE);
    }
    let held = Lock(held);
    if marker(data_root, account).is_none() {
        return Err(format!(
            "The account \"{account}\" is not signed in. Sign in with: {} account sign-in {account}",
            domain::names::PRODUCT
        ));
    }
    tidy(data_root, account).map_err(unready)?;
    Ok(Some(StepSignIn {
        mounts: mounts(account)?,
        env: vec![
            ("CLAUDE_CONFIG_DIR".to_string(), LOGIN.to_string()),
            // A key would win over the sign-in: an image's own one is emptied too.
            ("ANTHROPIC_API_KEY".to_string(), String::new()),
        ],
        token_shapes: option()?.token_shapes,
        _held: held,
    }))
}

/// Whether the account's folder holds a sign-in.
pub fn signed_in(data_root: &Path, account: &AccountId) -> bool {
    marker(data_root, account).is_some()
}

/// Whether anything of a sign-in is kept under this name, finished or not.
pub fn has_leftovers(data_root: &Path, account: &AccountId) -> bool {
    signed_in(data_root, account) || fs::symlink_metadata(folder(data_root, account)).is_ok()
}

/// Where the containers of a sign-in run and what they are made of.
pub struct SignInPlace {
    pub engine: Target,
    pub engine_data: DataRoot,
    /// The installation; a sign-in's containers have a name of their own below it.
    pub instance: String,
    pub data_root: PathBuf,
    /// The step image; `None` when the settings name none.
    pub image: Option<ImageId>,
    /// The installed program this release names.
    pub program: providers::Program,
    /// The path of our own program inside the step image, which is what relays.
    pub launcher: String,
    /// How long a person has: [`SIGN_IN_LIMIT`].
    pub limit: Duration,
    /// How long one look at a test of the sign-in waits: [`PROBE_ANSWER`].
    pub answer_within: Duration,
}

impl SignInPlace {
    /// The engine under this account's own name, with anything an earlier run left removed.
    /// The caller holds the account's lock, so nothing under that name is in use.
    fn connect(&self, account: &AccountId) -> Result<ContainerEngine, String> {
        let engine = ContainerEngine::connect(
            self.engine.clone(),
            self.engine_data.clone(),
            &format!("{}-signin-{account}", self.instance),
            Duration::from_secs(60),
        )
        .map_err(|e| e.to_string())?;
        for one in engine.list(None).map_err(|e| e.to_string())? {
            engine.remove(&one.id).map_err(|e| e.to_string())?;
        }
        for one in engine.networks().map_err(|e| e.to_string())? {
            engine
                .remove_network(&one.name)
                .map_err(|e| e.to_string())?;
        }
        Ok(engine)
    }

    /// One run of the program on the account's folder, on a terminal, with no way out but a
    /// relay to the provider's hosts (ADR 0012). The relay comes first of the two, so that
    /// binding them in this order ends the container before its network.
    fn open<'a>(
        &self,
        engine: &'a ContainerEngine,
        account: &AccountId,
        args: &[String],
    ) -> Result<(Relayed<'a>, Terminal), String> {
        let image = self.image.clone().ok_or(
            "The settings name no container image for steps, so nothing can run the sign-in.",
        )?;
        // Every run, the day's test included, is of the checked copy.
        let day = u64::try_from(now_millis()).unwrap_or(0) / 86_400_000;
        program::ready(&self.data_root, &self.program, day)?;
        let installed = SubPath::parse(&self.program.folder()).map_err(|e| e.to_string())?;
        tidy(&self.data_root, account)
            .map_err(|_| "The sign-in folder could not be made ready.".to_string())?;
        let mut mounts = mounts(account)?;
        mounts.push(Mount {
            from: installed,
            to: PROGRAM.to_string(),
            read_only: true,
        });
        let mut command = vec![format!("{PROGRAM}/claude")];
        command.extend(args.iter().cloned());
        let owner = Owner {
            attempt: AttemptId::new(0),
            ticket: None,
        };
        let hosts = option()?.hosts;
        let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
        let relay = engine
            .open_relay(&RelayFor {
                image: image.clone(),
                owner: owner.clone(),
                program: &self.launcher,
                hosts: &hosts,
            })
            .map_err(|e| e.to_string())?;
        let proxy = relay.proxy();
        let env = [("HOME", "/tmp"), ("CLAUDE_CONFIG_DIR", LOGIN)]
            .into_iter()
            .chain(QUIET)
            .chain([("HTTPS_PROXY", proxy.as_str())])
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect();
        let spec = ContainerSpec {
            image,
            owner,
            command,
            env,
            folder: "/tmp".to_string(),
            memory_bytes: 1 << 30,
            cpu_millis: 1000,
            network: Network::None,
            behind: Some(relay.network().to_string()),
            mounts,
        };
        let terminal = engine.open_terminal(&spec).map_err(|e| e.to_string())?;
        Ok((relay, terminal))
    }

    /// Runs the program to its end and gives back how it ended and what it said.
    fn run(
        &self,
        engine: &ContainerEngine,
        account: &AccountId,
        args: &[String],
        limit: Duration,
    ) -> Result<(i64, Vec<u8>), String> {
        let (_relay, mut terminal) = self.open(engine, account, args)?;
        let until = Instant::now() + limit;
        let mut said = Vec::new();
        loop {
            if Instant::now() >= until {
                return Err("The AI program did not answer in time. Try again.".to_string());
            }
            match terminal.output(PAUSE).map_err(|e| e.to_string())? {
                TerminalOutput::Bytes(bytes) if said.len() < OUTPUT_CAP * 16 => {
                    said.extend(bytes);
                }
                TerminalOutput::Bytes(_) | TerminalOutput::Quiet => {}
                TerminalOutput::Ended => break,
            }
        }
        let exit = engine
            .wait(terminal.id(), Duration::from_secs(30))
            .map_err(|e| e.to_string())?;
        terminal.end().map_err(|e| e.to_string())?;
        Ok((exit.code, said))
    }

    /// Asks the program whether the folder holds a sign-in, and until when. `None`: signed out.
    fn status(
        &self,
        engine: &ContainerEngine,
        account: &AccountId,
    ) -> Result<Option<Option<i64>>, String> {
        let argv = match option()?.probe {
            Probe::Program { argv } => argv,
            Probe::Http { .. } | Probe::None => {
                return Err("There is no way to ask whether this account is signed in.".into());
            }
        };
        let args = argv.get(1..).unwrap_or_default();
        let (_, said) = self.run(engine, account, args, Duration::from_secs(60))?;
        read_status(&said)
            .ok_or_else(|| "The AI program gave an answer that could not be read.".to_string())
    }
}

/// The documented answer of `auth status --json`. `None` when it is not one.
fn read_status(said: &[u8]) -> Option<Option<Option<i64>>> {
    let from = said.iter().position(|b| *b == b'{')?;
    let to = said.iter().rposition(|b| *b == b'}')?;
    let value: Value = serde_json::from_slice(said.get(from..=to)?).ok()?;
    let method = value.get("authMethod").and_then(Value::as_str);
    let said_in = value.get("loggedIn").and_then(Value::as_bool);
    if said_in == Some(false) || method == Some("none") {
        return Some(None);
    }
    method?;
    let ends = match value.get("loginExpiresAt") {
        // Seconds or milliseconds since 1970: a number of seconds stays below this.
        Some(Value::Number(n)) => n.as_i64().map(|n| {
            if n < 100_000_000_000 {
                n.saturating_mul(1000)
            } else {
                n
            }
        }),
        Some(Value::String(text)) => Time::parse_rfc3339(text).ok().map(Time::millis),
        _ => None,
    };
    Some(Some(ends))
}

/// Where a sign-in stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The program runs: the person opens the link and types the code.
    Waiting,
    /// The code was handed over.
    Checking,
    SignedIn,
    Failed(String),
    Cancelled,
    TimedOut,
}

impl Phase {
    fn is_over(&self) -> bool {
        matches!(
            self,
            Phase::SignedIn | Phase::Failed(_) | Phase::Cancelled | Phase::TimedOut
        )
    }
}

/// What a person is shown of a sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInView {
    pub phase: Phase,
    /// The page to sign in on, once the program has said it.
    pub link: Option<String>,
    /// What the program said before the code was typed.
    pub text: String,
}

struct Talk {
    phase: Phase,
    said: Vec<u8>,
    input: Option<TerminalInput>,
    /// The code was typed: nothing the program says after that is kept, as a terminal
    /// repeats what is typed.
    typed: bool,
}

struct Session {
    talk: Mutex<Talk>,
    cancel: AtomicBool,
}

/// Printable text of terminal output: without colour and cursor codes.
fn plain(said: &[u8]) -> String {
    let text = String::from_utf8_lossy(said);
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // An escape ends at a letter, or at the bell for a window title or a link.
            match chars.next() {
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']') => while chars.next().is_some_and(|c| c != '\u{7}' && c != '\\') {},
                _ => {}
            }
        } else if c == '\n' || !c.is_control() {
            out.push(c);
        }
    }
    out
}

/// The first whole link to one of the provider's own hosts.
fn link_in(text: &str, hosts: &[String]) -> Option<String> {
    let whole = &text[..text.rfind(char::is_whitespace).unwrap_or(0)];
    whole.split_whitespace().find_map(|word| {
        let rest = word.strip_prefix("https://")?;
        let host = rest.split(['/', '?', '#']).next()?;
        hosts.iter().any(|h| h == host).then(|| word.to_string())
    })
}

/// Takes out every word that looks like a secret of this provider.
fn without_secrets(text: &str, shapes: &[String]) -> String {
    let mut out = text.to_string();
    for shape in shapes {
        while let Some(at) = out.find(shape.as_str()) {
            let end = out[at..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .map_or(out.len(), |n| at + n);
            out.replace_range(at..end, "[removed]");
        }
    }
    out
}

/// A test of a sign-in that runs on its own thread.
struct Trying {
    /// The sign-in it is about.
    since: i64,
    asked: Instant,
    answer: mpsc::Receiver<Result<bool, String>>,
}

/// The sign-ins of one installation: at most one at a time for each account.
pub struct SignIns {
    place: Arc<SignInPlace>,
    sessions: Mutex<BTreeMap<AccountId, Arc<Session>>>,
    readings: Arc<Mutex<BTreeMap<AccountId, Reading>>>,
    /// The tests that were not done when they were last looked at.
    trying: Mutex<BTreeMap<AccountId, Trying>>,
    swept: AtomicBool,
    /// The accounts whose sign-ins the kernel keeps its records in step with.
    followed: Mutex<BTreeSet<AccountId>>,
}

impl SignIns {
    pub fn new(place: SignInPlace) -> SignIns {
        SignIns {
            place: Arc::new(place),
            sessions: Mutex::default(),
            readings: Arc::default(),
            trying: Mutex::default(),
            swept: AtomicBool::new(false),
            followed: Mutex::default(),
        }
    }

    /// The account's folder for this caller alone, without waiting.
    fn take(&self, account: &AccountId) -> Result<Lock, String> {
        let file = file_of_lock(&self.place.data_root, account)
            .map_err(|_| "The data folder could not be written to.".to_string())?;
        file.try_lock().map_err(|_| {
            "A sign-in or a step is using this account right now. Try again when it is done."
                .to_string()
        })?;
        Ok(Lock(file))
    }

    /// Follows the sign-in of this account from now on: one added while the kernel runs too.
    pub fn follow(&self, account: &AccountId) {
        lock(&self.followed).insert(account.clone());
    }

    fn follows(&self, account: &AccountId) -> bool {
        lock(&self.followed).contains(account)
    }

    /// Starts signing in; [`Self::view`] says how it goes.
    pub fn start(&self, account: &AccountId) -> Result<(), String> {
        let mut sessions = lock(&self.sessions);
        if sessions
            .get(account)
            .is_some_and(|s| !lock(&s.talk).phase.is_over())
        {
            return Err("A sign-in for this account is already under way.".to_string());
        }
        let held = self.take(account)?;
        let session = Arc::new(Session {
            talk: Mutex::new(Talk {
                phase: Phase::Waiting,
                said: Vec::new(),
                input: None,
                typed: false,
            }),
            cancel: AtomicBool::new(false),
        });
        let (place, id, told) = (self.place.clone(), account.clone(), session.clone());
        std::thread::Builder::new()
            .name("sign-in".to_string())
            .spawn(move || {
                let phase = converse(&place, &id, &told).unwrap_or_else(Phase::Failed);
                // Let go before saying it is over, so that the next use finds it free.
                drop(held);
                let mut talk = lock(&told.talk);
                talk.input = None;
                talk.phase = phase;
            })
            .map_err(|_| "The sign-in could not be started.".to_string())?;
        sessions.insert(account.clone(), session);
        self.follow(account);
        Ok(())
    }

    fn session(&self, account: &AccountId) -> Option<Arc<Session>> {
        lock(&self.sessions).get(account).cloned()
    }

    pub fn view(&self, account: &AccountId) -> Option<SignInView> {
        let session = self.session(account)?;
        let option = option().ok()?;
        let talk = lock(&session.talk);
        let text = without_secrets(&plain(&talk.said), &option.token_shapes);
        Some(SignInView {
            phase: talk.phase.clone(),
            link: link_in(&text, &option.hosts),
            text,
        })
    }

    /// Types the code the sign-in page gave. It is kept nowhere.
    pub fn enter_code(&self, account: &AccountId, code: &str) -> Result<(), String> {
        let code = code.trim();
        if code.is_empty() || code.len() > CODE_MAX || code.chars().any(char::is_control) {
            return Err("That does not look like a sign-in code.".to_string());
        }
        let none = || "No sign-in is waiting for a code.".to_string();
        let session = self.session(account).ok_or_else(none)?;
        let input = {
            let mut talk = lock(&session.talk);
            let input = talk.input.clone().ok_or_else(none)?;
            talk.typed = true;
            talk.phase = Phase::Checking;
            input
        };
        input
            .write(format!("{code}\r").as_bytes())
            .map_err(|_| "The code could not be handed to the program.".to_string())
    }

    pub fn cancel(&self, account: &AccountId) {
        if let Some(session) = self.session(account) {
            session.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Signs the account out and removes its folder. The words returned are for the person,
    /// when the program itself could not be asked to sign out.
    pub fn sign_out(&self, account: &AccountId) -> Result<Option<String>, String> {
        self.cancel(account);
        let until = Instant::now() + Duration::from_secs(30);
        let held = loop {
            match self.take(account) {
                Ok(held) => break held,
                Err(why) if Instant::now() >= until => return Err(why),
                Err(_) => std::thread::sleep(PAUSE),
            }
        };
        let data_root = &self.place.data_root;
        let told = self.place.connect(account).and_then(|engine| {
            let args = ["auth", "logout"].map(String::from);
            self.place
                .run(&engine, account, &args, Duration::from_secs(60))
        });
        let gone = |e: std::io::Result<()>| match e {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err("The sign-in folder could not be removed.".to_string())
            }
            Ok(()) | Err(_) => Ok(()),
        };
        gone(fs::remove_file(marker_file(data_root, account)))?;
        gone(fs::remove_dir_all(folder(data_root, account)))?;
        lock(&self.readings).remove(account);
        lock(&self.trying).remove(account);
        drop(held);
        let page = option()?.revoke_hint.page;
        Ok(match told {
            Ok((0, _)) => None,
            Ok(_) | Err(_) => Some(format!(
                "The sign-in was removed from this computer. To end it at the provider too, \
                 open {page}"
            )),
        })
    }

    /// Whether the sign-in works. The small run that proves it may take longer than one call
    /// of the engine: then it goes on, and a later look takes its answer.
    pub fn probe(&self, account: &AccountId) -> Result<bool, AdapterError> {
        let Some(kept) = marker(&self.place.data_root, account) else {
            return Ok(false);
        };
        let failed = AdapterError::Unavailable;
        let earlier = lock(&self.trying)
            .remove(account)
            .filter(|t| t.since == kept.since && t.asked.elapsed() < ANSWER_KEPT);
        let trying = match earlier {
            Some(trying) => trying,
            None => {
                let held = self.take(account).map_err(failed)?;
                let (send, answer) = mpsc::channel();
                let (place, id) = (self.place.clone(), account.clone());
                let readings = self.readings.clone();
                std::thread::Builder::new()
                    .name("sign-in-test".to_string())
                    .spawn(move || {
                        let found = prove(&place, &id, kept, &readings);
                        // Let go before the answer, so that the next use finds it free.
                        drop(held);
                        // Nobody may be waiting any more.
                        let _ = send.send(found);
                    })
                    .map_err(|_| failed("The sign-in could not be tried.".to_string()))?;
                Trying {
                    since: kept.since,
                    asked: Instant::now(),
                    answer,
                }
            }
        };
        match trying.answer.recv_timeout(self.place.answer_within) {
            Ok(found) => found.map_err(failed),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock(&self.trying).insert(account.clone(), trying);
                Err(failed(
                    "The sign-in is still being tried. Look again in a moment.".to_string(),
                ))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(failed(
                "The test of the sign-in stopped before it finished.".to_string(),
            )),
        }
    }

    /// Removes what an earlier run of this program left running.
    fn sweep(&self, accounts: &[AccountId]) {
        for account in accounts {
            if let Ok(_held) = self.take(account) {
                let _ = self.place.connect(account);
            }
        }
    }
}

/// The program's own answer about the sign-in, then one small run, which also gives a usage
/// reading. The caller holds the account's lock.
fn prove(
    place: &SignInPlace,
    account: &AccountId,
    kept: Marker,
    readings: &Mutex<BTreeMap<AccountId, Reading>>,
) -> Result<bool, String> {
    let data_root = &place.data_root;
    let engine = place.connect(account)?;
    let Some(ends) = place.status(&engine, account)? else {
        return Ok(false);
    };
    if ends != kept.ends {
        let since = kept.since;
        keep_marker(data_root, account, Marker { since, ends })?;
    }
    let args = [
        "-p",
        "Answer with the word ok.",
        "--output-format",
        "stream-json",
        "--verbose",
        "--max-turns",
        "1",
        "--tools",
        "",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--no-session-persistence",
    ]
    .map(String::from);
    let (code, said) = place.run(&engine, account, &args, Duration::from_secs(120))?;
    let runtime = ClaudeCode {
        sign_in: SignIn::Subscription,
    };
    let ran = runtime.read(Ended {
        exit_code: code,
        log: &said,
        output: &data_root.join(FOLDER).join(".no-output"),
        input: "/in",
        account,
    });
    if let Some(found) = ran.usage.into_iter().next() {
        lock(readings).insert(account.clone(), found.reading);
    }
    match ran.end {
        // A used-up limit says the sign-in itself was taken.
        AgentEnd::Finished | AgentEnd::OutOfRoom | AgentEnd::UsageLimited { .. } => Ok(true),
        AgentEnd::CredentialRejected => Ok(false),
        AgentEnd::Crashed
        | AgentEnd::ProviderFailed
        | AgentEnd::TimedOut { .. }
        | AgentEnd::LeakedSecret
        | AgentEnd::CutOff(_) => {
            Err("The sign-in could not be tried just now. Try again in a moment.".to_string())
        }
    }
}

/// The signing in itself, up to the program's end.
fn converse(place: &SignInPlace, account: &AccountId, session: &Session) -> Result<Phase, String> {
    let until = Instant::now() + place.limit;
    let argv = match option()?.login {
        Login::InteractiveCommand { argv } => argv,
        Login::Secret { .. } | Login::BrowserCode { .. } => {
            return Err("This kind of sign-in has no program to run.".to_string());
        }
    };
    let engine = place.connect(account)?;
    let args = argv.get(1..).unwrap_or_default();
    let (relay, mut terminal) = place.open(&engine, account, args)?;
    lock(&session.talk).input = Some(terminal.input());
    loop {
        // Dropping the terminal removes the container.
        if session.cancel.load(Ordering::SeqCst) {
            return Ok(Phase::Cancelled);
        }
        if Instant::now() >= until {
            return Ok(Phase::TimedOut);
        }
        match terminal.output(PAUSE).map_err(|e| e.to_string())? {
            TerminalOutput::Bytes(bytes) => {
                let mut talk = lock(&session.talk);
                if !talk.typed && talk.said.len() < OUTPUT_CAP {
                    talk.said.extend(bytes);
                }
            }
            TerminalOutput::Quiet => {}
            TerminalOutput::Ended => break,
        }
    }
    let exit = engine
        .wait(terminal.id(), Duration::from_secs(30))
        .map_err(|e| e.to_string())?;
    terminal.end().map_err(|e| e.to_string())?;
    // The same names serve the next run, so this one's relay goes before it.
    drop(relay);
    let refused = "That did not work. Start again to get a new link, and copy the whole code.";
    if exit.code != 0 {
        return Err(refused.to_string());
    }
    let Some(ends) = place.status(&engine, account)? else {
        // The program holds no sign-in now, so an earlier one is gone as well.
        let _ = fs::remove_file(marker_file(&place.data_root, account));
        return Err(refused.to_string());
    };
    let since = now_millis();
    keep_marker(&place.data_root, account, Marker { since, ends })?;
    Ok(Phase::SignedIn)
}

/// The meters of every account: the practice ones, and those that sign in with the program.
pub struct AccountMeters {
    pub practice: PracticeMeters,
    pub sign_ins: Arc<SignIns>,
}

impl AgentRuntime for AccountMeters {
    fn usage(&self, account: &AccountId) -> Result<Reading, AdapterError> {
        if !self.sign_ins.follows(account) {
            return self.practice.usage(account);
        }
        let found = lock(&self.sign_ins.readings).get(account).cloned();
        found.ok_or_else(|| AdapterError::Unavailable("There is no usage reading yet.".to_string()))
    }

    fn probe(&self, account: &AccountId) -> Result<bool, AdapterError> {
        if self.sign_ins.follows(account) {
            self.sign_ins.probe(account)
        } else {
            self.practice.probe(account)
        }
    }

    fn sign_ins(&self) -> Vec<SignInState> {
        if !self.sign_ins.swept.swap(true, Ordering::SeqCst) {
            let followed: Vec<AccountId> = lock(&self.sign_ins.followed).iter().cloned().collect();
            self.sign_ins.sweep(&followed);
        }
        let hint = option()
            .map(|o| o.revoke_hint.menu_path)
            .unwrap_or_default();
        lock(&self.sign_ins.followed)
            .iter()
            .map(|account| SignInState {
                account: account.clone(),
                signed_in: marker(&self.sign_ins.place.data_root, account).map(|m| {
                    // The day, not the moment: an end that moves a little is the same
                    // sign-in, and must not be recorded and tested again each time.
                    let ends = m.ends.map_or(0, |e| e / 86_400_000);
                    SignedIn {
                        // Names the sign-in and its end; nothing of the program's files.
                        fingerprint: format!("{:08x}{:08x}", (m.since / 1000) as u32, ends as u32),
                        expires_at: m.ends.map(Time::from_millis),
                        revoke_hint: hint.clone(),
                    }
                }),
            })
            .collect()
    }
}

#[cfg(all(test, unix))]
#[path = "t_sign_in.rs"]
mod tests;
