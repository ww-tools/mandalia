//! One assignment from start to report.

use crate::deliver::{self, Outcome};
use crate::protocol::Progress;
use crate::sandbox::Halt;
use crate::{Shared, agent, checks, lock, note, verify};
use domain::command::{Assignment, CommandWork, Report, Work, WorkspaceSpec};
use domain::types::{AttemptId, TicketId};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const UNWANTED: u8 = 1;
const GIVE_UP: u8 = 2;

/// What the other threads see of one attempt.
pub(crate) struct Task {
    pub attempt: AttemptId,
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
}

impl Task {
    pub fn new(data_root: &Path, attempt: AttemptId) -> Task {
        Task {
            attempt,
            spool: deliver::folder(data_root, attempt),
            stop: AtomicU8::new(0),
            log_bytes: AtomicU64::new(0),
            changed: AtomicI64::new(0),
            shipped: AtomicU64::new(0),
            over: AtomicBool::new(false),
            workspace: Mutex::new(None),
        }
    }

    pub fn log_file(&self) -> PathBuf {
        self.spool.join("log")
    }

    /// The kernel does not want this attempt any more: stop it and say nothing.
    pub fn unwanted(&self) {
        // A step that has ended is only being delivered; the kernel's answer settles it.
        if !self.over.load(Ordering::SeqCst) {
            self.stop.fetch_max(UNWANTED, Ordering::SeqCst);
        }
    }

    pub fn give_up(&self) {
        self.stop.fetch_max(GIVE_UP, Ordering::SeqCst);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst) != 0
    }

    pub fn progress(&self) -> Progress {
        let changed = self.changed.load(Ordering::SeqCst);
        Progress {
            attempt: self.attempt,
            log_bytes: self.log_bytes.load(Ordering::SeqCst),
            workspace_changed: (changed > 0).then_some(changed),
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
    pub fn silence(&self) -> Duration {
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

pub(crate) fn carry_out(shared: &Arc<Shared>, task: &Arc<Task>, assignment: &Assignment) {
    if let Err(e) = std::fs::create_dir_all(&task.spool) {
        note(&format!("no room to keep the record of a step: {e}"));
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
    let outcome = outcome.filter(|_| !task.stopped());
    let kept = outcome.map(|o| deliver::keep(task, &o));
    task.over.store(true, Ordering::SeqCst);
    let _ = shipper.join();
    match kept {
        Some(Ok(())) => deliver::send(shared, task),
        Some(Err(e)) => note(&format!("the result could not be kept: {e}")),
        None => {
            let _ = std::fs::remove_dir_all(&task.spool);
        }
    }
}

/// Two steps of one request never touch its workspace at the same time.
fn alone_on_ticket(job: &Job<'_>) -> Result<Outcome, Halt> {
    let Some(ticket) = &job.assignment.ticket else {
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
    match &job.assignment.work {
        Work::Agent(work) => agent::run(job, work),
        Work::Command(work) => command(job, work),
        Work::Verify(work) => verify::run(job, work),
        Work::MergeCandidate(work) => verify::merge(job, work),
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
    if work.workspace.is_some() {
        hand_over(job)?;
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

/// The branch goes into the project's repository. Only when no container has the workspace.
pub(crate) fn hand_over(job: &Job<'_>) -> Result<Option<domain::command::Head>, Halt> {
    job.shared
        .workspaces
        .hand_over(&job.assignment.project, job.ticket()?)
        .map_err(Halt::adapter)
}

/// A workspace spec that checks out one commit.
pub(crate) fn at_commit(ticket: &TicketId, base: &domain::types::CommitSha) -> WorkspaceSpec {
    WorkspaceSpec {
        branch: format!("t/{ticket}"),
        base: base.clone(),
        checkout: Some(base.clone()),
        mode: domain::command::WorkspaceMode::ReadOnly,
        merge_base_first: false,
    }
}
