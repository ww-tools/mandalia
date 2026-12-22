//! Getting a step's log and result to the kernel. The log is a file here and is sent from
//! the offset the kernel says it has, so it arrives whole and only once. A finished report
//! is written to disk before it is sent and removed when the kernel has answered.

use crate::credential::Redaction;
use crate::protocol::Fail;
use crate::task::Task;
use crate::{Shared, lock, note, pause};
use domain::command::Report;
use domain::types::AttemptId;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The most of a log sent in one call.
const PIECE: u64 = 256 * 1024;
const REPORT: &str = "report.json";

/// A finished step: the facts, and the files that go with them.
#[derive(Debug, PartialEq)]
pub(crate) struct Outcome {
    pub report: Report,
    pub files: Vec<(String, Vec<u8>)>,
}

impl Outcome {
    pub fn of(report: Report) -> Outcome {
        Outcome {
            report,
            files: Vec::new(),
        }
    }
}

/// The folder where an attempt's log and report wait.
pub(crate) fn folder(data_root: &Path, attempt: AttemptId) -> PathBuf {
    data_root.join("spool").join(attempt.to_string())
}

fn read_piece(path: &Path, from: u64) -> (Vec<u8>, u64) {
    let Ok(mut file) = fs::File::open(path) else {
        return (Vec::new(), 0);
    };
    let length = file.metadata().map_or(0, |m| m.len());
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(from)).is_ok() {
        let _ = file.take(PIECE).read_to_end(&mut bytes);
    }
    (bytes, length)
}

/// Sends the next piece of the log. `Ok(true)` when the kernel has all that there is.
fn ship(shared: &Shared, task: &Task) -> Result<bool, Fail> {
    let from = task.shipped.load(Ordering::SeqCst);
    let (bytes, length) = read_piece(&task.log_file(), from);
    let stored = shared.kernel.log(task.attempt, from, bytes)?;
    task.shipped.store(stored.min(length), Ordering::SeqCst);
    // A kernel that takes nothing must not be sent to in a spin.
    if stored == from && stored < length {
        return Err(Fail::Away("the kernel did not take the record".to_string()));
    }
    Ok(stored >= length)
}

/// Sends the log as it grows, until the step is over.
pub(crate) fn follow(shared: &Arc<Shared>, task: &Arc<Task>) -> JoinHandle<()> {
    let (shared, task) = (Arc::clone(shared), Arc::clone(task));
    thread::spawn(move || {
        let mut wait = shared.backoff();
        let every = Duration::from_millis(50).max(shared.config.retry_first);
        while !task.over.load(Ordering::SeqCst) && !task.stopped() {
            let has_more = fs::metadata(task.log_file())
                .is_ok_and(|m| m.len() > task.shipped.load(Ordering::SeqCst));
            let next = if has_more {
                match ship(&shared, &task) {
                    Ok(_) => {
                        wait.reset();
                        every
                    }
                    // Over or unknown at the kernel: the report will tell.
                    Err(Fail::Refused { .. }) => return,
                    Err(Fail::Away(_)) => wait.step(),
                }
            } else {
                every
            };
            pause(next, &|| task.over.load(Ordering::SeqCst) || task.stopped());
        }
    })
}

/// Writes the outcome beside the log, so that it survives this process.
pub(crate) fn keep(task: &Task, outcome: &Outcome) -> std::io::Result<()> {
    let dir = &task.spool;
    fs::create_dir_all(dir.join("files"))?;
    let plain = Redaction::default();
    let redaction = task.redaction.get().unwrap_or(&plain);
    let mut names = Vec::new();
    for (at, (name, bytes)) in outcome.files.iter().enumerate() {
        fs::write(
            dir.join("files").join(at.to_string()),
            redaction.clean(bytes),
        )?;
        names.push(name);
    }
    let body = redaction.value(serde_json::json!({
        "about": task.about, "report": outcome.report, "files": names
    }));
    let new = dir.join("report.new");
    fs::write(&new, body.to_string())?;
    fs::rename(new, dir.join(REPORT))
}

/// The files of a report, by name.
type Files = Vec<(String, Vec<u8>)>;

/// The ids written beside a kept report.
fn kept_about(dir: &Path) -> Option<String> {
    let text = fs::read(dir.join(REPORT)).ok()?;
    let body: serde_json::Value = serde_json::from_slice(&text).ok()?;
    body.get("about")?.as_str().map(str::to_string)
}

fn kept(dir: &Path) -> Option<(serde_json::Value, Files)> {
    let text = fs::read(dir.join(REPORT)).ok()?;
    let mut body: serde_json::Value = serde_json::from_slice(&text).ok()?;
    let names: Vec<String> = serde_json::from_value(body.get("files")?.clone()).ok()?;
    let mut files = Vec::new();
    for (at, name) in names.into_iter().enumerate() {
        files.push((name, fs::read(dir.join("files").join(at.to_string())).ok()?));
    }
    Some((body.get_mut("report")?.take(), files))
}

/// One try: the rest of the log, the files, then the report.
fn attempt_delivery(
    shared: &Shared,
    task: &Task,
    report: &serde_json::Value,
    files: &[(String, Vec<u8>)],
) -> Result<(), Fail> {
    loop {
        match ship(shared, task) {
            Ok(true) => break,
            Ok(false) => {}
            Err(Fail::Refused { .. }) => break,
            Err(away) => return Err(away),
        }
    }
    let mut blobs = Vec::new();
    for (name, bytes) in files {
        blobs.push((
            name.clone(),
            shared.kernel.put_blob(task.attempt, bytes.clone())?,
        ));
    }
    let answer = shared
        .kernel
        .report(&shared.name(), task.attempt, report, &blobs)?;
    if !answer.accepted {
        let code = answer.code.unwrap_or_default();
        note(&format!("the report was not taken: {code} {}", task.about));
    }
    Ok(())
}

/// Sends a kept report until the kernel has answered, then removes it. Gives up only when
/// told to stop; the report then stays on disk for the next start.
pub(crate) fn send(shared: &Shared, task: &Task) {
    let Some((report, files)) = kept(&task.spool) else {
        let _ = fs::remove_dir_all(&task.spool);
        return;
    };
    let mut wait = shared.backoff();
    while !shared.stopping() {
        match attempt_delivery(shared, task, &report, &files) {
            Ok(()) => {
                let _ = fs::remove_dir_all(&task.spool);
                return;
            }
            Err(Fail::Refused { status, message }) => {
                note(&format!(
                    "the report cannot be sent: {message} ({status}) {}",
                    task.about
                ));
                let _ = fs::remove_dir_all(&task.spool);
                return;
            }
            Err(Fail::Away(why)) => note(&format!("the report waits: {why} {}", task.about)),
        }
        pause(wait.step(), &|| shared.stopping());
    }
}

/// Reports an earlier run of this runner could not deliver. A folder with no report is from
/// a step that was cut off; the kernel gives that step out again.
pub(crate) fn leftovers(shared: &Arc<Shared>) -> Vec<JoinHandle<()>> {
    // The input and output folders of steps a killed runner never finished with. Nothing is
    // running yet, so none of them is in use.
    let _ = fs::remove_dir_all(shared.config.data_root.join("io"));
    let Ok(entries) = fs::read_dir(shared.config.data_root.join("spool")) else {
        return Vec::new();
    };
    let mut threads = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(attempt) = name.to_str().and_then(|n| AttemptId::parse(n).ok()) else {
            continue;
        };
        if !entry.path().join(REPORT).is_file() {
            let _ = fs::remove_dir_all(entry.path());
            continue;
        }
        let about = kept_about(&entry.path()).unwrap_or_else(|| format!("attempt={attempt}"));
        let task = Arc::new(Task::new(&shared.config.data_root, attempt, about));
        lock(&shared.tasks).insert(attempt, Arc::clone(&task));
        let shared = Arc::clone(shared);
        threads.push(thread::spawn(move || {
            send(&shared, &task);
            shared.finished(attempt);
        }));
    }
    threads
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::model::attempt::EnvDetail;

    #[test]
    fn a_kept_report_reads_back_with_its_files() {
        let root = std::env::temp_dir().join(format!("runner-keep-{}", std::process::id()));
        let task = Task::new(&root, AttemptId::new(4), "attempt=a-4".to_string());
        let outcome = Outcome {
            report: Report::Infra(EnvDetail::EngineError),
            files: vec![("a".to_string(), vec![0, 1, 255])],
        };
        keep(&task, &outcome).unwrap();
        assert_eq!(kept_about(&task.spool).as_deref(), Some("attempt=a-4"));
        let (report, files) = kept(&task.spool).unwrap();
        assert_eq!(
            serde_json::from_value::<Report>(report).unwrap(),
            outcome.report
        );
        assert_eq!(files, outcome.files);
        fs::remove_dir_all(root).unwrap();
    }
}
