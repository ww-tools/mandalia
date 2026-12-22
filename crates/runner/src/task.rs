//! One assignment from start to report.

use crate::credential::{self, Redaction};
use crate::deliver::{self, Outcome};
use crate::protocol::Progress;
use crate::sandbox::Halt;
use crate::{Backoff, Runtimes, Shared, agent, checks, lock, note, pause, probe, verify};
use adapters::leak::Leak;
use adapters::runtime::Seen;
use adapters::workspace::NotHandedOver;
use domain::command::{Assignment, CommandWork, Report, Work, WorkspaceSpec};
use domain::types::{AccountId, AttemptId, TicketId};
use engine::AdapterError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const UNWANTED: u8 = 1;
const GIVE_UP: u8 = 2;

/// What the other threads see of one attempt.
pub(crate) struct Task {
    pub attempt: AttemptId,
    /// The ids this attempt goes by in every line about it.
    pub about: String,
    pub spool: PathBuf,
    stop: AtomicU8,
    /// Bytes of output so far.
    pub log_bytes: AtomicU64,
    /// Newest change in the workspace, in milliseconds since 1970; 0 when none was seen.
    pub changed: AtomicI64,
    /// How much of the log the kernel has.
    pub shipped: AtomicU64,
    /// The step has ended; only delivery is left.
    pub over: AtomicBool,
    /// The workspace of the step, once prepared.
    pub workspace: Mutex<Option<PathBuf>>,
    /// The output folder of an agent step and its account: where what it has spent can be
    /// seen, and whose program can read it.
    pub output: Mutex<Option<(PathBuf, AccountId)>>,
    /// What is taken out of this step's records: set before its container is made.
    pub redaction: OnceLock<Redaction>,
}

impl Task {
    pub fn new(data_root: &Path, attempt: AttemptId, about: String) -> Task {
        Task {
            attempt,
            about,
            spool: deliver::folder(data_root, attempt),
            stop: AtomicU8::new(0),
            log_bytes: AtomicU64::new(0),
            changed: AtomicI64::new(0),
            shipped: AtomicU64::new(0),
            over: AtomicBool::new(false),
            workspace: Mutex::new(None),
            output: Mutex::new(None),
            redaction: OnceLock::new(),
        }
    }

    pub(crate) fn log_file(&self) -> PathBuf {
        self.spool.join("log")
    }

    /// The kernel does not want this attempt any more: stop it and say nothing.
    pub(crate) fn unwanted(&self) {
        // A step that has ended is only being delivered; the kernel's answer settles it.
        if !self.over.load(Ordering::SeqCst) {
            self.stop.fetch_max(UNWANTED, Ordering::SeqCst);
        }
    }

    pub(crate) fn give_up(&self) {
        self.stop.fetch_max(GIVE_UP, Ordering::SeqCst);
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst) != 0
    }

    pub(crate) fn progress(&self, runtimes: &Runtimes) -> Progress {
        let seen = lock(&self.output)
            .as_ref()
            .map_or_else(Seen::default, |(folder, account)| {
                runtimes.seen(account, folder)
            });
        let changed = self.changed.load(Ordering::SeqCst);
        Progress {
            attempt: self.attempt,
            log_bytes: self.log_bytes.load(Ordering::SeqCst),
            workspace_changed: (changed > 0).then_some(changed),
            seen,
        }
    }
}

/// How long is left until a moment of the kernel's clock.
fn until(deadline_millis: i64) -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    Duration::from_millis(u64::try_from(deadline_millis.saturating_sub(now)).unwrap_or(0))
}

/// What one step is given to work with.
pub(crate) struct Job<'a> {
    pub shared: &'a Shared,
    pub task: &'a Arc<Task>,
    pub assignment: &'a Assignment,
    pub deadline: Instant,
}

impl Job<'_> {
    pub(crate) fn silence(&self) -> Duration {
        let millis = self.assignment.no_progress_timeout.millis();
        Duration::from_millis(u64::try_from(millis).unwrap_or(0))
    }

    pub fn ticket(&self) -> Result<&TicketId, Halt> {
        self.assignment
            .ticket
            .as_ref()
            .ok_or_else(|| Halt::engine("this step needs a request and has none"))
    }
}

/// The ids of an assignment, as they are written in a line about it.
pub(crate) fn about(one: &Assignment) -> String {
    let mut text = format!("attempt={} step={} run={}", one.attempt, one.step, one.run);
    if let Some(ticket) = &one.ticket {
        text.push_str(&format!(" ticket={ticket}"));
    }
    text
}

pub(crate) fn carry_out(shared: &Arc<Shared>, task: &Arc<Task>, assignment: &Assignment) {
    if let Err(e) = std::fs::create_dir_all(&task.spool) {
        note(&format!(
            "no room to keep the record of a step: {e} {}",
            task.about
        ));
        return;
    }
    let shipper = deliver::follow(shared, task);
    let deadline = Instant::now() + until(assignment.hard_deadline.millis());
    let job = Job {
        shared,
        task,
        assignment,
        deadline,
    };
    let outcome = alone_on_ticket(&job);
    let outcome = match outcome {
        Ok(outcome) => Some(outcome),
        Err(Halt::Stopped) => None,
        Err(Halt::Infra(detail, why)) => {
            checks::say(&job, &why);
            Some(Outcome::of(Report::Infra(detail)))
        }
    };
    let _ = std::fs::remove_dir_all(
        shared
            .config
            .data_root
            .join("io")
            .join(task.attempt.to_string()),
    );
    if let Err(e) = shared
        .workspaces
        .remove_look(&assignment.project, task.attempt)
    {
        note(&format!(
            "a folder to read in was not removed: {e:?} {}",
            task.about
        ));
    }
    let outcome = outcome.filter(|_| !task.stopped());
    let kept = outcome.map(|o| deliver::keep(task, &o));
    task.over.store(true, Ordering::SeqCst);
    let _ = shipper.join();
    match kept {
        Some(Ok(())) => deliver::send(shared, task),
        Some(Err(e)) => note(&format!("the result could not be kept: {e} {}", task.about)),
        None => {
            let _ = std::fs::remove_dir_all(&task.spool);
        }
    }
}

/// Two steps of one request never touch its workspace at the same time.
fn alone_on_ticket(job: &Job<'_>) -> Result<Outcome, Halt> {
    let Some(ticket) = &job.assignment.ticket else {
        if let Some(remote) = &job.shared.remote {
            remote
                .sync(&job.assignment.project, None)
                .map_err(Halt::adapter)?;
        }
        return perform(job);
    };
    let key = format!("{}/{ticket}", job.assignment.project);
    let mutex = Arc::clone(lock(&job.shared.tickets).entry(key).or_default());
    let _held = loop {
        match mutex.try_lock() {
            Ok(held) => break held,
            Err(TryLockError::Poisoned(held)) => break held.into_inner(),
            Err(TryLockError::WouldBlock) => {
                if job.task.stopped() {
                    return Err(Halt::Stopped);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    remove_strays(job, ticket)?;
    // A worker of its own starts each step from what the kernel holds now.
    if let Some(remote) = &job.shared.remote {
        asked_of_the_kernel(job, "the code waits", || {
            remote.sync(&job.assignment.project, Some(ticket))
        })?;
    }
    perform(job)
}

/// A container left on this request by an attempt nobody here is running would still be
/// writing to the workspace.
fn remove_strays(job: &Job<'_>, ticket: &TicketId) -> Result<(), Halt> {
    let engine = job.shared.engine().map_err(Halt::engine)?;
    let listed = engine.list(None).map_err(Halt::container)?;
    for one in listed {
        let live = one
            .attempt
            .is_some_and(|a| lock(&job.shared.tasks).contains_key(&a));
        if one.ticket.as_ref() == Some(ticket) && !live {
            engine.remove(&one.id).map_err(Halt::container)?;
        }
    }
    Ok(())
}

fn perform(job: &Job<'_>) -> Result<Outcome, Halt> {
    // An agent step does this when it is given its own.
    if !matches!(job.assignment.work, Work::Agent(_)) {
        credential::hide_handed(job, None);
    }
    match &job.assignment.work {
        Work::Agent(work) => agent::run(job, work),
        Work::Command(work) => command(job, work),
        Work::Verify(work) => verify::run(job, work),
        Work::MergeCandidate(work) => verify::merge(job, work),
        Work::Probe(work) => probe::run(job, work),
    }
}

/// A command step: it runs, and its declared output files are taken.
fn command(job: &Job<'_>, work: &CommandWork) -> Result<Outcome, Halt> {
    let workspace = work
        .workspace
        .as_ref()
        .map(|spec| checks::prepare(job, spec, true))
        .transpose()?;
    let io = checks::InOut::make(job)?;
    io.fetch(job, &work.inputs)?;
    let mut env = checks::plain_env();
    env.push(("OUT".to_string(), checks::OUT.to_string()));
    let mut mounts = io.mounts()?;
    if workspace.is_some() {
        mounts.push(checks::workspace_mount(job, false)?);
        mounts.extend(checks::caches(job, &work.env)?);
    }
    let folder = if workspace.is_some() {
        checks::WORKSPACE
    } else {
        checks::OUT
    };
    let step = checks::Container {
        command: checks::shell(&work.run),
        env,
        mounts,
        folder,
        network: work.network,
        env_of: &work.env,
    };
    let end = checks::run(job, step)?;
    if work.workspace.is_some()
        && let Handed::Leaked(_) = hand_over(job)?
    {
        return Ok(Outcome::of(Report::Command {
            exit_code: 1,
            outputs: Vec::new(),
        }));
    }
    let mut files = Vec::new();
    for name in &work.outputs {
        let found = checks::read_plain(&io.out, name).or_else(|| {
            workspace
                .as_ref()
                .and_then(|w| checks::read_plain(&w.dir, name))
        });
        match found {
            Some(bytes) => files.push((name.clone(), bytes)),
            None => checks::say(job, &format!("The step did not write the file {name}.")),
        }
    }
    Ok(Outcome {
        report: Report::Command {
            exit_code: end.exit_code,
            outputs: Vec::new(),
        },
        files,
    })
}

/// The branch goes into the project's repository, and from a worker of its own on to the
/// kernel's. Only when no container has the workspace.
pub(crate) fn hand_over(job: &Job<'_>) -> Result<Handed, Halt> {
    let (project, ticket) = (&job.assignment.project, job.ticket()?);
    let head = match job.shared.workspaces.hand_over(project, ticket) {
        Ok(head) => head,
        Err(NotHandedOver::Leaked(leaks)) => {
            let said: Vec<String> = leaks.iter().map(Leak::sentence).collect();
            said.iter().for_each(|line| checks::say(job, line));
            return Ok(Handed::Leaked(said));
        }
        Err(NotHandedOver::Failed(error)) => return Err(Halt::adapter(error)),
    };
    if head.is_some() {
        send_branch(job, ticket)?;
    }
    Ok(Handed::Over(head))
}

/// What became of the branch.
pub(crate) enum Handed {
    Over(Option<domain::command::Head>),
    /// It held a credential and nothing of it was kept: what was said of each place.
    Leaked(Vec<String>),
}

/// Sends the branch from a worker of its own: the step's work is done and must not be lost
/// to a restart.
fn send_branch(job: &Job<'_>, ticket: &TicketId) -> Result<(), Halt> {
    let Some(remote) = &job.shared.remote else {
        return Ok(());
    };
    asked_of_the_kernel(job, "the branch waits", || {
        remote.push(&job.assignment.project, ticket)
    })
}

fn asked_of_the_kernel(
    job: &Job<'_>,
    what: &str,
    ask: impl FnMut() -> Result<(), AdapterError>,
) -> Result<(), Halt> {
    let about = format!("{what} {}", job.task.about);
    let stopped = || job.task.stopped();
    until_answered(job.shared.backoff(), job.deadline, &about, &stopped, ask)
}

/// Asks until there is an answer. A program that does not answer (a restart) is asked again
/// for as long as the step is wanted and has time, as a report is sent; a no is final.
fn until_answered(
    mut wait: Backoff,
    deadline: Instant,
    about: &str,
    stopped: &dyn Fn() -> bool,
    mut ask: impl FnMut() -> Result<(), AdapterError>,
) -> Result<(), Halt> {
    loop {
        match ask() {
            Ok(()) => return Ok(()),
            Err(AdapterError::Unavailable(why)) if Instant::now() < deadline => {
                note(&format!("{about}: {why}"));
            }
            Err(error) => return Err(Halt::adapter(error)),
        }
        pause(wait.step(), stopped);
        if stopped() {
            return Err(Halt::Stopped);
        }
    }
}

/// A workspace spec that checks out one commit.
pub(crate) fn at_commit(ticket: &TicketId, base: &domain::types::CommitSha) -> WorkspaceSpec {
    WorkspaceSpec {
        branch: Some(format!("t/{ticket}")),
        base: base.clone(),
        checkout: Some(base.clone()),
        mode: domain::command::WorkspaceMode::ReadOnly,
        merge_base_first: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kernel_that_is_away_is_asked_again_and_a_no_is_not() {
        let wait = || Backoff::new(Duration::from_millis(1), Duration::from_millis(2));
        let soon = Instant::now() + Duration::from_secs(30);
        let away = || AdapterError::Unavailable("away".into());
        let mut asked = 0;
        let answered = until_answered(wait(), soon, "x", &|| false, || {
            asked += 1;
            if asked < 3 { Err(away()) } else { Ok(()) }
        });
        assert!(answered.is_ok());
        assert_eq!(asked, 3);
        let mut asked = 0;
        let refused = until_answered(wait(), soon, "x", &|| false, || {
            asked += 1;
            Err(AdapterError::Refused("no".into()))
        });
        assert!(matches!(refused, Err(Halt::Infra(..))));
        assert_eq!(asked, 1);
        // Not wanted any more, or out of time: it is left.
        let left = until_answered(wait(), soon, "x", &|| true, || Err(away()));
        assert!(matches!(left, Err(Halt::Stopped)));
        let late = until_answered(wait(), Instant::now(), "x", &|| false, || Err(away()));
        assert!(matches!(late, Err(Halt::Infra(..))));
    }
}
