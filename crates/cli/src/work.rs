//! What does the work: the real adapters the engine calls, the worker (the one built into
//! `serve` and the one `runner` starts) and the `step` command the worker starts inside a
//! step's container.

use crate::args::Args;
use crate::failure::Failure;
use crate::offline::{self, LOCAL_FORGE};
use crate::serve::{STOP_WAIT, ended_by, stop_flag};
use crate::settings_cmd;
use adapters::containers::engine_target;
use adapters::forge_local::LocalForge;
use adapters::host::LocalHost;
use adapters::repos::{Repos, Source};
use adapters::runtime_scripted::{PracticeMeters, play_command};
use adapters::workspace::Workspaces;
use api::{CodeFrom, CopyCode};
use config::Config;
use config::{ForgeKind, RuntimeKind};
use domain::names::PRODUCT;
use domain::policy::Timeouts;
use domain::types::{AccountId, ForgeId, ProjectId};
use engine::{AdapterError, Adapters};
use runner::{DataRoot, ImageId, Runner, ScriptedRuntime};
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
pub(crate) fn adapters(config: &Config, data: &Path) -> Adapters {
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
    all.host = Arc::new(LocalHost::new(Workspaces::new(repos(data))));
    let accounts = config
        .runtime_account
        .iter()
        .filter(|a| a.runtime == RuntimeKind::Scripted)
        .filter_map(|a| AccountId::parse(&a.id).ok())
        .collect();
    all.runtime = Arc::new(PracticeMeters { accounts });
    all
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
        Err(AdapterError::Refused(why) | AdapterError::Unavailable(why)) => Err(not_copied(&why)),
    }
}

pub(crate) fn copy_code(data: PathBuf) -> CopyCode {
    Arc::new(move |project, from| copy(&data, project, from))
}

/// The scripts the practice agent plays.
fn runtime(config: &Config) -> ScriptedRuntime {
    match &config.runner.builtin.scripts {
        Some(folder) => ScriptedRuntime::from_folder(PathBuf::from(folder)),
        None => ScriptedRuntime::default(),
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

/// What one worker is told that is not in the settings.
pub(crate) struct Identity {
    pub kernel: wire::Target,
    pub token: String,
    /// The name on its containers. Two workers on one computer never share it: each removes
    /// the containers of its own name that nobody holds.
    pub instance: String,
    /// True for a worker with a data folder of its own, which fetches the code over git.
    pub own_code: bool,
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
    };
    Runner::new(told, runtime(config)).map_err(|e| e.to_string())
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
    fn a_worker_without_an_image_says_so() {
        let identity = Identity {
            kernel: kernel_at("127.0.0.1:1").unwrap(),
            token: "canary".to_string(),
            instance: "one".to_string(),
            own_code: true,
        };
        let why = worker(&Config::defaults(), Path::new("/nowhere"), identity).err();
        assert!(why.is_some_and(|w| w.contains("step_image")));
    }
}
