//! The part of the engine that sits behind the one lock: the state, the store and the ring of
//! recent inputs. Everything that changes the state goes through `commit`, which applies one
//! input, writes what it changed in one transaction, and only then answers.
//!
//! Memory never runs ahead of the disk: when the write fails, the state is thrown away and read
//! back from the records (ADR 0001 point 2).

use crate::config::Housekeeping;
use crate::error::{EngineError, Result};
use crate::phases::{Phase, PhaseOutcome};
use crate::record::{Input, apply_input};
use domain::command::{Command, NewIncident, Reply};
use domain::escalation::{backoff, outage_exhausted};
use domain::invariants;
use domain::model::effect::{Effect, EffectKind, EffectResult};
use domain::model::infra::{IncidentKind, IncidentState, ReplayRange};
use domain::model::ticket::TicketState;
use domain::state::State;
use domain::time::{Span, Time};
use domain::types::{EffectId, Fingerprint, ForgeId, IncidentId, ProjectId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use store::{Idempotency, ReplayRow, Store, StoreError};

/// The most inputs kept in memory for an incident to capture, whatever the tick count says.
const RING_ROWS_MAX: usize = 50_000;

/// An effect taken from the outbox.
pub(crate) struct Claimed {
    pub effect: Effect,
    pub forge: Option<ForgeId>,
    /// Set when the effect must not be carried out any more; the reason.
    pub unwanted: Option<String>,
}

/// A request key and the fingerprint of the request it came with.
pub(crate) struct KeyedRequest<'a> {
    pub key: &'a str,
    pub request: &'a str,
}

/// What is saved under a request key: the request it was first used for, and the answer.
#[derive(Serialize, Deserialize)]
struct Saved {
    request: String,
    reply: Reply,
}

/// The request key and its answer, as they are written to the store.
fn saved_key(key: &KeyedRequest<'_>, reply: &Reply, at: Time) -> Result<Idempotency> {
    let response = serde_json::to_string(&Saved {
        request: key.request.to_string(),
        reply: reply.clone(),
    })
    .map_err(|e| EngineError::NotSaved(StoreError::Unreadable(e.to_string())))?;
    Ok(Idempotency {
        key: key.key.to_string(),
        request: key.request.to_string(),
        at,
        response,
    })
}

/// Which jobs of the housekeeping phase are due, and when each is next.
#[derive(Default)]
struct Due {
    prune: Option<Time>,
    backup: Option<Time>,
    keys: Option<Time>,
    /// The next reading of every saved file.
    files: Option<Time>,
}

fn is_due(next: Option<Time>, now: Time) -> bool {
    next.is_none_or(|t| t <= now)
}

/// How many rows of the replay ring are read back from the store in one page.
const REFILL_PAGE: usize = 500;

/// A connection that has not been answering: since when, how many calls in a row failed, and
/// when it may be asked again.
#[derive(Clone, Copy, Debug)]
struct Outage {
    since: Time,
    failures: u32,
    retry_at: Time,
    /// The incident for this outage was recorded; the clock check does not say it again.
    told: bool,
}

/// The fingerprint of the incident for a connection that is not answering.
fn outage_name(forge: Option<&ForgeId>) -> String {
    forge.map_or_else(
        || "outage:this-computer".to_string(),
        |id| format!("outage:{id}"),
    )
}

/// Inputs that record what the engine itself saw. A panic while applying one of them must not
/// record another incident for itself.
fn is_bookkeeping(input: &Input) -> bool {
    matches!(
        input,
        Input::Command(Command::RecordIncident(_) | Command::CaptureReplay { .. })
    )
}

/// How a hooked phase fails, in tests and simulations.
#[cfg(any(test, feature = "test-hooks"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailMode {
    /// The phase returns an error.
    Error,
    /// The phase stops with a panic, half way.
    Panic,
}

pub(crate) struct Core {
    pub state: State,
    pub store: Store,
    ring: VecDeque<ReplayRow>,
    /// Connections that are not answering (`None` is this computer's own calls).
    outages: BTreeMap<Option<ForgeId>, Outage>,
    /// Actions that got no answer and have had none since, each with its connection. An
    /// outage is not over while there is one, whatever else the connection answers.
    unanswered: BTreeMap<EffectId, Option<ForgeId>>,
    /// When each project's forge was last asked where `main` is.
    pub main_polled: BTreeMap<ProjectId, Time>,
    /// When a forge last refused to give a project's manifest file.
    pub manifest_refused: BTreeMap<ProjectId, Time>,
    needs_reload: bool,
    pub last_tick: Option<crate::phases::TickReport>,
    house: Option<Housekeeping>,
    due: Due,
    #[cfg(any(test, feature = "test-hooks"))]
    pub fail_phase: Option<(Phase, FailMode)>,
    /// Makes the next `commit` stop with a panic half way through applying its input.
    #[cfg(any(test, feature = "test-hooks"))]
    pub panic_in_commit: bool,
}

impl Core {
    /// Reads the state back from the records.
    pub fn open(store: Store, house: Option<Housekeeping>, now: Time) -> Result<Core> {
        let state = store.load().map_err(EngineError::Unreadable)?;
        let mut due = Due::default();
        if let (Some(h), Ok(backups)) = (house, store.backups()) {
            // The newest backup is the last one made, which a clock that went back does not
            // change; its time never puts the next one further than one period away.
            due.backup = backups
                .last()
                .map(|b| b.made.plus(h.backup_every).min(now.plus(h.backup_every)));
        }
        if let Some(h) = house {
            due.prune = Some(now.plus(h.prune_every));
            due.keys = Some(now.plus(Span::from_days(1)));
            // Soon after the start, not a day later: the program may never run that long.
            due.files = Some(now.plus(Span::from_minutes(10)));
        }
        let mut core = Core {
            state,
            store,
            ring: VecDeque::new(),
            outages: BTreeMap::new(),
            unanswered: BTreeMap::new(),
            main_polled: BTreeMap::new(),
            manifest_refused: BTreeMap::new(),
            needs_reload: false,
            last_tick: None,
            house,
            due,
            #[cfg(any(test, feature = "test-hooks"))]
            fail_phase: None,
            #[cfg(any(test, feature = "test-hooks"))]
            panic_in_commit: false,
        };
        core.refill_ring()?;
        Ok(core)
    }

    /// Reads the inputs of the last ticks back from the store, so that an incident's range of
    /// ticks can be replayed after a restart, not only in the run that wrote them.
    fn refill_ring(&mut self) -> Result<()> {
        let to = self.state.tick_number();
        let from = to.saturating_sub(u64::from(self.state.policy().replay_buffer_ticks));
        let mut after = None;
        loop {
            let page = self
                .store
                .replay_rows(from, to, after, REFILL_PAGE)
                .map_err(EngineError::Unreadable)?;
            for row in page.items {
                self.remember(row);
            }
            match page.next {
                Some(next) => after = Some(next),
                None => return Ok(()),
            }
        }
    }

    fn reload(&mut self) -> Result<()> {
        match self.store.load() {
            Ok(state) => {
                self.state = state;
                self.needs_reload = false;
                Ok(())
            }
            Err(e) => {
                self.needs_reload = true;
                Err(EngineError::Unreadable(e))
            }
        }
    }

    fn ensure_sound(&mut self) -> Result<()> {
        if self.needs_reload {
            self.reload()?;
        }
        Ok(())
    }

    /// The inputs of the last ticks, oldest first (what an incident captures).
    pub(crate) fn recent(&self) -> Vec<ReplayRow> {
        self.ring.iter().cloned().collect()
    }

    fn remember(&mut self, row: ReplayRow) {
        let keep = u64::from(self.state.policy().replay_buffer_ticks);
        let cut = row.tick.checked_sub(keep);
        self.ring.push_back(row);
        while let (Some(cut), Some(front)) = (cut, self.ring.front()) {
            if front.tick > cut {
                break;
            }
            self.ring.pop_front();
        }
        while self.ring.len() > RING_ROWS_MAX {
            self.ring.pop_front();
        }
    }

    fn oldest_tick(&self) -> u64 {
        self.ring
            .front()
            .map_or(self.state.tick_number(), |r| r.tick)
    }

    /// Applies one input and writes what it changed in one transaction. A refusal by the
    /// domain is returned unchanged and nothing is written. When the write fails, the state is
    /// read back from the records and the error says nothing was done.
    pub fn commit(
        &mut self,
        input: Input,
        at: Time,
        key: Option<&KeyedRequest<'_>>,
    ) -> Result<Reply> {
        self.ensure_sound()?;
        let text = serde_json::to_string(&input)
            .map_err(|e| EngineError::NotSaved(StoreError::Unreadable(e.to_string())))?;
        let is_note = is_bookkeeping(&input);
        #[cfg(any(test, feature = "test-hooks"))]
        let panic_now = std::mem::take(&mut self.panic_in_commit);
        let attempt = catch_unwind(AssertUnwindSafe(|| {
            #[cfg(any(test, feature = "test-hooks"))]
            if panic_now {
                // A half-done change to the state, then the stop.
                let _ = apply_input(&mut self.state, Input::Command(Command::Pause), at);
                std::panic::resume_unwind(Box::new("a stop made on purpose"));
            }
            apply_input(&mut self.state, input, at)
        }));
        let Ok(reply) = attempt else {
            // The rules stopped half way: what is in memory cannot be trusted, and nothing
            // was written. Read it back from the records, as after a failed save.
            self.needs_reload = true;
            let _ = self.reload();
            if !is_note {
                self.note_incident(
                    IncidentKind::Phase,
                    "fault:command",
                    "The program hit a fault of its own while carrying out a request, so the request was not done.",
                    "",
                    vec!["engine".to_string()],
                    at,
                );
            }
            return Err(EngineError::Interrupted);
        };
        if let Reply::Refused(_) = reply {
            // Nothing changed, but the request key is used up: asked again, the same key gets
            // the same answer, whatever the state has become by then.
            if let Some(k) = key {
                self.save_refusal(k, &reply, at)?;
            }
            return Ok(reply);
        }
        let changes = self.state.take_changes();
        let row = ReplayRow {
            tick: self.state.tick_number(),
            at,
            input: text,
        };
        let idempotency = key.map(|k| saved_key(k, &reply, at)).transpose()?;
        match self
            .store
            .persist(&changes, &self.state, Some(&row), idempotency.as_ref())
        {
            Ok(_) => {
                self.remember(row);
                Ok(reply)
            }
            Err(e) => {
                self.needs_reload = true;
                // If this read fails too, the next call tries again before it does anything.
                let _ = self.reload();
                Err(EngineError::NotSaved(e))
            }
        }
    }

    /// Saves the answer to a refused request under its key, and nothing else.
    fn save_refusal(&mut self, key: &KeyedRequest<'_>, reply: &Reply, at: Time) -> Result<()> {
        let saved = saved_key(key, reply, at)?;
        self.store
            .remember_key(&saved)
            .map_err(EngineError::NotSaved)
    }

    pub fn submit(&mut self, command: Command, at: Time) -> Result<Reply> {
        self.commit(Input::Command(command), at, None)
    }

    /// Like `submit`, for a request that carries a key: the same key with the same request
    /// gives the answer of the first time and does nothing; with another request it is refused.
    pub fn submit_keyed(&mut self, key: &str, command: Command, at: Time) -> Result<Reply> {
        self.ensure_sound()?;
        let text = serde_json::to_string(&command)
            .map_err(|e| EngineError::NotSaved(StoreError::Unreadable(e.to_string())))?;
        let request = Fingerprint::of(text.as_bytes()).as_str().to_string();
        if let Some(saved) = self
            .store
            .idempotent(key)
            .map_err(EngineError::Unreadable)?
        {
            let saved: Saved =
                serde_json::from_str(&saved).map_err(|_| EngineError::BadSavedAnswer)?;
            return if saved.request == request {
                Ok(saved.reply)
            } else {
                Err(EngineError::KeyConflict)
            };
        }
        self.commit(
            Input::Command(command),
            at,
            Some(&KeyedRequest {
                key,
                request: &request,
            }),
        )
    }

    /// Records an incident, or one more sighting of the open one with the same fingerprint,
    /// through `Command::RecordIncident`: the one way an incident gets into the state.
    pub(crate) fn note_incident(
        &mut self,
        kind: IncidentKind,
        fingerprint: &str,
        summary: &str,
        detail: &str,
        subjects: Vec<String>,
        at: Time,
    ) {
        let new = NewIncident {
            kind,
            fingerprint: fingerprint.to_string(),
            summary: summary.to_string(),
            detail: detail.to_string(),
            subjects,
            ticks: Some(ReplayRange {
                from_tick: self.oldest_tick(),
                to_tick: self.state.tick_number(),
            }),
        }
        .fitted();
        let command = Command::RecordIncident(Box::new(new));
        // If even this cannot be saved there is nothing left to do but go on.
        let _ = self.commit(Input::Command(command), at, None);
    }

    /// Gives every incident the domain opened the ticks whose inputs are kept.
    pub(crate) fn capture_incidents(&mut self, at: Time) {
        let (from_tick, to_tick) = (self.oldest_tick(), self.state.tick_number());
        let open: Vec<IncidentId> = self
            .state
            .incidents()
            .values()
            .filter(|i| i.replay.is_none())
            .map(|i| i.id)
            .collect();
        for incident in open {
            let command = Command::CaptureReplay {
                incident,
                range: ReplayRange { from_tick, to_tick },
            };
            let _ = self.commit(Input::Command(command), at, None);
        }
    }

    /// A call to a connection was answered (yes or no): it can be reached.
    pub(crate) fn heard_from(&mut self, forge: Option<&ForgeId>, at: Time) {
        self.outages.remove(&forge.cloned());
        if self.unanswered.values().all(|f| f.as_ref() != forge) {
            self.end_incident(&outage_name(forge), at);
        }
    }

    /// An action got no answer: the outage rule hears it, and remembers the action.
    pub(crate) fn no_answer(
        &mut self,
        effect: EffectId,
        forge: Option<&ForgeId>,
        tries: u32,
        at: Time,
    ) {
        self.unanswered.insert(effect, forge.cloned());
        self.unreachable(forge, tries, at);
    }

    /// The action got its answer, or is no longer to be carried out.
    pub(crate) fn answered(&mut self, effect: EffectId) {
        self.unanswered.remove(&effect);
    }

    /// Closes the open incident with this fingerprint: what it was about is over.
    pub(crate) fn end_incident(&mut self, fingerprint: &str, at: Time) {
        let open = self
            .state
            .incidents()
            .values()
            .any(|i| i.fingerprint == fingerprint && i.state == IncidentState::Open);
        if open {
            let fingerprint = fingerprint.to_string();
            let command = Command::EndIncident { fingerprint };
            // If this cannot be saved the next answer says the same.
            let _ = self.submit(command, at);
        }
    }

    /// True when the connection may be asked now: it is not in an outage, or its wait is over.
    pub(crate) fn may_ask(&self, forge: &ForgeId, now: Time) -> bool {
        let longest = self.state.policy().backoff.cap;
        self.outages
            .get(&Some(forge.clone()))
            // A wait longer than any that is ever set means the clock was set back.
            .is_none_or(|o| o.retry_at <= now || o.retry_at.since(now) > longest)
    }

    /// A call to a connection (`None` is this computer) got no answer. `tries` is how many times
    /// the action failed before, when the call was one. After enough failures in a row, or when
    /// the connection has been silent for too long, whichever comes first, the connection is
    /// one incident, however many actions are stuck behind it (R9).
    pub(crate) fn unreachable(&mut self, forge: Option<&ForgeId>, tries: u32, at: Time) {
        let rule = self.state.policy().backoff.clone();
        let seen = self.outages.entry(forge.cloned()).or_insert(Outage {
            since: at,
            failures: 0,
            retry_at: at,
            told: false,
        });
        seen.failures = seen.failures.saturating_add(1);
        seen.retry_at = at.plus(backoff(seen.failures, &rule));
        let (since, failures) = (seen.since, seen.failures);
        let in_a_row = failures.max(tries.saturating_add(1));
        let down_for = at.since(since);
        if !outage_exhausted(in_a_row, down_for, &rule) {
            return;
        }
        seen.told = true;
        self.note_outage(forge, in_a_row, down_for, at);
    }

    /// The clock check of the tick: a connection that has been silent for the whole of
    /// `backoff.outage_after` is an incident now, even when its next try is still far off, so
    /// that R9 holds whatever the retry settings are. A connection that no project uses any
    /// more is let go.
    pub(crate) fn watch_outages(&mut self, at: Time) {
        let after = self.state.policy().backoff.outage_after;
        let used: Vec<ForgeId> = self
            .state
            .projects()
            .values()
            .filter(|p| !p.removed)
            .map(|p| p.forge.clone())
            .collect();
        self.outages
            .retain(|forge, _| forge.as_ref().is_none_or(|id| used.contains(id)));
        let late: Vec<(Option<ForgeId>, u32, Span)> = self
            .outages
            .iter_mut()
            .filter(|(_, o)| !o.told && at.since(o.since) >= after)
            .map(|(forge, o)| {
                o.told = true;
                (forge.clone(), o.failures, at.since(o.since))
            })
            .collect();
        for (forge, failures, down_for) in late {
            self.note_outage(forge.as_ref(), failures, down_for, at);
        }
    }

    fn note_outage(&mut self, forge: Option<&ForgeId>, in_a_row: u32, down_for: Span, at: Time) {
        let name = outage_name(forge);
        let place = forge.map_or_else(
            || "this computer".to_string(),
            |id| format!("the connection \"{id}\""),
        );
        let minutes = down_for.secs() / 60;
        self.note_incident(
            IncidentKind::Environment,
            &name,
            &format!(
                "Actions could not be carried out on {place}; it has not been answering. They will keep being tried."
            ),
            &format!(
                "{place} has not answered for {minutes} minute(s); {in_a_row} call(s) in a row failed."
            ),
            vec![name.clone()],
            at,
        );
    }

    /// Feeds the recorded result of an effect to the state. The domain treats a refused close
    /// as done, so a change request may stay open; that is an incident, here, where every result
    /// goes through, whether it is applied at once or after a restart.
    pub(crate) fn apply_done(
        &mut self,
        effect: EffectId,
        result: EffectResult,
        at: Time,
    ) -> Result<Reply> {
        let refused_close = match (&result, self.state.effect(&effect).map(|e| &e.kind)) {
            (EffectResult::Failed(_), Some(EffectKind::ForgeCloseChange { ticket, .. })) => {
                Some(ticket.clone())
            }
            _ => None,
        };
        if let Some(ticket) = refused_close {
            self.note_incident(
                IncidentKind::Environment,
                &format!("close-refused:{ticket}"),
                &format!(
                    "The place where changes are kept refused to close the request for {ticket}, so it may still be open."
                ),
                "",
                vec![format!("ticket/{ticket}")],
                at,
            );
        }
        self.submit(Command::EffectDone { effect, result }, at)
    }

    /// Applies the recorded results of effects that the state has not seen yet: after a
    /// crash between recording a result and applying it, and whenever applying failed.
    pub(crate) fn apply_recorded(&mut self, at: Time) -> Result<usize> {
        let rows = self
            .store
            .results_to_apply()
            .map_err(EngineError::Unreadable)?;
        let mut applied = 0;
        for (effect, result) in rows {
            match self.apply_done(effect, result, at)? {
                Reply::Refused(refusal) => self.note_incident(
                    IncidentKind::Environment,
                    &format!("effect-result:{effect}"),
                    &format!(
                        "The result of action {effect} was recorded but could not be used: {}",
                        refusal.message
                    ),
                    "",
                    vec![format!("effect/{effect}")],
                    at,
                ),
                Reply::Late(_)
                | Reply::Done
                | Reply::Created(_)
                | Reply::Duplicate(_)
                | Reply::RunStarted(_)
                | Reply::Drafted(_)
                | Reply::Imported { .. }
                | Reply::Assignments(_)
                | Reply::Cancellations(_) => applied += 1,
            }
        }
        Ok(applied)
    }

    /// Takes the next due effect, the connection of its project, and whether it is still wanted.
    pub fn claim(&mut self, now: Time) -> std::result::Result<Option<Claimed>, StoreError> {
        let Some(effect) = self.store.claim_next(now)? else {
            return Ok(None);
        };
        let forge = crate::adapters::project_of(&effect.kind)
            .and_then(|p| self.state.project(p))
            .map(|p| p.forge.clone());
        let unwanted = self.unwanted(&effect.kind);
        Ok(Some(Claimed {
            effect,
            forge,
            unwanted,
        }))
    }

    /// Why an effect must not be carried out any more, when its ticket was cancelled or finished
    /// after the effect was queued: a merge would move `main` for a change the person called off,
    /// and a retried "open" would leave a change request open for good, after its "close" had run
    /// or after the change was already merged (invariant 9).
    fn unwanted(&self, kind: &EffectKind) -> Option<String> {
        let (ticket, opens) = match kind {
            EffectKind::ForgeMerge(request) => (request.ticket(), false),
            EffectKind::ForgeOpenChange { ticket, .. } => (ticket, true),
            EffectKind::ForgeCloseChange { .. }
            | EffectKind::KeepCommit { .. }
            | EffectKind::ForgePostStatus { .. }
            | EffectKind::WorkspaceRemove { .. }
            | EffectKind::ServiceStart { .. }
            | EffectKind::ServiceStop { .. }
            | EffectKind::ModuleEvent { .. }
            | EffectKind::ProgramInstall { .. } => return None,
        };
        let how = match self.state.ticket(ticket)?.state {
            TicketState::Cancelled => "cancelled",
            TicketState::Done if opens => "finished",
            TicketState::Done | TicketState::Open | TicketState::Active | TicketState::Parked => {
                return None;
            }
        };
        Some(format!("{ticket} was {how} before this was carried out"))
    }

    /// Start-up: the results recorded before the last stop are applied, and a quick check
    /// of the invariants records an incident for each one that does not hold.
    pub(crate) fn startup(&mut self, at: Time) -> Result<()> {
        self.apply_recorded(at)?;
        for v in invariants::check(&self.state) {
            self.note_incident(
                IncidentKind::Invariant,
                &format!("invariant:{}:{}", v.invariant, v.subject),
                &format!(
                    "A consistency check failed when the program started: {}",
                    v.message
                ),
                "",
                vec![v.subject.clone()],
                at,
            );
        }
        Ok(())
    }

    // ------------------------------------------------------------------ phases

    /// Runs one phase behind its own failure boundary: an error or a panic is recorded as one
    /// incident, and the caller goes on with the next phase (L4).
    pub(crate) fn run_phase(&mut self, phase: Phase, at: Time) -> PhaseOutcome {
        let attempt = catch_unwind(AssertUnwindSafe(|| self.phase_body(phase, at)));
        let why = match attempt {
            Ok(Ok(())) => return PhaseOutcome::Ok,
            Ok(Err(why)) => why,
            Err(_) => {
                // It stopped half way: what is in memory cannot be trusted.
                self.needs_reload = true;
                "it stopped unexpectedly".to_string()
            }
        };
        self.note_incident(
            IncidentKind::Phase,
            &format!("phase:{}", phase.name()),
            &format!(
                "The step of the regular check that is {} failed, so it was skipped this time and the other steps went on.",
                phase.plain()
            ),
            &why,
            vec![format!("phase/{}", phase.name())],
            at,
        );
        PhaseOutcome::Failed(why)
    }

    fn phase_body(&mut self, phase: Phase, at: Time) -> std::result::Result<(), String> {
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some((hooked, mode)) = self.fail_phase
            && hooked == phase
        {
            match mode {
                FailMode::Error => return Err("a failure made on purpose".to_string()),
                FailMode::Panic => {
                    // A half-done change to the state, then the stop.
                    let _ = apply_input(&mut self.state, Input::Command(Command::Pause), at);
                    std::panic::resume_unwind(Box::new("a stop made on purpose"));
                }
            }
        }
        let said = |e: EngineError| e.plain();
        match phase {
            Phase::Ingest
            | Phase::Expire
            | Phase::Advance
            | Phase::Schedule
            | Phase::Services
            | Phase::Garbage
            | Phase::Invariants => self
                .commit(Input::Phase(phase), at, None)
                .map(|_| ())
                .map_err(said),
            Phase::Outbox => self.apply_recorded(at).map(|_| ()).map_err(said),
            Phase::Housekeeping => self.housekeeping(at),
        }
    }

    /// Takes the backup settings; the next backup is counted from the last one.
    pub(crate) fn set_backups(&mut self, every: Span, kept: usize) {
        let Some(house) = self.house.as_mut() else {
            return;
        };
        let was = std::mem::replace(&mut house.backup_every, every);
        house.backups_kept = kept;
        if was != every {
            self.due.backup = self.due.backup.map(|due| due.minus(was).plus(every));
        }
    }

    fn housekeeping(&mut self, at: Time) -> std::result::Result<(), String> {
        let mut failed = Vec::new();
        if let Some(h) = self.house {
            self.chores(h, at, &mut failed);
        }
        // A read anywhere in the program may have found one since the last tick.
        for hash in self.store.blobs().take_damaged() {
            self.note_incident(
                IncidentKind::Environment,
                &format!("damaged-file:{}", hash.as_str()),
                "A saved file was damaged on the disk, so it cannot be used. Restoring a recent backup brings it back.",
                "",
                vec![format!("blob/{}", hash.as_str())],
                at,
            );
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join(" "))
        }
    }

    /// What is done now and then: pruning, forgetting old request keys, reading every saved
    /// file, backing up.
    fn chores(&mut self, h: Housekeeping, at: Time, failed: &mut Vec<String>) {
        // A clock that was set back must not put a job further off than one period.
        let within = |due: Option<Time>, period: Span| due.map(|t| t.min(at.plus(period)));
        self.due.prune = within(self.due.prune, h.prune_every);
        self.due.keys = within(self.due.keys, Span::from_days(1));
        self.due.files = within(self.due.files, Span::from_days(1));
        self.due.backup = within(self.due.backup, h.backup_every);
        if is_due(self.due.prune, at) {
            self.due.prune = Some(at.plus(h.prune_every));
            if let Err(e) = self.submit(Command::Prune, at) {
                failed.push(e.plain());
            }
        }
        if is_due(self.due.keys, at) {
            self.due.keys = Some(at.plus(Span::from_days(1)));
            if let Err(e) = self.store.forget_keys_before(at.minus(h.keys_kept)) {
                failed.push(e.plain());
            }
        }
        if is_due(self.due.files, at) {
            self.due.files = Some(at.plus(Span::from_days(1)));
            if let Err(e) = self.store.blobs().check_all() {
                failed.push(e.plain());
            }
        }
        if is_due(self.due.backup, at) {
            self.check_files(at);
            self.backup(h, at);
        }
    }

    /// Reads every stored file once a backup period: a damaged one is an incident (R19).
    fn check_files(&mut self, at: Time) {
        let why = match self.store.blobs().check_all() {
            Ok(report) if report.damaged.is_empty() => return,
            Ok(report) => format!("{} damaged", report.damaged.len()),
            Err(e) => e.plain(),
        };
        self.note_incident(
            IncidentKind::Environment,
            "stored-file-damaged",
            "A saved file is damaged, so what it held cannot be shown.",
            &why,
            vec!["files".to_string()],
            at,
        );
    }

    /// Makes a backup and keeps the newest few. A backup that fails is an incident at the
    /// first miss (R12), and is tried again within the hour.
    fn backup(&mut self, h: Housekeeping, at: Time) {
        let done = self
            .store
            .backup("daily", at)
            .and_then(|_| self.store.prune_backups(h.backups_kept));
        match done {
            Ok(_) => self.due.backup = Some(at.plus(h.backup_every)),
            Err(e) => {
                self.due.backup = Some(at.plus(h.backup_every.min(Span::from_hours(1))));
                self.note_incident(
                    IncidentKind::Environment,
                    "backup-missed",
                    &format!("A backup could not be made. {}", e.plain()),
                    "",
                    vec!["backup".to_string()],
                    at,
                );
            }
        }
    }
}
