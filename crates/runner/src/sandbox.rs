//! One step container: made, started, watched and removed. It is stopped when the kernel no
//! longer wants the attempt, when it runs past the hard deadline, or when it shows no sign
//! of progress for too long (output or a change in the workspace; being alive is not one).

use crate::credential::Redaction;
use crate::task::{Job, Task};
use crate::{lock, note};
use adapters::containers::{
    ContainerEngine, ContainerError, ContainerId, ContainerSpec, LogStream,
};
use domain::model::attempt::EnvDetail;
use engine::AdapterError;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The most of one attempt's output that is kept.
const LOG_KEPT: u64 = 16 * 1024 * 1024;
/// The start of the output that stays in memory when the middle of a long one is dropped.
const HEAD_KEPT: usize = 64 * 1024;
/// The end of the output kept in memory, for a short explanation.
const TAIL: usize = 4 * 1024;
/// The answer for an image the engine does not have.
const NOT_THERE: &str =
    "the container image is not on this computer, and it is never downloaded by itself";
/// The most files looked at to see whether a workspace changed.
const MOST_FILES: u32 = 100_000;

/// Why a step did not come to a result of its own.
#[derive(Debug)]
pub(crate) enum Halt {
    /// The kernel does not want it any more, or the runner is stopping: say nothing.
    Stopped,
    /// Something this computer did wrong, with a plain sentence for the log.
    Infra(EnvDetail, String),
}

impl Halt {
    pub fn engine(why: impl Into<String>) -> Halt {
        Halt::Infra(EnvDetail::EngineError, why.into())
    }

    pub(crate) fn adapter(error: AdapterError) -> Halt {
        match error {
            AdapterError::Unavailable(why)
            | AdapterError::Refused(why)
            | AdapterError::CredentialRefused(why) => Halt::engine(why),
        }
    }

    pub(crate) fn container(error: ContainerError) -> Halt {
        Halt::engine(error.to_string())
    }
}

/// The words for a step that something else ended.
pub(crate) const FROM_OUTSIDE: &str = "the step was stopped from outside";

/// How the container ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    Exited,
    /// Stopped by the runner: nothing came out for too long.
    Silent,
    /// Stopped by the runner: out of time.
    Overtime,
    /// Stopped by neither the runner nor for want of memory.
    FromOutside,
}

#[derive(Debug)]
pub(crate) struct End {
    pub how: How,
    pub exit_code: i32,
    /// The last of the output.
    pub tail: String,
    /// Everything the container printed.
    pub output: Vec<u8>,
}

/// Appends to the attempt's log and counts it as output.
pub(crate) fn append(task: &Task, bytes: &[u8]) {
    let before = task
        .log_bytes
        .fetch_add(bytes.len() as u64, Ordering::SeqCst);
    if before >= LOG_KEPT {
        return;
    }
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(task.log_file())
        .and_then(|mut file| file.write_all(bytes));
    if let Err(e) = written {
        note(&format!(
            "the record of a step could not be written: {e} {}",
            task.about
        ));
    }
}

/// The newest change below a folder, in milliseconds since 1970. Links are not followed.
pub(crate) fn newest_change(folder: &Path) -> i64 {
    let millis = |t: SystemTime| {
        t.duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    };
    let mut newest = 0;
    let mut seen = 0;
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MOST_FILES {
                return newest;
            }
            let Ok(about) = entry.metadata() else {
                continue;
            };
            newest = newest.max(about.modified().map_or(0, millis));
            if about.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    newest
}

struct Reader {
    done: mpsc::Receiver<()>,
    kept: Arc<Mutex<Vec<u8>>>,
    ended: Arc<AtomicBool>,
}

/// Copies the container's output into the log as it comes. A stream that breaks is opened
/// again and what was already seen is skipped.
fn read_output(job: &Job<'_>, id: &ContainerId, quiet: Duration) -> Result<Reader, Halt> {
    let engine = job.shared.engine().map_err(Halt::engine)?;
    let stream = engine.logs(id, quiet).map_err(Halt::container)?;
    let kept: Arc<Mutex<Vec<u8>>> = Arc::default();
    let ended: Arc<AtomicBool> = Arc::default();
    let (tell, done) = mpsc::channel();
    let shared_kept = Arc::clone(&kept);
    let over = Arc::clone(&ended);
    let task = Arc::clone(job.task);
    let reopen = Reopen::new(job, id, quiet);
    thread::spawn(move || {
        let mut stream: Option<LogStream> = Some(stream);
        let mut seen = 0_usize;
        let mut skip = 0_usize;
        let plain = Redaction::default();
        let redaction = task.redaction.get().unwrap_or(&plain);
        let mut held = Vec::new();
        while let Some(open) = stream.as_mut() {
            match open.next_piece() {
                Ok(Some(piece)) => {
                    let new = piece.bytes.len().saturating_sub(skip);
                    skip = skip.saturating_sub(piece.bytes.len());
                    if new > 0 {
                        let bytes = &piece.bytes[piece.bytes.len() - new..];
                        seen += new;
                        keep(&task, &redaction.feed(&mut held, bytes), &shared_kept);
                    }
                }
                Ok(None) => stream = None,
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                    skip = seen;
                    stream = if over.load(Ordering::SeqCst) {
                        None
                    } else {
                        reopen.again()
                    };
                }
            }
        }
        keep(&task, &redaction.clean(&held), &shared_kept);
        let _ = tell.send(());
    });
    Ok(Reader { done, kept, ended })
}

fn keep(task: &Task, bytes: &[u8], kept: &Mutex<Vec<u8>>) {
    if bytes.is_empty() {
        return;
    }
    {
        let mut kept = lock(kept);
        kept.extend_from_slice(bytes);
        drop_middle(&mut kept, HEAD_KEPT, LOG_KEPT as usize);
    }
    append(task, bytes);
}

/// Keeps a long output within `most` by dropping from its middle: a program says what it did
/// last at the end. It drops a quarter at once, so that this is rare.
fn drop_middle(kept: &mut Vec<u8>, head: usize, most: usize) {
    if kept.len() > most {
        let excess = kept.len() - (most - most / 4);
        let from = head.min(kept.len() - excess);
        kept.drain(from..from + excess);
    }
}

/// What a helper thread needs to speak to the engine about one container.
struct Reopen {
    target: wire::Target,
    data: adapters::containers::DataRoot,
    instance: String,
    id: ContainerId,
    quiet: Duration,
}

impl Reopen {
    fn new(job: &Job<'_>, id: &ContainerId, quiet: Duration) -> Reopen {
        let config = &job.shared.config;
        Reopen {
            target: config.engine.clone(),
            data: config.engine_data.clone(),
            instance: config.instance.clone(),
            id: id.clone(),
            quiet,
        }
    }

    fn again(&self) -> Option<LogStream> {
        let engine = ContainerEngine::connect(
            self.target.clone(),
            self.data.clone(),
            &self.instance,
            Duration::from_secs(30),
        )
        .ok()?;
        engine.logs(&self.id, self.quiet).ok()
    }
}

/// Waits for the end of the container, watching the clock, the output and the workspace.
fn watch(job: &Job<'_>, id: &ContainerId) -> Result<(How, i64), Halt> {
    let config = &job.shared.config;
    let (tell, ended) = mpsc::channel();
    {
        let left = job.deadline.saturating_duration_since(Instant::now());
        let waiter = Reopen::new(job, id, left);
        thread::spawn(move || {
            let limit = left + Duration::from_secs(60);
            let found = ContainerEngine::connect(
                waiter.target.clone(),
                waiter.data.clone(),
                &waiter.instance,
                Duration::from_secs(30),
            )
            .and_then(|engine| engine.wait(&waiter.id, limit));
            let _ = tell.send(found);
        });
    }
    let silence = job.silence();
    let look = (silence / 4)
        .min(config.heartbeat / 2)
        .max(Duration::from_millis(20));
    let tick = look.min(Duration::from_millis(100));
    let folder = lock(&job.task.workspace).clone();
    let mut bytes = job.task.log_bytes.load(Ordering::SeqCst);
    let mut changed = folder.as_deref().map_or(0, newest_change);
    let mut moved = Instant::now();
    let mut looked = Instant::now();
    loop {
        match ended.recv_timeout(tick) {
            Ok(Ok(exit)) => return Ok((How::Exited, exit.code)),
            Ok(Err(error)) => return Err(Halt::container(error)),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Halt::engine("the wait for the step was lost"));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if job.task.stopped() {
            return Err(Halt::Stopped);
        }
        let now_bytes = job.task.log_bytes.load(Ordering::SeqCst);
        if now_bytes != bytes {
            (bytes, moved) = (now_bytes, Instant::now());
        }
        if looked.elapsed() >= look
            && let Some(folder) = folder.as_deref()
        {
            looked = Instant::now();
            let newest = newest_change(folder);
            if newest > changed {
                (changed, moved) = (newest, Instant::now());
                job.task.changed.store(newest, Ordering::SeqCst);
            }
        }
        if Instant::now() >= job.deadline {
            return Ok((How::Overtime, -1));
        }
        if !silence.is_zero() && moved.elapsed() >= silence {
            return Ok((How::Silent, -1));
        }
    }
}

/// Runs one container to its end. It is removed before this returns, whatever happened.
pub(crate) fn run(job: &Job<'_>, spec: &ContainerSpec) -> Result<End, Halt> {
    if job.task.stopped() {
        return Err(Halt::Stopped);
    }
    let engine = job.shared.engine().map_err(Halt::engine)?;
    let id = engine.create(spec).map_err(|e| {
        if matches!(e, ContainerError::Missing(_)) {
            Halt::Infra(EnvDetail::ImageError, NOT_THERE.to_string())
        } else {
            Halt::container(e)
        }
    })?;
    let result = run_made(job, engine, &id);
    if let Err(why) = engine.remove(&id) {
        note(&format!("{why} {}", job.task.about));
    }
    result
}

/// A container that could not start. One whose image lacks the program it is to run will
/// never start, so that is told apart from a failure of the engine.
fn not_started(error: ContainerError) -> Halt {
    if let ContainerError::Refused { message, .. } = &error
        && message.contains("executable file not found")
    {
        let why = "the container image has no shell to run commands with";
        return Halt::Infra(EnvDetail::ImageError, why.to_string());
    }
    Halt::container(error)
}

fn run_made(job: &Job<'_>, engine: &ContainerEngine, id: &ContainerId) -> Result<End, Halt> {
    engine.start(id).map_err(not_started)?;
    let quiet = job.deadline.saturating_duration_since(Instant::now()) + Duration::from_secs(60);
    let reader = read_output(job, id, quiet)?;
    let watched = watch(job, id);
    reader.ended.store(true, Ordering::SeqCst);
    let (how, code) = match watched {
        Ok(found) => found,
        Err(halt) => {
            let _ = engine.kill(id);
            return Err(halt);
        }
    };
    if how != How::Exited {
        engine.kill(id).map_err(Halt::container)?;
    }
    let about = engine.inspect(id).map_err(Halt::container)?;
    // The stream ends with the container; one that does not is left to the removal.
    let _ = reader.done.recv_timeout(Duration::from_secs(10));
    // Not by the runner, and not for want of memory.
    let outside = how == How::Exited && matches!(code, 137 | 143) && !about.out_of_memory;
    let how = if outside { How::FromOutside } else { how };
    if about.out_of_memory {
        crate::checks::say(job, "The step ran out of memory.");
    }
    let output = std::mem::take(&mut *lock(&reader.kept));
    let tail = String::from_utf8_lossy(&output[output.len().saturating_sub(TAIL)..]).into_owned();
    Ok(End {
        how,
        exit_code: i32::try_from(code).unwrap_or(-1),
        tail,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_keeps_its_start_and_its_end() {
        let mut kept = b"first ".to_vec();
        for _ in 0..100 {
            kept.extend_from_slice(b"middle ");
            drop_middle(&mut kept, 6, 80);
        }
        kept.extend_from_slice(b"last");
        assert!(kept.len() <= 84);
        assert!(kept.starts_with(b"first ") && kept.ends_with(b"middle last"));
    }

    #[test]
    fn l30_a_change_in_a_folder_is_seen_and_an_untouched_one_is_not() {
        let root = std::env::temp_dir().join(format!("runner-change-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a")).unwrap();
        let first = newest_change(&root);
        assert!(first > 0);
        assert_eq!(newest_change(&root), first);
        thread::sleep(Duration::from_millis(20));
        std::fs::write(root.join("a/new"), "x").unwrap();
        assert!(newest_change(&root) > first);
        std::fs::remove_dir_all(root).unwrap();
    }
}
