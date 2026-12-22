//! What does the work: the real adapters the engine calls, the worker (the one built into
//! `serve` and the one `runner` starts) and the `step` command the worker starts inside a
//! step's container.

use crate::args::Args;
use crate::failure::Failure;
use crate::offline::{self, LOCAL_FORGE};
use crate::serve::{STOP_WAIT, ended_by, stop_flag};
use crate::settings_cmd;
use adapters::containers::engine_target;
use adapters::credential::variable_of;
use adapters::forge_local::LocalForge;
use adapters::host::{LocalHost, Programs};
use adapters::leak::{Secret, Secrets, Sought};
use adapters::repos::{Repos, Source};
use adapters::runtime_claude::{ClaudeCode, SignIn};
use adapters::runtime_scripted::{PracticeMeters, play_command};
use adapters::sign_in::{self, AccountMeters, SignIns};
use adapters::workspace::Workspaces;
use api::{CodeFrom, CopyCode};
use config::Config;
use config::{Auth, ForgeKind, RuntimeKind};
use domain::names::PRODUCT;
use domain::policy::Timeouts;
use domain::types::{AccountId, ForgeId, ProjectId};
use engine::{AdapterError, Adapters};
use runner::{
    AccountRuntime, Credentials, DataRoot, Held, ImageId, Runner, Runtimes, ScriptedRuntime,
    given_credential,
};
use setup::host::Host;
use setup::model::SecretRef;
use setup::secrets::{SecretStore, resolve};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The longest one run of git may take.
const GIT_LIMIT: Duration = Duration::from_secs(600);
/// Memory and processor share for each unit of a step's weight.
const MEMORY_PER_WEIGHT: u64 = 1 << 30;
const CPU_PER_WEIGHT: usize = 1000;

fn repos(data: &Path) -> Repos {
    Repos::new(data, GIT_LIMIT)
}

/// The data folder as a full path: git and the container engine are given it.
pub(crate) fn full_path(data: &Path) -> Result<PathBuf, Failure> {
    std::path::absolute(data).map_err(|_| Failure::from("the data folder cannot be found"))
}

/// What the engine calls: the code host in the data folder, this computer and the meters of
/// the practice accounts. A code host service is not connected in this version.
pub(crate) fn adapters(config: &Config, data: &Path, sign_ins: Option<Arc<SignIns>>) -> Adapters {
    let mut all = offline::adapters(config);
    let local = Arc::new(LocalForge::new(repos(data)));
    let named = config
        .forge
        .iter()
        .filter(|f| f.kind == ForgeKind::Local)
        .map(|f| f.id.as_str())
        .chain([LOCAL_FORGE]);
    for id in named.filter_map(|id| ForgeId::parse(id).ok()) {
        all.forges.insert(id, local.clone());
    }
    // The engine salvages unpushed commits when it removes a workspace.
    let workspaces = Workspaces::new(repos(data)).looking_for(keys(data.to_path_buf()));
    let local_host = LocalHost::new(workspaces);
    all.host = Arc::new(local_host.with_programs(Programs {
        data_root: data.to_path_buf(),
        rows: declared_programs(),
        test_server: None,
    }));
    let accounts = config
        .runtime_account
        .iter()
        .filter(|a| a.runtime == RuntimeKind::Scripted)
        .filter_map(|a| AccountId::parse(&a.id).ok())
        .collect();
    let practice = PracticeMeters { accounts };
    all.runtime = match sign_ins {
        Some(sign_ins) => Arc::new(AccountMeters { practice, sign_ins }),
        None => Arc::new(practice),
    };
    all
}

/// Every account's key as the settings of `data` have it now: none of them may be in work
/// that is kept.
fn keys(data: PathBuf) -> Secrets {
    Arc::new(move || {
        let Ok(config) = settings_cmd::effective_or_default(&data.join("config.toml")) else {
            return Sought::unreadable();
        };
        let ids = config.runtime_account.iter().map(|a| &a.id);
        let accounts: Vec<AccountId> = ids.filter_map(|id| AccountId::parse(id).ok()).collect();
        let keys = accounts.iter().filter_map(|account| {
            let found = held(&data, account).ok()??;
            Some(Secret {
                value: found.value,
                name: format!("the key of the AI account {account}"),
            })
        });
        let shapes = sign_in::token_shapes(&data, &accounts);
        Sought::new(keys, shapes.iter().map(String::as_str))
    })
}

/// The one set of sign-ins of this kernel, shared by its meters and its interface. `None`:
/// the settings give nowhere to run one.
pub(crate) fn sign_ins(config: &Config, data: &Path) -> Option<Arc<SignIns>> {
    let sign_ins = SignIns::new(crate::sign_in::place(config, data).ok()?);
    for account in crate::sign_in::accounts(config) {
        sign_ins.follow(&account);
    }
    Some(Arc::new(sign_ins))
}

/// Lock files that a killed run left in the saved code would stop the next merge.
pub(crate) fn clear_stale_locks(data: &Path) -> Result<(), Failure> {
    repos(data)
        .clear_stale_locks()
        .map_err(|_| Failure::from("the saved code in the data folder could not be tidied"))
}

/// A sentence for the person about why the code was not copied.
fn not_copied(why: &str) -> String {
    if why.starts_with("that folder has no saved history") {
        "That folder has no saved history yet, so it cannot be added.".to_string()
    } else {
        "The code of that project could not be copied. Check the folder or the address and \
         try again."
            .to_string()
    }
}

/// Copies a new project's code into the data folder. A copy that is in the way belongs to no
/// project (the kernel chose a free name): it is put aside, never deleted.
fn copy(data: &Path, project: &ProjectId, from: CodeFrom<'_>) -> Result<(), String> {
    let repos = repos(data);
    let bare = repos.bare(project);
    if bare.exists() {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let aside = bare.with_file_name(format!(".old-{project}-{at}"));
        std::fs::rename(&bare, aside)
            .map_err(|_| "The data folder could not be written.".to_string())?;
    }
    let source = match from {
        CodeFrom::Folder(folder) => Source::Folder(folder.to_path_buf()),
        CodeFrom::Address(address) => Source::Address(address.to_string()),
    };
    match repos.import(project, &source) {
        Ok(_) => Ok(()),
        Err(
            AdapterError::Refused(why)
            | AdapterError::Unavailable(why)
            | AdapterError::CredentialRefused(why),
        ) => Err(not_copied(&why)),
    }
}

pub(crate) fn copy_code(data: PathBuf) -> CopyCode {
    Arc::new(move |project, from| copy(&data, project, from))
}

/// The programs this release declares. A catalogue that does not load declares none, and
/// `serve` says why when it starts.
pub(crate) fn declared_programs() -> Vec<providers::Program> {
    let catalogue = providers::Catalogue::load().ok();
    let adapters = catalogue.into_iter().flat_map(|c| c.adapters);
    adapters.filter_map(|a| a.program).collect()
}

/// The accounts of the settings, each with how its steps are run, and the scripts the
/// practice agent plays.
fn runtimes(config: &Config) -> Runtimes {
    let practice = match &config.runner.builtin.scripts {
        Some(folder) => ScriptedRuntime::from_folder(PathBuf::from(folder)),
        None => ScriptedRuntime::default(),
    };
    let mut accounts = BTreeMap::from([(AccountId::scripted(), AccountRuntime::Practice)]);
    for account in &config.runtime_account {
        let Ok(id) = AccountId::parse(&account.id) else {
            continue;
        };
        let runtime = match account.runtime {
            RuntimeKind::Scripted => AccountRuntime::Practice,
            RuntimeKind::ClaudeCode => AccountRuntime::Program(Box::new(ClaudeCode {
                sign_in: if account.auth == Some(Auth::Subscription) {
                    SignIn::Subscription
                } else {
                    SignIn::ApiKey
                },
            })),
        };
        accounts.insert(id, runtime);
    }
    Runtimes {
        practice,
        accounts: Some(accounts),
        programs: declared_programs(),
    }
}

/// The file whose lock is held by the one worker of a data folder.
const WORKER_LOCK: &str = "worker.lock";

/// Takes the data folder for one worker, for as long as the file is kept: two workers would
/// tidy away each other's files. The system lets go of it when the process ends, however it
/// ends. None when another worker has it, or the folder cannot be written.
pub(crate) fn hold_data(data: &Path) -> Option<File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join(WORKER_LOCK))
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Looks up the credential of an account as the settings of `data` have it now, so that a
/// replaced one reaches the next step.
pub(crate) fn credentials(data: PathBuf) -> Credentials {
    Arc::new(move |account| held(&data, account))
}

fn held(data: &Path, account: &AccountId) -> Result<Option<Held>, String> {
    let config = settings_cmd::effective_or_default(&data.join("config.toml"))
        .map_err(|_| "the settings cannot be read".to_string())?;
    let Some(found) = config
        .runtime_account
        .iter()
        .find(|a| a.id == account.to_string())
    else {
        return Err(format!("the settings have no account {account}"));
    };
    if found.runtime == RuntimeKind::Scripted {
        return Ok(None);
    }
    // The program's own sign-in is a folder, mounted by the runner: no value to hand over.
    if found.auth == Some(Auth::Subscription) {
        return Ok(None);
    }
    let unsupported = || format!("the sign-in of account {account} cannot be handed to a step");
    let mode = found.auth.ok_or_else(unsupported)?;
    let variable = variable_of(found.runtime.as_str(), mode.as_str()).ok_or_else(unsupported)?;
    let reference = found.api_key.as_ref().ok_or_else(unsupported)?;
    let host = Host::sandbox(data);
    let value = resolve(
        &host,
        &SecretRef::parse(reference)?,
        &SecretStore::at(&host, data),
    )?;
    Ok(Some(Held {
        variable,
        value: value.expose().trim().to_string(),
    }))
}

/// What one worker is told that is not in the settings.
pub(crate) struct Identity {
    pub kernel: wire::Target,
    pub token: String,
    /// The name on its containers. Two workers on one computer never share it: each removes
    /// the containers of its own name that nobody holds.
    pub instance: String,
    /// True for a worker with a data folder of its own, which fetches the code over git.
    pub own_code: bool,
    /// How it looks up the credential of an account; `None` for a worker that holds none.
    pub credentials: Option<Credentials>,
}

/// A worker on the data folder `data`, or why there can be none.
pub(crate) fn worker(config: &Config, data: &Path, identity: Identity) -> Result<Runner, String> {
    let builtin = &config.runner.builtin;
    let image = builtin
        .step_image
        .as_deref()
        .ok_or("the settings name no image for steps (runner.builtin.step_image)")?;
    let engine_data = match &builtin.data_volume {
        Some(volume) => DataRoot::Volume(volume.clone()),
        None => DataRoot::HostFolder(data.display().to_string()),
    };
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    // A step weighs at most two, and the engine refuses more than the computer has.
    let cpu = (processors * CPU_PER_WEIGHT / 2).min(CPU_PER_WEIGHT);
    let timing = Timeouts::default();
    let millis =
        |span: domain::time::Span| Duration::from_millis(u64::try_from(span.millis()).unwrap_or(0));
    let told = runner::Config {
        kernel: identity.kernel,
        token: identity.token,
        labels: builtin.labels.clone(),
        capacity: builtin.capacity,
        data_root: data.to_path_buf(),
        own_code: identity.own_code,
        engine_data,
        engine: engine_target(&builtin.engine_socket),
        instance: identity.instance,
        step_image: ImageId::parse(image).map_err(|e| e.to_string())?,
        launcher: Some(format!("/usr/local/bin/{PRODUCT}")),
        memory_per_weight: MEMORY_PER_WEIGHT,
        cpu_millis_per_weight: u32::try_from(cpu).unwrap_or(1000),
        heartbeat: millis(timing.heartbeat),
        // Longer than a lease, so that asking about a leftover does not keep it alive.
        collect_every: millis(timing.lease_ttl) + Duration::from_secs(30),
        claim_wait: Duration::from_secs(10),
        retry_first: Duration::from_millis(500),
        retry_most: Duration::from_secs(10),
        git_limit: GIT_LIMIT,
        credentials: identity.credentials,
    };
    Runner::new(told, runtimes(config)).map_err(|e| e.to_string())
}

/// `host:port` of a kernel's address for workers.
fn kernel_at(text: &str) -> Result<wire::Target, Failure> {
    let wrong = || Failure::from("--kernel is an address and a port, like 10.0.0.2:7701");
    let (host, port) = text.rsplit_once(':').ok_or_else(wrong)?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return Err(wrong());
    }
    Ok(wire::Target::http(host, port.parse().map_err(|_| wrong())?))
}

/// `runner`: a worker of its own, until it is told to stop.
pub(crate) fn run_worker(mut args: Args, data: &Path) -> Result<u8, Failure> {
    let needed =
        |what: &str| Failure::from(format!("{what} is needed. See: {PRODUCT} help runner"));
    let kernel = args.option("--kernel")?.ok_or_else(|| needed("--kernel"))?;
    let file = args
        .option("--token-file")?
        .ok_or_else(|| needed("--token-file"))?;
    let name = args
        .option("--name")?
        .unwrap_or_else(|| "remote".to_string());
    args.done()?;
    let data = full_path(data)?;
    // The program's records: its own worker is the one that works there.
    if data.join("db").exists() {
        return Err(Failure::refused(
            "That data folder belongs to the program itself. Give this worker a folder of its \
             own with --data-root.",
        ));
    }
    let told = stop_flag()?;
    std::fs::create_dir_all(&data)
        .map_err(|_| Failure::from("the data folder could not be written"))?;
    let config = settings_cmd::effective_or_default(&data.join("config.toml"))?;
    let token = std::fs::read_to_string(file)
        .map_err(|_| Failure::from("the token file cannot be read"))?;
    if token.trim().is_empty() {
        return Err(Failure::refused("the token file is empty"));
    }
    let identity = Identity {
        kernel: kernel_at(&kernel)?,
        token: token.trim().to_string(),
        instance: format!("{}-{name}", config.instance.name),
        own_code: true,
        // The credentials stay on the computer of the program itself.
        credentials: None,
    };
    // Two workers on one folder would tidy away each other's files.
    let _held = hold_data(&data).ok_or_else(|| {
        Failure::refused("Another worker already works in this data folder. Stop that one first.")
    })?;
    clear_stale_locks(&data)?;
    let worker = worker(&config, &data, identity).map_err(Failure::refused)?;
    let stop = Arc::clone(&told);
    let thread = std::thread::spawn(move || worker.run(&stop));
    while !told.load(Ordering::SeqCst) && !thread.is_finished() {
        std::thread::sleep(Duration::from_millis(50));
    }
    if !told.load(Ordering::SeqCst) {
        return Err(Failure::from("the worker stopped by itself"));
    }
    // A step still running is given up; the kernel gives it out again.
    ended_by(thread, Instant::now() + STOP_WAIT);
    Ok(0)
}

/// `step play FILE`: plays the practice script the worker put in the step's input folder.
pub(crate) fn step_play(file: &str) -> Result<u8, Failure> {
    let command = play_command(Path::new(file)).map_err(Failure::from)?;
    let (program, rest) = command
        .split_first()
        .ok_or_else(|| Failure::from("the practice script is empty"))?;
    let mut run = std::process::Command::new(program);
    run.args(rest);
    if let Some((variable, value)) = given_credential().map_err(Failure::from)? {
        run.env(variable, value);
    }
    let unstarted = || Failure::from("the practice script could not be started");
    // The script takes this program's place, so that ending the step ends it too.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let _ = run.exec();
        Err(unstarted())
    }
    #[cfg(not(unix))]
    {
        let done = run.status().map_err(|_| unstarted())?;
        Ok(u8::try_from(done.code().unwrap_or(1)).unwrap_or(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_of_a_kernel_is_a_host_and_a_port() {
        assert!(kernel_at("kernel:7701").is_ok());
        assert!(kernel_at("[::1]:7701").is_ok());
        for bad in ["kernel", ":7701", "kernel:x", "kernel:99999"] {
            assert!(kernel_at(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_credential_of_an_account_is_read_from_the_store_as_it_is_now() {
        let data = std::env::temp_dir().join(format!("cli-held-{}", std::process::id()));
        std::fs::create_dir_all(data.join("secrets")).unwrap();
        std::fs::write(
            data.join("config.toml"),
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"anthropic\"\n\
             auth = \"api_key\"\napi_key = \"secret:runtime.main.api_key\"\n",
        )
        .unwrap();
        let account = AccountId::parse("main").unwrap();
        let file = data.join("secrets/runtime.main.api_key");
        assert!(held(&data, &account).is_err(), "nothing is stored yet");
        for value in ["canary-first-000", "canary-second-111"] {
            std::fs::write(&file, format!("{value}\n")).unwrap();
            let found = held(&data, &account).unwrap().unwrap();
            assert_eq!(found.value, value);
            assert_eq!(found.variable, "ANTHROPIC_API_KEY");
        }
        assert!(held(&data, &AccountId::parse("other").unwrap()).is_err());
        std::fs::write(
            data.join("config.toml"),
            "[[runtime_account]]\nid = \"practice\"\nruntime = \"scripted\"\n\
             [[runtime_account]]\nid = \"plan\"\nruntime = \"claude-code\"\nprovider = \"anthropic\"\n\
             auth = \"subscription\"\n",
        )
        .unwrap();
        let practice = held(&data, &AccountId::parse("practice").unwrap());
        assert!(practice.unwrap().is_none(), "another account's value");
        let plan = held(&data, &AccountId::parse("plan").unwrap());
        assert!(
            plan.unwrap().is_none(),
            "a sign-in is never handed over as a value"
        );
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_worker_without_an_image_says_so() {
        let identity = Identity {
            kernel: kernel_at("127.0.0.1:1").unwrap(),
            token: "canary".to_string(),
            instance: "one".to_string(),
            own_code: true,
            credentials: None,
        };
        let why = worker(&Config::defaults(), Path::new("/nowhere"), identity).err();
        assert!(why.is_some_and(|w| w.contains("step_image")));
    }

    #[test]
    fn the_runtime_of_an_account_in_the_settings_picks_how_its_steps_run() {
        let account = |id: &str, runtime| config::RuntimeAccount {
            id: id.to_string(),
            runtime,
            ..config::RuntimeAccount::default()
        };
        let mut config = Config::defaults();
        config.runtime_account = vec![
            account("practice", RuntimeKind::Scripted),
            account("main", RuntimeKind::ClaudeCode),
        ];
        let accounts = runtimes(&config).accounts.unwrap_or_default();
        let kind = |id: &str| {
            AccountId::parse(id)
                .ok()
                .and_then(|id| accounts.get(&id))
                .map(|a| matches!(a, AccountRuntime::Practice))
        };
        assert_eq!(kind("practice"), Some(true));
        assert_eq!(kind("main"), Some(false));
        assert_eq!(kind("other"), None);
    }

    #[test]
    fn l08_the_engine_salvages_no_commit_that_holds_the_key_of_an_account() {
        let root = std::env::temp_dir().join(format!("cli-salvage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, source) = (root.join("data"), root.join("source"));
        std::fs::create_dir_all(data.join("secrets")).unwrap();
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            data.join("config.toml"),
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"anthropic\"\n\
             auth = \"api_key\"\napi_key = \"secret:runtime.main.api_key\"\n",
        )
        .unwrap();
        let key = "canary-salvage-key-000";
        std::fs::write(data.join("secrets/runtime.main.api_key"), key).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@localhost", "-C"])
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        git(&source, &["init", "-q", "--initial-branch=main"]);
        git(&source, &["commit", "-q", "--allow-empty", "-m", "first"]);
        let project = ProjectId::parse("app").unwrap();
        let ticket = domain::types::TicketId::parse("APP-1").unwrap();
        let base = repos(&data)
            .import(&project, &Source::Folder(source))
            .unwrap()
            .commit;
        let spec = domain::command::WorkspaceSpec {
            branch: Some("t/APP-1".to_string()),
            base,
            checkout: None,
            mode: domain::command::WorkspaceMode::ReadWrite,
            merge_base_first: false,
        };
        let ready = Workspaces::new(repos(&data))
            .prepare(&project, &ticket, &spec)
            .unwrap();
        git(&ready.dir, &["commit", "-q", "--allow-empty", "-m", key]);
        let config = settings_cmd::effective_or_default(&data.join("config.toml")).unwrap();
        let host = adapters(&config, &data, None).host;
        let bare = repos(&data).bare(&project);
        // Settings that cannot be read do not say which keys to look for: nothing is kept
        // and nothing is thrown away until they can.
        let settings = std::fs::read(data.join("config.toml")).unwrap();
        std::fs::write(data.join("config.toml"), "not = [settings").unwrap();
        assert!(host.remove_workspace(&project, &ticket, true).is_err());
        assert_eq!(git(&bare, &["for-each-ref", "refs/salvage"]), "");
        assert!(ready.dir.exists());
        std::fs::write(data.join("config.toml"), settings).unwrap();
        host.remove_workspace(&project, &ticket, true).unwrap();
        assert_eq!(git(&bare, &["for-each-ref", "refs/salvage"]), "");
        assert!(!ready.dir.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
