//! What every forge has to do, written once and run against each implementation (spec 03
//! section 7). It returns the first thing that was wrong instead of panicking, so it can be
//! run from any test.
//!
//! The runtime suite does the same for an agent runtime (spec 12 section 5): every kind of
//! end, spend, the files opened, and a stream that is broken or cut off.

#[cfg(unix)]
use crate::runtime::{AgentRan, AgentTask, Ended, Launch, Runtime, Watching};
#[cfg(unix)]
use domain::command::AgentEnd;
#[cfg(unix)]
use domain::model::account::Reading;
use domain::model::effect::{MergeRequest, StatusState};
#[cfg(unix)]
use domain::time::{Money, Time};
use domain::types::{CommitSha, ProjectId, TicketId};
use engine::{AdapterError, Forge, MergeAnswer};
#[cfg(unix)]
use std::path::PathBuf;

/// A forge with one project that has at least one commit on `main`.
pub(crate) struct ForgeUnderTest<'a> {
    pub forge: &'a dyn Forge,
    pub project: ProjectId,
    /// Makes a commit on top of the given one that the forge holds but that is on no branch
    /// `main` follows: the merge candidate. The text names it, so two differ.
    pub commit_on: &'a dyn Fn(&CommitSha, &str) -> Result<CommitSha, String>,
}

fn ensure(ok: bool, what: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(what.to_string()) }
}

fn said<T>(result: Result<T, AdapterError>, what: &str) -> Result<T, String> {
    result.map_err(|e| format!("{what}: {e:?}"))
}

fn request(
    project: &ProjectId,
    candidate: &CommitSha,
    expect: &CommitSha,
) -> Result<MergeRequest, String> {
    // The tree and patch id are the kernel's own bookkeeping; a forge does not read them.
    let value = serde_json::json!({
        "project": project, "ticket": "APP-1", "candidate": candidate, "expect_main": expect,
        "tree": "1".repeat(40), "patch_id": "2".repeat(40),
    });
    serde_json::from_value(value).map_err(|e| format!("the request could not be made: {e}"))
}

impl ForgeUnderTest<'_> {
    fn main(&self) -> Result<CommitSha, String> {
        Ok(said(self.forge.read_main(&self.project), "reading main")?.commit)
    }

    fn merge(&self, candidate: &CommitSha, expect: &CommitSha) -> Result<MergeAnswer, String> {
        let request = request(&self.project, candidate, expect)?;
        said(self.forge.merge(&request), "merging")
    }
}

/// The merge part: a compare-and-swap of `main`.
fn merges(t: &ForgeUnderTest<'_>) -> Result<(), String> {
    let first = t.main()?;
    let again = said(t.forge.read_main(&t.project), "reading main again")?;
    ensure(again.commit == first, "main changed while nothing happened")?;
    let one = (t.commit_on)(&first, "one")?;
    let two = (t.commit_on)(&first, "two")?;
    ensure(t.main()? == first, "making a candidate moved main")?;
    let answer = t.merge(&one, &first)?;
    ensure(answer == MergeAnswer::Merged, "a good merge was not merged")?;
    ensure(t.main()? == one, "main did not move to the candidate")?;
    let answer = t.merge(&one, &first)?;
    ensure(
        answer == MergeAnswer::Merged,
        "the same merge asked twice was not answered as merged",
    )?;
    let answer = t.merge(&two, &first)?;
    ensure(
        answer == MergeAnswer::BaseMoved,
        "a merge built on an old main was not answered as base moved",
    )?;
    ensure(t.main()? == one, "a refused merge moved main")?;
    let unknown = CommitSha::parse(&"d".repeat(40)).map_err(|e| e.to_string())?;
    let request = request(&t.project, &unknown, &one)?;
    ensure(
        matches!(t.forge.merge(&request), Err(AdapterError::Refused(_))),
        "a merge of an unknown commit was not refused",
    )?;
    ensure(t.main()? == one, "an unknown commit moved main")?;
    let three = (t.commit_on)(&one, "three")?;
    let answer = t.merge(&three, &one)?;
    ensure(
        answer == MergeAnswer::Merged,
        "a merge built on the new main was not merged",
    )?;
    // The answer of a swap can be lost, and `main` can move on before it is asked again.
    let answer = t.merge(&one, &first)?;
    ensure(
        answer == MergeAnswer::Merged,
        "a finished merge was not recognised after main had moved on",
    )?;
    ensure(
        t.main()? == three,
        "asking about a finished merge moved main",
    )
}

/// Change requests and statuses: each may be asked for again without harm.
fn records(t: &ForgeUnderTest<'_>) -> Result<(), String> {
    let ticket = TicketId::parse("APP-2").map_err(|e| e.to_string())?;
    let never = TicketId::parse("APP-3").map_err(|e| e.to_string())?;
    let main = t.main()?;
    let head = (t.commit_on)(&main, "change")?;
    let forge = t.forge;
    for _ in 0..2 {
        said(
            forge.open_change(&t.project, &ticket, "t/APP-2", &head, "A change"),
            "opening a change",
        )?;
    }
    for _ in 0..2 {
        said(
            forge.close_change(&t.project, &ticket, "cancelled"),
            "closing a change",
        )?;
    }
    said(
        forge.close_change(&t.project, &never, "cancelled"),
        "closing a change that was never opened",
    )?;
    for state in [
        StatusState::Pending,
        StatusState::Success,
        StatusState::Failure,
    ] {
        said(
            forge.post_status(&t.project, &head, "verify", state, "checked"),
            "posting a status",
        )?;
    }
    ensure(t.main()? == main, "records moved main")
}

fn unknown_project(t: &ForgeUnderTest<'_>) -> Result<(), String> {
    let nobody = ProjectId::parse("no-such-project").map_err(|e| e.to_string())?;
    ensure(
        matches!(t.forge.read_main(&nobody), Err(AdapterError::Refused(_))),
        "an unknown project was not refused",
    )
}

/// Every check, in order.
pub(crate) fn check_forge(t: &ForgeUnderTest<'_>) -> Result<(), String> {
    merges(t)?;
    records(t)?;
    unknown_project(t)
}

// ------------------------------------------------------------------ runtimes

#[cfg(unix)]
/// What the step that finishes has to have cost, in millionths.
pub const SUITE_COST_MICROS: i64 = 1_500_000;
#[cfg(unix)]
/// When the usage limit of the suite resets, in seconds since 1970.
pub const SUITE_RESET_SECONDS: i64 = 1_800_000_000;

#[cfg(unix)]
/// How one step of the suite is to end. The one that finishes writes a result, costs
/// [`SUITE_COST_MICROS`] and reads `brief.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeCase {
    Finishes,
    NoResult,
    UsageLimit,
    UsageLimitNoReset,
    Credential,
    OutOfRoom,
    ProviderDown,
    Crash,
}

#[cfg(unix)]
/// What the step's container left.
pub struct Played {
    pub exit_code: i64,
    pub log: Vec<u8>,
    /// An output folder holding only what this step wrote.
    pub output: PathBuf,
}

#[cfg(unix)]
/// Runs what was launched so that it ends as asked.
pub type Play<'a> = dyn Fn(RuntimeCase, &Launch) -> Result<Played, String> + 'a;

#[cfg(unix)]
pub struct RuntimeUnderTest<'a> {
    pub runtime: &'a dyn Runtime,
    pub task: AgentTask<'a>,
    pub play: &'a Play<'a>,
}

#[cfg(unix)]
impl RuntimeUnderTest<'_> {
    fn read(&self, played: &Played, log: &[u8], exit_code: i64) -> AgentRan {
        self.runtime.read(Ended {
            exit_code,
            log,
            output: &played.output,
            input: &self.task.places.input,
            account: self.task.account,
        })
    }

    fn run(&self, case: RuntimeCase) -> Result<(Played, AgentRan), String> {
        let launch = self.runtime.launch(&self.task);
        ensure(!launch.command.is_empty(), "a launch names no command")?;
        let played = (self.play)(case, &launch)?;
        let ran = self.read(&played, &played.log, played.exit_code);
        Ok((played, ran))
    }
}

#[cfg(unix)]
fn ends(t: &RuntimeUnderTest<'_>) -> Result<(), String> {
    let resets = Some(Time::from_millis(SUITE_RESET_SECONDS * 1000));
    for (case, end) in [
        (RuntimeCase::NoResult, AgentEnd::Finished),
        (RuntimeCase::UsageLimit, AgentEnd::UsageLimited { resets }),
        (
            RuntimeCase::UsageLimitNoReset,
            AgentEnd::UsageLimited { resets: None },
        ),
        (RuntimeCase::Credential, AgentEnd::CredentialRejected),
        (RuntimeCase::OutOfRoom, AgentEnd::OutOfRoom),
        (RuntimeCase::ProviderDown, AgentEnd::ProviderFailed),
        (RuntimeCase::Crash, AgentEnd::Crashed),
    ] {
        let (_, ran) = t.run(case)?;
        ensure(
            ran.end == end,
            &format!("{case:?} was read as {:?}", ran.end),
        )?;
        ensure(ran.result.is_none(), &format!("{case:?} has a result"))?;
    }
    Ok(())
}

#[cfg(unix)]
fn finishing(t: &RuntimeUnderTest<'_>) -> Result<(), String> {
    let (played, ran) = t.run(RuntimeCase::Finishes)?;
    ensure(
        ran.end == AgentEnd::Finished,
        "a good step did not read as finished",
    )?;
    ensure(ran.result.is_some(), "the result was not read")?;
    ensure(
        ran.cost == Money::from_micros(SUITE_COST_MICROS) && ran.cost_known,
        &format!("the spend was read as {:?}", ran.cost),
    )?;
    ensure(
        ran.inputs_opened == ["brief.md"],
        &format!("the files opened were read as {:?}", ran.inputs_opened),
    )?;
    ensure(
        !ran.usage.iter().any(|u| u.reading == Reading::Unknown),
        "an unknown reading was reported",
    )?;

    // Lines that are no part of the stream change nothing but their count.
    let mut noisy = b"half a line\"}\n{broken\n\n\xff\xfe\n".to_vec();
    noisy.extend_from_slice(&played.log);
    noisy.extend_from_slice(b"\n{\"type\":\"something_new\"}\n{\"type\":");
    let mut again = t.read(&played, &noisy, played.exit_code);
    again.broken_lines = ran.broken_lines;
    ensure(
        again == ran,
        "noise around the stream changed what was read",
    )?;

    // However the log is cut up while it arrives, nothing goes wrong.
    for size in [1, 7, 4096] {
        let mut watching = Watching::new(&t.task.places.input);
        for piece in noisy.chunks(size) {
            t.runtime.watch(&mut watching, piece);
        }
    }
    for at in 0..=played.log.len().min(400) {
        let cut = played.log.len() * at / played.log.len().clamp(1, 400);
        t.read(&played, &played.log[..cut], 137);
        t.read(&played, &played.log[cut..], 0);
    }
    Ok(())
}

#[cfg(unix)]
/// Every check of a runtime, in order.
pub fn check_runtime(t: &RuntimeUnderTest<'_>) -> Result<(), String> {
    finishing(t)?;
    ends(t)
}
