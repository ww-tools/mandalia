//! What every forge has to do, written once and run against each implementation (spec 03
//! section 7). It returns the first thing that was wrong instead of panicking, so it can be
//! run from any test.

use domain::model::effect::{MergeRequest, StatusState};
use domain::types::{CommitSha, ProjectId, TicketId};
use engine::{AdapterError, Forge, MergeAnswer};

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
