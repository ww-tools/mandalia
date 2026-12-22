//! What every kind of step shares: the folders it is given, the image and limits of its
//! container, and reading what it left behind without trusting it.

use crate::sandbox::{self, End, FROM_OUTSIDE, Halt, How};
use crate::task::Job;
use crate::{Shared, lock};
use adapters::containers::{ContainerSpec, ImageId, Mount, Owner, SubPath};
#[cfg(unix)]
use adapters::containers::{STEP_GROUP, STEP_USER};
use adapters::workspace::{Prepared, Workspaces};
use domain::command::{OutputFile, WorkspaceSpec};
use domain::manifest::{Env, ImageSource};
use domain::model::attempt::EnvDetail;
use domain::types::Network;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) const WORKSPACE: &str = "/workspace";
pub(crate) const IN: &str = "/in";
pub(crate) const OUT: &str = "/out";
/// The most of one file a step left that is taken.
const FILE_CAP: u64 = 16 * 1024 * 1024;

/// A line of the runner's own in the step's log.
pub(crate) fn say(job: &Job<'_>, text: &str) {
    let line = format!("-- {text}\n");
    let line = match job.task.redaction.get() {
        Some(redaction) => redaction.clean(line.as_bytes()),
        None => line.into_bytes(),
    };
    sandbox::append(job.task, &line);
}

pub(crate) fn shell(command: &str) -> Vec<String> {
    vec!["sh".to_string(), "-c".to_string(), command.to_string()]
}

pub(crate) fn plain_env() -> Vec<(String, String)> {
    // The step's user has no home folder of its own.
    vec![("HOME".to_string(), "/tmp".to_string())]
}

/// Gives a folder below the data root to the step's user.
#[cfg(unix)]
pub(crate) fn give(path: &Path) -> Result<(), Halt> {
    std::os::unix::fs::lchown(path, Some(STEP_USER), Some(STEP_GROUP))
        .map_err(|e| Halt::engine(format!("a folder could not be given to the step: {e}")))
}

#[cfg(not(unix))]
pub(crate) fn give(_path: &Path) -> Result<(), Halt> {
    Ok(())
}

#[cfg(unix)]
fn give_workspace(shared: &Shared, job: &Job<'_>) -> Result<(), Halt> {
    shared
        .workspaces
        .give_to(
            &job.assignment.project,
            job.ticket()?,
            STEP_USER,
            STEP_GROUP,
        )
        .map_err(Halt::adapter)
}

#[cfg(not(unix))]
fn give_workspace(_shared: &Shared, _job: &Job<'_>) -> Result<(), Halt> {
    Ok(())
}

/// Brings the request's workspace to what the step needs. With `writable` the step's user
/// is given the files.
pub(crate) fn prepare(
    job: &Job<'_>,
    spec: &WorkspaceSpec,
    writable: bool,
) -> Result<Prepared, Halt> {
    let ticket = job.ticket()?;
    let prepared = job
        .shared
        .workspaces
        .prepare(&job.assignment.project, ticket, spec)
        .map_err(Halt::adapter)?;
    for leak in &prepared.dropped {
        say(job, &leak.sentence());
    }
    if writable {
        give_workspace(job.shared, job)?;
    }
    *lock(&job.task.workspace) = Some(prepared.dir.clone());
    Ok(prepared)
}

/// A checkout of one commit of main for a step that only reads, with or without a request.
pub(crate) fn look(job: &Job<'_>, spec: &WorkspaceSpec) -> Result<Prepared, Halt> {
    let prepared = job
        .shared
        .workspaces
        .look(&job.assignment.project, job.task.attempt, &spec.base)
        .map_err(Halt::adapter)?;
    *lock(&job.task.workspace) = Some(prepared.dir.clone());
    Ok(prepared)
}

pub(crate) fn look_mount(job: &Job<'_>) -> Result<Mount, Halt> {
    let relative = Workspaces::look_relative(&job.assignment.project, job.task.attempt);
    mount(&relative, WORKSPACE, true)
}

/// Gives the request's workspace, as it is now, to the step's user.
pub(crate) fn prepare_owner(job: &Job<'_>) -> Result<(), Halt> {
    give_workspace(job.shared, job)
}

fn sub_path(relative: &str) -> Result<SubPath, Halt> {
    SubPath::parse(relative).map_err(Halt::container)
}

pub(crate) fn mount(relative: &str, to: &str, read_only: bool) -> Result<Mount, Halt> {
    Ok(Mount {
        from: sub_path(relative)?,
        to: to.to_string(),
        read_only,
    })
}

pub(crate) fn workspace_mount(job: &Job<'_>, read_only: bool) -> Result<Mount, Halt> {
    let relative = Workspaces::relative(&job.assignment.project, job.ticket()?);
    mount(&relative, WORKSPACE, read_only)
}

/// The project's caches: what a `setup` command fetched is there for the gates, which have
/// no network. A cache is named by the project and mounted where the project says.
pub(crate) fn caches(job: &Job<'_>, env: &Env) -> Result<Vec<Mount>, Halt> {
    let mut mounts = Vec::new();
    for cache in &env.caches {
        let relative = format!("cache/{}/{}", job.assignment.project, cache.name);
        // One plain name: inside another cache it could be swapped for a link by a step
        // that writes there, and the engine follows links of a mounted folder.
        let fits = plain_name(&cache.name) && SubPath::parse(&relative).is_ok();
        if !cache.path.starts_with('/') || !fits {
            say(
                job,
                &format!("The cache {} is not named properly.", cache.name),
            );
            continue;
        }
        let dir = job.shared.config.data_root.join(&relative);
        if !dir.is_dir() {
            fs::create_dir_all(&dir).map_err(|e| Halt::engine(e.to_string()))?;
            give(&dir)?;
        }
        mounts.push(mount(&relative, &cache.path, false)?);
    }
    Ok(mounts)
}

/// The `/in` and `/out` folders of an attempt.
pub(crate) struct InOut {
    pub input: PathBuf,
    pub out: PathBuf,
    relative: String,
}

impl InOut {
    pub fn make(job: &Job<'_>) -> Result<InOut, Halt> {
        let relative = format!("io/{}", job.task.attempt);
        let root = job.shared.config.data_root.join(&relative);
        let (input, out) = (root.join("in"), root.join("out"));
        let failed = |e: std::io::Error| Halt::engine(e.to_string());
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&input).map_err(failed)?;
        fs::create_dir_all(&out).map_err(failed)?;
        give(&out)?;
        Ok(InOut {
            input,
            out,
            relative,
        })
    }

    pub(crate) fn mounts(&self) -> Result<Vec<Mount>, Halt> {
        Ok(vec![
            mount(&format!("{}/in", self.relative), IN, true)?,
            mount(&format!("{}/out", self.relative), OUT, false)?,
        ])
    }

    /// Puts a file under `/in`. The name is one plain name.
    pub(crate) fn put(&self, name: &str, content: &[u8]) -> Result<(), Halt> {
        if !plain_name(name) {
            return Err(Halt::engine("a file for the step is not named properly"));
        }
        fs::write(self.input.join(name), content).map_err(|e| Halt::engine(e.to_string()))
    }

    /// The files earlier steps produced.
    pub(crate) fn fetch(&self, job: &Job<'_>, files: &[OutputFile]) -> Result<(), Halt> {
        for file in files {
            let bytes = job
                .shared
                .kernel
                .get_blob(job.task.attempt, &file.blob.to_string())
                .map_err(|e| {
                    Halt::engine(format!(
                        "the file {} from an earlier step could not be fetched: {e}",
                        file.name
                    ))
                })?;
            self.put(&file.name, &bytes)?;
        }
        Ok(())
    }
}

fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', '\0']) && name != "." && name != ".."
}

/// The path of a file an agent or a command may have written, when nothing on the way to it
/// is a link.
pub(crate) fn inside(folder: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = folder.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        if !plain_name(part) {
            return None;
        }
        path.push(part);
        if parts.peek().is_some() && fs::symlink_metadata(&path).is_ok_and(|m| !m.is_dir()) {
            return None;
        }
    }
    Some(path)
}

/// Reads a plain file below a folder. A link, a pipe, a folder or a file that is too large
/// reads as nothing.
pub(crate) fn read_plain(folder: &Path, relative: &str) -> Option<Vec<u8>> {
    let path = inside(folder, relative)?;
    if !fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(&path).ok()?;
    file.take(FILE_CAP + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= FILE_CAP).then_some(bytes)
}

/// The image a step runs in. Nothing is downloaded or built here: a project that names an
/// image must name one that is on this computer, by its id or by a name the engine knows.
pub(crate) fn image(shared: &Shared, env: &Env) -> Result<ImageId, Halt> {
    let cannot = |why: &str| Halt::Infra(EnvDetail::ImageError, why.to_string());
    match &env.source {
        ImageSource::Unspecified => Ok(shared.config.step_image.clone()),
        ImageSource::Image(name) => match ImageId::parse(name) {
            Ok(id) => Ok(id),
            Err(_) => shared
                .engine()
                .map_err(Halt::engine)?
                .image_named(name)
                .map_err(Halt::container)?
                .ok_or_else(|| {
                    cannot(&format!(
                        "the container image {name} is not on this computer, \
                         and it is never downloaded by itself"
                    ))
                }),
        },
        ImageSource::Dockerfile(_) => Err(cannot(
            "the project builds its own container image, and this worker cannot build one yet",
        )),
    }
}

/// What differs between one container of a step and another.
pub(crate) struct Container<'a> {
    pub command: Vec<String>,
    pub env: Vec<(String, String)>,
    pub mounts: Vec<Mount>,
    pub folder: &'a str,
    pub network: Network,
    /// The project's environment, which names the image.
    pub env_of: &'a Env,
}

pub(crate) fn spec(job: &Job<'_>, one: Container<'_>) -> Result<ContainerSpec, Halt> {
    let config = &job.shared.config;
    let weight = job.assignment.weight.max(1);
    Ok(ContainerSpec {
        image: image(job.shared, one.env_of)?,
        owner: Owner {
            attempt: job.assignment.attempt,
            ticket: job.assignment.ticket.clone(),
        },
        command: one.command,
        env: one.env,
        folder: one.folder.to_string(),
        memory_bytes: config.memory_per_weight.saturating_mul(u64::from(weight)),
        cpu_millis: config.cpu_millis_per_weight.saturating_mul(weight),
        network: one.network,
        behind: None,
        mounts: one.mounts,
    })
}

/// A container of a step that is not an agent: one that is stopped for silence or for time
/// is the computer's failure, not the change's.
pub(crate) fn run(job: &Job<'_>, one: Container<'_>) -> Result<End, Halt> {
    let end = sandbox::run(job, &spec(job, one)?)?;
    let why = match end.how {
        How::Exited => return Ok(end),
        How::Silent => "the step was stopped: nothing came out of it for too long",
        How::Overtime => "the step was stopped: it ran out of time",
        How::FromOutside => return Err(Halt::engine(FROM_OUTSIDE)),
    };
    Err(Halt::Infra(EnvDetail::TimeoutInfra, why.to_string()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn l08_a_link_a_step_left_is_never_followed() {
        let root = std::env::temp_dir().join(format!("runner-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("real")).unwrap();
        fs::write(root.join("secret"), "canary").unwrap();
        fs::write(root.join("real/file"), "ok").unwrap();
        std::os::unix::fs::symlink(&root, root.join("real/up")).unwrap();
        std::os::unix::fs::symlink(root.join("secret"), root.join("real/link")).unwrap();
        let real = root.join("real");
        assert_eq!(read_plain(&real, "file"), Some(b"ok".to_vec()));
        for bad in ["link", "up/secret", "../secret", "/etc/hostname", ""] {
            assert_eq!(read_plain(&real, bad), None, "{bad}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
