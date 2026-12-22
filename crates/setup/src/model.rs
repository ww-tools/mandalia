//! The vocabulary of setup: steps, checks, answers, state and secret types.
//! Nothing here touches the host.

use crate::host::Host;
use crate::secrets::{SecretStore, resolve};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The number every file setup writes carries, and the newest one it reads.
pub const SCHEMA: u32 = 1;

/// Refuses a file written by a newer release, in words a person can act on.
pub(crate) fn check_schema(what: &str, found: u32) -> Result<(), String> {
    if found > SCHEMA {
        Err(format!(
            "{what} was written by a newer version of mandalia (file format {found}; this version reads up to {SCHEMA}). Update mandalia, then try again."
        ))
    } else {
        Ok(())
    }
}

/// What a file with no number is taken to be: the first format.
pub(crate) fn first_schema() -> u32 {
    SCHEMA
}

/// Locks a mutex, taking the data even if another thread panicked while holding it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Lines of progress, shared between a running step and whoever shows it.
#[derive(Clone, Default)]
pub struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    changes: Arc<Mutex<Vec<String>>>,
    echo: bool,
}

impl Log {
    pub fn new(echo: bool) -> Log {
        Log {
            lines: Arc::default(),
            changes: Arc::default(),
            echo,
        }
    }

    /// Notes something this run changed on the machine. It is shown to the
    /// person as its own list and is never kept in a file, so a run that
    /// changes nothing leaves every file as it was.
    pub fn changed(&self, text: impl Into<String>) {
        let text = text.into();
        let mut list = lock(&self.changes);
        if !list.contains(&text) {
            list.push(text);
        }
    }

    pub fn changes(&self) -> Vec<String> {
        lock(&self.changes).clone()
    }

    pub fn line(&self, text: impl Into<String>) {
        let text = text.into();
        if self.echo {
            println!("  {text}");
        }
        lock(&self.lines).push(text);
    }

    pub fn snapshot(&self) -> Vec<String> {
        lock(&self.lines).clone()
    }

    pub fn clear(&self) {
        lock(&self.lines).clear();
    }
}

// ---------------------------------------------------------------- steps

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepId {
    Folders,
    Preflight,
    Dependencies,
    Instance,
    Runtime,
    Forge,
    Runners,
    Look,
    Project,
    Prove,
}

impl StepId {
    pub const ALL: [StepId; 10] = [
        StepId::Folders,
        StepId::Preflight,
        StepId::Dependencies,
        StepId::Instance,
        StepId::Runtime,
        StepId::Forge,
        StepId::Runners,
        StepId::Look,
        StepId::Project,
        StepId::Prove,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            StepId::Folders => "folders",
            StepId::Preflight => "preflight",
            StepId::Dependencies => "dependencies",
            StepId::Instance => "instance",
            StepId::Runtime => "runtime",
            StepId::Forge => "forge",
            StepId::Runners => "runners",
            StepId::Look => "look",
            StepId::Project => "project",
            StepId::Prove => "prove",
        }
    }

    pub fn parse(text: &str) -> Option<StepId> {
        StepId::ALL.into_iter().find(|id| id.as_str() == text)
    }

    /// A step the deployer may leave for later.
    pub fn optional(self) -> bool {
        match self {
            StepId::Runtime | StepId::Forge | StepId::Project => true,
            StepId::Folders
            | StepId::Preflight
            | StepId::Dependencies
            | StepId::Instance
            | StepId::Runners
            | StepId::Look
            | StepId::Prove => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Info,
    Warn,
    Fail,
    /// Something this version cannot do yet. Never shown as a pass.
    NotAvailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub title: String,
    pub verdict: Verdict,
    pub detail: String,
    pub fix: String,
}

impl Check {
    pub fn new(id: &str, title: &str, verdict: Verdict, detail: impl Into<String>) -> Check {
        Check {
            id: id.to_string(),
            title: title.to_string(),
            verdict,
            detail: detail.into(),
            fix: String::new(),
        }
    }

    pub fn fix(mut self, fix: impl Into<String>) -> Check {
        self.fix = fix.into();
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    #[default]
    Pending,
    Done,
    Skipped,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StepRecord {
    pub id: StepId,
    pub status: StepStatus,
    pub checks: Vec<Check>,
}

// ---------------------------------------------------------------- dependencies

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineState {
    Running,
    Stopped,
    Missing,
    RestartNeeded,
    /// Running, but older than the kernel needs.
    TooOld,
}

/// One change to the host that installing a dependency would make.
/// Shown to the deployer word for word before anything runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Turns on an operating-system feature. Needs administrator rights.
    EnableOsFeature {
        id: String,
        name: String,
        command: Vec<String>,
    },
    /// Installs through the platform's package manager.
    PackageInstall {
        id: String,
        name: String,
        command: Vec<String>,
    },
    Download {
        url: String,
        file_name: String,
        sha256: String,
        signer: String,
    },
    /// Runs the downloaded vendor installer. Needs administrator rights.
    RunInstaller {
        id: String,
        name: String,
        file_name: String,
        args: Vec<String>,
    },
    StartEngine {
        name: String,
        wait_seconds: u64,
    },
    Restart {
        why: String,
    },
    /// Software cannot do this one: the person must.
    Instructions {
        text: String,
    },
}

impl Action {
    pub(crate) fn describe(&self) -> String {
        match self {
            Action::EnableOsFeature { name, command, .. } => format!(
                "Turn on {name}. Runs with administrator rights: {}",
                command.join(" ")
            ),
            Action::PackageInstall { name, command, .. } => {
                format!("Install {name}. Runs: {}", command.join(" "))
            }
            Action::Download {
                url,
                file_name,
                sha256,
                signer,
            } => format!(
                "Download \"{file_name}\" from {url}, check that its SHA-256 is {sha256} and that its publisher signature names {signer}"
            ),
            Action::RunInstaller {
                name,
                file_name,
                args,
                ..
            } => format!(
                "Install {name}. Runs with administrator rights: \"{file_name}\" {}",
                args.join(" ")
            ),
            Action::StartEngine { name, wait_seconds } => {
                format!("Start {name} and wait up to {wait_seconds} seconds for it to answer")
            }
            Action::Restart { why } => format!("Restart the computer. {why}"),
            Action::Instructions { text } => text.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepReport {
    pub engine_id: String,
    pub name: String,
    pub state: EngineState,
    pub version: String,
    pub plan: Vec<Action>,
    pub plan_text: Vec<String>,
    pub licence_url: String,
    pub licence_note: String,
    pub needs_terms: bool,
}

// ---------------------------------------------------------------- secrets

pub(crate) const REF_HELP: &str = "this field takes a reference (secret:<name>, env:<NAME> or file:<path>), never the value itself";

pub fn valid_id(text: &str) -> bool {
    let mut chars = text.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    first_ok
        && text.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn valid_secret_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 96
        && !text.starts_with('.')
        && !text.contains("..")
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

fn valid_env_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Where a credential lives. Config and answers hold these, never a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretRef {
    Store(String),
    Env(String),
    File(PathBuf),
}

impl SecretRef {
    /// The error never repeats the input: it may be a pasted secret.
    pub fn parse(text: &str) -> Result<SecretRef, String> {
        if let Some(name) = text.strip_prefix("secret:") {
            if valid_secret_name(name) {
                return Ok(SecretRef::Store(name.to_string()));
            }
        } else if let Some(name) = text.strip_prefix("env:") {
            if valid_env_name(name) {
                return Ok(SecretRef::Env(name.to_string()));
            }
        } else if let Some(path) = text.strip_prefix("file:")
            && !path.is_empty()
        {
            return Ok(SecretRef::File(PathBuf::from(path)));
        }
        Err(REF_HELP.to_string())
    }
}

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretRef::Store(name) => write!(f, "secret:{name}"),
            SecretRef::Env(name) => write!(f, "env:{name}"),
            SecretRef::File(path) => write!(f, "file:{}", path.display()),
        }
    }
}

/// A credential in memory. It cannot be printed, logged or serialised.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: String) -> SecretValue {
        SecretValue(value.trim().to_string())
    }

    pub fn expose(&self) -> &str {
        self.0.trim()
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    /// Eight hex characters that identify the value without revealing it.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.expose().as_bytes());
        digest.iter().take(4).map(|b| format!("{b:02x}")).collect()
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(***)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionKind {
    Runtime,
    Forge,
}

impl OptionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OptionKind::Runtime => "runtime",
            OptionKind::Forge => "forge",
        }
    }
}

/// What a live test of a credential found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ProbeOutcome {
    Proven {
        identity: String,
        reach: Vec<String>,
        note: String,
    },
    /// Stored, but this version has no way to test it.
    Unproven { reason: String },
    /// The provider refused the credential.
    Rejected { reason: String },
    /// The provider could not be reached, so nothing is known.
    Unreachable { reason: String },
}

impl ProbeOutcome {
    pub(crate) fn storable(&self) -> bool {
        match self {
            ProbeOutcome::Proven { .. } | ProbeOutcome::Unproven { .. } => true,
            ProbeOutcome::Rejected { .. } | ProbeOutcome::Unreachable { .. } => false,
        }
    }

    pub fn sentence(&self) -> String {
        match self {
            ProbeOutcome::Proven {
                identity,
                reach,
                note,
            } => {
                let mut text = String::from("Accepted by the provider");
                if !identity.is_empty() {
                    text.push_str(&format!(" as {identity}"));
                }
                if !reach.is_empty() {
                    let shown: Vec<&str> = reach.iter().take(6).map(String::as_str).collect();
                    let more = reach.len().saturating_sub(shown.len());
                    text.push_str(&format!(". Can use: {}", shown.join(", ")));
                    if more > 0 {
                        text.push_str(&format!(" and {more} more"));
                    }
                }
                if !note.is_empty() {
                    text.push_str(&format!(". {note}"));
                }
                text.push('.');
                text
            }
            ProbeOutcome::Unproven { reason }
            | ProbeOutcome::Rejected { reason }
            | ProbeOutcome::Unreachable { reason } => reason.clone(),
        }
    }
}

// ---------------------------------------------------------------- answers

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InstanceAnswers {
    pub name: String,
    pub listen: String,
    pub start_at_login: bool,
    pub parallel_steps: u8,
}

impl Default for InstanceAnswers {
    fn default() -> Self {
        InstanceAnswers {
            name: "home".to_string(),
            listen: "127.0.0.1:7700".to_string(),
            start_at_login: true,
            parallel_steps: 4,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DependencyAnswers {
    /// Lets an unattended run install a missing dependency.
    pub install_missing: bool,
    pub accept_terms: bool,
}

/// One AI provider account or one code host.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AccountAnswers {
    pub id: String,
    /// The id of a row in the provider catalogue.
    pub option: String,
    pub accept_terms: bool,
    /// A reference, never a value.
    #[serde(alias = "api_key", alias = "token")]
    pub secret: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunnerAnswers {
    pub capacity: u8,
}

impl Default for RunnerAnswers {
    fn default() -> Self {
        RunnerAnswers { capacity: 8 }
    }
}

/// "Make it yours" (3.7). None of it changes the work or the computer; it is
/// written to `personal.toml` and nowhere else. The name is for greeting only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LookAnswers {
    /// Up to 40 characters, or nothing. Never kept in the progress file.
    pub name: String,
    pub colours: String,
    /// One of `choices_of("look.light")`.
    pub light: String,
    /// One of `choices_of("look.typefaces")`.
    pub typefaces: String,
    /// One of `choices_of("look.text_size")`.
    pub text_size: String,
}

impl Default for LookAnswers {
    fn default() -> Self {
        let defaults = config::Personal::defaults();
        LookAnswers {
            name: String::new(),
            colours: defaults.look.colours,
            light: defaults.look.light.as_str().to_string(),
            typefaces: defaults.look.typefaces.as_str().to_string(),
            text_size: defaults.look.text_size.as_str().to_string(),
        }
    }
}

/// The model each effort uses. Left out: the configuration's own default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileAnswers {
    pub small: Option<String>,
    pub standard: Option<String>,
    pub large: Option<String>,
    pub reviewer: Option<String>,
}

impl ProfileAnswers {
    /// The efforts that have an answer, in the fixed order of their names.
    pub fn given(&self) -> Vec<(&'static str, &str)> {
        [
            ("large", &self.large),
            ("reviewer", &self.reviewer),
            ("small", &self.small),
            ("standard", &self.standard),
        ]
        .into_iter()
        .filter_map(|(name, model)| model.as_deref().map(|model| (name, model)))
        .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProveAnswers {
    pub live_run: bool,
}

/// Where things go on this computer. An empty text means the default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FolderAnswers {
    /// Where the application is installed.
    pub install: String,
    /// Where new projects are put, one folder each.
    pub projects: String,
    /// Folders that already hold a project.
    pub repositories: Vec<String>,
}

/// The most repository folders one setup takes.
pub(crate) const MAX_REPOSITORIES: usize = 50;

/// What is wrong with a folder as text, before the machine is looked at.
pub(crate) fn folder_text_problem(text: &str) -> Option<&'static str> {
    if text.len() > 240 || text.chars().any(char::is_control) {
        Some("the folder is too long or has characters a folder cannot have")
    } else if text.starts_with(r"\\") || text.starts_with("//") {
        Some("choose a folder on this computer, not on the network")
    } else if !Path::new(text).is_absolute() {
        Some("write the whole folder, starting from the drive")
    } else if Path::new(text)
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        Some("write the folder without \"..\" in it")
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectAnswers {
    pub url: String,
}

/// Every answer setup needs. The wizard, the answers file and `--defaults`
/// all produce one of these, so all three drive the same steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Answers {
    pub schema: u32,
    pub folders: FolderAnswers,
    pub instance: InstanceAnswers,
    pub dependencies: DependencyAnswers,
    pub runtime_account: Vec<AccountAnswers>,
    pub forge: Vec<AccountAnswers>,
    pub runner: RunnerAnswers,
    pub profiles: ProfileAnswers,
    pub look: LookAnswers,
    pub prove: ProveAnswers,
    pub project: ProjectAnswers,
}

impl Default for Answers {
    fn default() -> Self {
        Answers {
            schema: SCHEMA,
            folders: FolderAnswers::default(),
            instance: InstanceAnswers::default(),
            dependencies: DependencyAnswers::default(),
            runtime_account: Vec::new(),
            forge: Vec::new(),
            runner: RunnerAnswers::default(),
            profiles: ProfileAnswers::default(),
            look: LookAnswers::default(),
            prove: ProveAnswers::default(),
            project: ProjectAnswers::default(),
        }
    }
}

fn plain_text(text: &str, max: usize) -> bool {
    text.len() <= max && !text.chars().any(char::is_control)
}

/// True when an address carries a password or a token in front of the host,
/// as in `https://name:token@host/...`. The bare user of an `ssh://` address
/// is not one.
fn holds_sign_in(address: &str) -> bool {
    let Some((scheme, rest)) = address.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    authority
        .rsplit_once('@')
        .is_some_and(|(user, _)| web || user.contains(':'))
}

/// The words a one-of key of `personal.toml` accepts, from its one definition.
fn choices_of(path: &str) -> &'static [&'static str] {
    for def in config::PERSONAL_KEYS {
        if let (true, config::Ty::OneOf(list)) = (def.path == path, &def.ty) {
            return list;
        }
    }
    &[]
}

impl Answers {
    pub fn accounts(&self, kind: OptionKind) -> &Vec<AccountAnswers> {
        match kind {
            OptionKind::Runtime => &self.runtime_account,
            OptionKind::Forge => &self.forge,
        }
    }

    pub(crate) fn accounts_mut(&mut self, kind: OptionKind) -> &mut Vec<AccountAnswers> {
        match kind {
            OptionKind::Runtime => &mut self.runtime_account,
            OptionKind::Forge => &mut self.forge,
        }
    }

    /// Everything wrong with these answers, in words a person can act on.
    /// No message repeats a value that could be a secret.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.schema > SCHEMA {
            if let Err(e) = check_schema("The answers file", self.schema) {
                out.push(e);
            }
        } else if self.schema != SCHEMA {
            out.push(format!("schema must be {SCHEMA}"));
        }
        for (what, text) in [
            ("where to install", &self.folders.install),
            ("projects folder", &self.folders.projects),
        ] {
            if let Some(problem) = Some(text)
                .filter(|text| !text.is_empty())
                .and_then(|text| folder_text_problem(text))
            {
                out.push(format!("{what}: {problem}"));
            }
        }
        if self.folders.repositories.len() > MAX_REPOSITORIES {
            out.push(format!(
                "projects you already have: setup takes up to {MAX_REPOSITORIES}; add the rest in the app"
            ));
        }
        for (index, text) in self.folders.repositories.iter().enumerate() {
            if let Some(problem) = folder_text_problem(text) {
                out.push(format!("project folder {}: {problem}", index + 1));
            }
        }
        if !valid_id(&self.instance.name) {
            out.push(
                "instance name: use 1 to 32 lower-case letters, digits or hyphens, starting with a letter"
                    .to_string(),
            );
        }
        match self.instance.listen.parse::<SocketAddr>() {
            Ok(addr) if addr.ip().is_loopback() => {}
            Ok(_) => out.push(
                "listen address: this version only listens on this machine (127.0.0.1)".to_string(),
            ),
            Err(_) => out.push("listen address: write it as 127.0.0.1:7700".to_string()),
        }
        if !(1..=16).contains(&self.instance.parallel_steps) {
            out.push("parallel agent steps: choose 1 to 16".to_string());
        }
        if !(1..=64).contains(&self.runner.capacity) {
            out.push("runner capacity: choose 1 to 64".to_string());
        }
        out.extend(self.look_problems());
        out.extend(self.profile_problems());
        if !plain_text(&self.project.url, 500) {
            out.push(
                "first project: the address is too long or has control characters".to_string(),
            );
        }
        if holds_sign_in(&self.project.url) {
            out.push(
                "first project: the address has a password or token in it; take out everything from after the two slashes up to the @"
                    .to_string(),
            );
        }
        for kind in [OptionKind::Runtime, OptionKind::Forge] {
            let list = self.accounts(kind);
            for (index, account) in list.iter().enumerate() {
                let place = format!("{} account {}", kind.as_str(), index + 1);
                if !valid_id(&account.id) {
                    out.push(format!(
                        "{place}: id must be 1 to 32 lower-case letters, digits or hyphens"
                    ));
                }
                if list.iter().filter(|other| other.id == account.id).count() > 1 {
                    out.push(format!("{place}: another account has the same id"));
                }
                let reserved = match kind {
                    OptionKind::Runtime => "scripted",
                    OptionKind::Forge => "local",
                };
                if account.id == reserved {
                    out.push(format!(
                        "{place}: \"{reserved}\" is always there; use another id"
                    ));
                }
                if account.option.is_empty() {
                    out.push(format!("{place}: option is missing"));
                }
                if SecretRef::parse(&account.secret).is_err() {
                    out.push(format!("{place}: {REF_HELP}"));
                }
            }
        }
        out
    }

    fn look_problems(&self) -> Vec<String> {
        let look = &self.look;
        let mut out = Vec::new();
        if look.name.chars().count() > 40 || look.name.chars().any(char::is_control) {
            out.push("name: use up to 40 characters, or leave it empty".to_string());
        }
        if !valid_id(&look.colours) {
            out.push("colours: use the name of a colour set, such as pink-and-cream".to_string());
        }
        for (what, value, allowed) in [
            ("light", &look.light, choices_of("look.light")),
            ("typefaces", &look.typefaces, choices_of("look.typefaces")),
            ("text size", &look.text_size, choices_of("look.text_size")),
        ] {
            if !allowed.contains(&value.as_str()) {
                out.push(format!("{what}: choose one of {}", allowed.join(", ")));
            }
        }
        out
    }

    fn profile_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (name, model) in self.profiles.given() {
            if model.is_empty() || !plain_text(model, 100) {
                out.push(format!(
                    "profiles.{name}: use a model name of 1 to 100 characters"
                ));
            }
        }
        if self.runtime_account.is_empty() && !self.profiles.given().is_empty() {
            out.push("profiles: a model needs an AI account to run on; add one first".to_string());
        }
        if self.prove.live_run && self.runtime_account.is_empty() {
            out.push("prove.live_run: a live run needs an AI account; add one first".to_string());
        }
        out
    }
}

// ---------------------------------------------------------------- state

/// What setup remembers between runs: the answers and how each step went. It
/// never holds a secret value, a date or a network reply. It lives in the state
/// folder, outside the application folder (rule 8).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(default = "first_schema")]
    pub schema: u32,
    pub answers: Answers,
    pub steps: Vec<StepRecord>,
    pub dependency: Option<DepReport>,
    pub resume_pending: bool,
    /// Folders about to be made before the manifest that will list them exists.
    pub folders_to_record: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        State::new(Answers::default())
    }
}

impl State {
    pub fn new(answers: Answers) -> State {
        State {
            schema: SCHEMA,
            answers,
            steps: StepId::ALL
                .into_iter()
                .map(|id| StepRecord {
                    id,
                    status: StepStatus::Pending,
                    checks: Vec::new(),
                })
                .collect(),
            dependency: None,
            resume_pending: false,
            folders_to_record: Vec::new(),
        }
    }

    pub fn status(&self, id: StepId) -> StepStatus {
        self.steps
            .iter()
            .find(|record| record.id == id)
            .map_or(StepStatus::Pending, |record| record.status)
    }

    fn record(&mut self, id: StepId, status: StepStatus, checks: Vec<Check>) {
        match self.steps.iter_mut().find(|record| record.id == id) {
            Some(record) => {
                record.status = status;
                record.checks = checks;
            }
            None => self.steps.push(StepRecord { id, status, checks }),
        }
    }

    /// A step is done unless one of its checks failed.
    pub(crate) fn finish_step(&mut self, id: StepId, checks: Vec<Check>) -> StepStatus {
        let failed = checks.iter().any(|check| check.verdict == Verdict::Fail);
        let status = if failed {
            StepStatus::Failed
        } else {
            StepStatus::Done
        };
        self.record(id, status, checks);
        status
    }

    pub fn skip_step(&mut self, id: StepId) {
        self.record(id, StepStatus::Skipped, Vec::new());
    }

    /// Takes over what an earlier run found for the steps this one has no
    /// result for yet.
    pub(crate) fn keep_results(&mut self, saved: State) {
        for record in saved.steps {
            if record.status != StepStatus::Pending && self.status(record.id) == StepStatus::Pending
            {
                self.record(record.id, record.status, record.checks);
            }
        }
        if self.dependency.is_none() {
            self.dependency = saved.dependency;
        }
    }

    /// Puts every step after `id` back to not done.
    pub(crate) fn forget_after(&mut self, id: StepId) {
        for later in StepId::ALL
            .into_iter()
            .skip_while(|step| *step != id)
            .skip(1)
        {
            self.record(later, StepStatus::Pending, Vec::new());
        }
    }

    /// Keeps the answers and forgets the results, so every check runs again.
    pub fn reset_results(&mut self) {
        let answers = self.answers.clone();
        let pending = std::mem::take(&mut self.folders_to_record);
        *self = State::new(answers);
        self.folders_to_record = pending;
    }

    /// Reads the saved progress. None if there is none; an error, in plain
    /// words, if it cannot be read or comes from a newer release.
    pub fn load(host: &Host) -> Result<Option<State>, String> {
        let path = host.state_path();
        let text = match host.read_text(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut state: State = parse_file("The saved progress", &text)?;
        check_schema("The saved progress", state.schema)?;
        let known = std::mem::take(&mut state.steps);
        state.steps = StepId::ALL
            .into_iter()
            .map(|id| {
                known
                    .iter()
                    .find(|record| record.id == id)
                    .cloned()
                    .unwrap_or(StepRecord {
                        id,
                        status: StepStatus::Pending,
                        checks: Vec::new(),
                    })
            })
            .collect();
        Ok(Some(state))
    }

    /// Only references are saved, and a credential that is in the store already
    /// keeps the name it has there, so an answers file read again changes
    /// nothing. A file or variable that now holds something else stays named:
    /// a run resumed from this progress has to read it.
    fn keep_references(&mut self, host: &Host) {
        let before = State::load(host).ok().flatten();
        let store = SecretStore::at(host, &host.instance_dir(&self.answers.instance.name));
        for kind in [OptionKind::Runtime, OptionKind::Forge] {
            for account in self.answers.accounts_mut(kind) {
                let Ok(reference) = SecretRef::parse(&account.secret) else {
                    // Not a reference: it may be the secret itself.
                    account.secret.clear();
                    continue;
                };
                if matches!(reference, SecretRef::Store(_)) {
                    continue;
                }
                let stored = before
                    .iter()
                    .flat_map(|state| state.answers.accounts(kind))
                    .find(|old| old.id == account.id && old.option == account.option)
                    .and_then(|old| match SecretRef::parse(&old.secret) {
                        Ok(SecretRef::Store(name)) => Some((name, &old.secret)),
                        Ok(SecretRef::Env(_) | SecretRef::File(_)) | Err(_) => None,
                    });
                if let Some((name, secret)) = stored
                    && let (Ok(held), Ok(named)) =
                        (store.read(&name), resolve(host, &reference, &store))
                    && held.expose() == named.expose()
                {
                    account.secret.clone_from(secret);
                }
            }
        }
    }

    /// Writes the progress to the state folder, which is made if need be.
    /// That folder and the data folder around it are setup's own: uninstall
    /// removes them when they are empty, so they need no entry in the manifest
    /// (which lives in the application folder, not made yet at this point).
    pub fn save(&self, host: &Host) -> io::Result<()> {
        // The name is for greeting and lives only in personal.toml (A28).
        let mut kept = self.clone();
        kept.answers.look.name.clear();
        kept.keep_references(host);
        if holds_sign_in(&kept.answers.project.url) {
            kept.answers.project.url.clear();
        }
        let text = serde_json::to_string_pretty(&kept)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        host.make_dirs(&host.state_dir())?;
        host.write_if_different(&host.state_path(), (text + "\n").as_bytes())
            .map(|_| ())
    }
}

/// Reads a JSON file. The message names the file and the place, never what is
/// in it: a file may hold something that must not be repeated.
pub(crate) fn parse_file<T: serde::de::DeserializeOwned>(
    what: &str,
    text: &str,
) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| {
        format!(
            "{what} cannot be read (line {}, column {}).",
            e.line(),
            e.column()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_answers_are_valid() {
        assert_eq!(Answers::default().problems(), Vec::<String>::new());
    }

    #[test]
    fn references_parse_and_print_the_same() {
        for text in [
            "secret:runtime.main.api_key",
            "env:MANDALIA_KEY",
            "file:/run/secrets/t",
        ] {
            assert_eq!(SecretRef::parse(text).unwrap().to_string(), text);
        }
        for text in ["", "plain", "secret:", "secret:../x", "env:1BAD", "file:"] {
            assert!(SecretRef::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_secret_value_never_prints() {
        let value = SecretValue::new("sk-canary-0123456789".to_string());
        assert_eq!(format!("{value:?}"), "SecretValue(***)");
        assert_eq!(value.fingerprint().len(), 8);
        assert!(!"sk-canary-0123456789".contains(&value.fingerprint()));
    }

    #[test]
    fn remote_listen_addresses_are_refused() {
        let mut answers = Answers::default();
        answers.instance.listen = "0.0.0.0:7700".to_string();
        assert_eq!(answers.problems().len(), 1);
    }

    #[test]
    fn a_failed_check_fails_the_step() {
        let mut state = State::default();
        let pass = Check::new("a", "A", Verdict::Pass, "");
        let fail = Check::new("b", "B", Verdict::Fail, "");
        let unavailable = Check::new("c", "C", Verdict::NotAvailable, "");
        assert_eq!(
            state.finish_step(StepId::Preflight, vec![pass.clone(), unavailable]),
            StepStatus::Done
        );
        assert_eq!(
            state.finish_step(StepId::Preflight, vec![pass, fail]),
            StepStatus::Failed
        );
    }
}
