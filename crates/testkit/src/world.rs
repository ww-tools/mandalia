//! The simulated world: the real engine on a real store in a temporary folder, with a clock
//! that moves when told and the fakes of `universe` and `runner` around it. Every step goes
//! through here, and after every step the world asserts every invariant of the domain, plus
//! what only the outside can see (the forge never moved `main` to a red tree). A failed
//! assertion prints the seed and the last steps, so a run can be repeated.

use crate::clock::SimClock;
use crate::repo::green;
use crate::rng::Rng;
use crate::runner::{Act, Runner, StepKind, kind_of};
use crate::universe::{self, Shared, lock};
use domain::command::{Assignment, Command, NewProject, NewTicket, Reply, Report};
use domain::invariants;
use domain::manifest::{Gate, GateNetwork, Manifest};
use domain::model::effect::EffectState;
use domain::model::ticket::{Ticket, TicketKind, TicketState};
use domain::output::Criterion;
use domain::policy::Policy;
use domain::state::State;
use domain::time::{Span, Time};
use domain::types::{
    AttemptId, EffectId, ForgeId, GateId, GateStage, ProjectId, ProjectKey, TicketId,
};
use engine::{CrashPoint, Engine, EngineConfig, EngineError, OutboxStep, TickReport};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use store::{Durability, EventQuery, Options, Store};

/// The gates every gated project has, and the stage of each.
pub const GATES: [(&str, GateStage); 3] = [
    ("lint", GateStage::Fast),
    ("tests", GateStage::Full),
    ("integration", GateStage::Merge),
];

pub struct WorldOptions {
    pub config: EngineConfig,
    pub policy: Option<Policy>,
    pub forges: Vec<&'static str>,
    /// What the one runner can carry at once.
    pub runner_capacity: u32,
}

impl Default for WorldOptions {
    fn default() -> WorldOptions {
        let mut config = EngineConfig::manual();
        // Short real time, so that a slow fake is timed out quickly.
        config.call_timeout = Duration::from_millis(150);
        // The forge is asked where `main` is at every tick (the clock is the world's).
        config.main_every = Some(Span::ZERO);
        WorldOptions {
            config,
            policy: None,
            forges: vec!["local"],
            runner_capacity: 8,
        }
    }
}

/// Kill the engine when it reaches `point` while running the `nth` effect (counting from 0).
#[derive(Clone, Copy, Debug)]
pub struct CrashPlan {
    pub nth: usize,
    pub point: CrashPoint,
}

pub struct World {
    pub seed: u64,
    pub rng: Rng,
    pub clock: Arc<SimClock>,
    pub universe: Shared,
    pub runner: Runner,
    pub root: PathBuf,
    config: EngineConfig,
    forges: Vec<&'static str>,
    engine: Option<Engine>,
    pub steps: u64,
    trail: Vec<String>,
    first_seen_cancelled: BTreeMap<TicketId, u64>,
    pub crash_plan: Option<CrashPlan>,
    executed: usize,
    armed: bool,
    pub restarts: usize,
    /// Kill the engine once, right after this step (counted as `steps` is).
    pub kill_at: Option<u64>,
    /// Reports that could not be saved: the runner sends them again.
    unsent: Vec<(Assignment, Report)>,
}

/// How the runner hands in what it did.
#[derive(Clone, Copy, Debug, Default)]
pub struct Play {
    /// Every report is sent twice; the second must be refused.
    pub duplicate: bool,
    /// The reports go in the other order from the claims.
    pub reversed: bool,
}

fn temp_root(name: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "{}-sim-{name}-{}-{n}",
        domain::names::PRODUCT,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    dir
}

impl Drop for World {
    fn drop(&mut self) {
        self.engine = None;
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl World {
    pub fn new(seed: u64) -> World {
        World::with(seed, WorldOptions::default())
    }

    pub fn with(seed: u64, options: WorldOptions) -> World {
        let universe = universe::shared();
        let mut world = World {
            seed,
            rng: Rng::new(seed),
            clock: SimClock::new(),
            universe,
            runner: Runner::new("r1", options.runner_capacity),
            root: temp_root(&format!("{seed}")),
            config: options.config,
            forges: options.forges,
            engine: None,
            steps: 0,
            trail: Vec::new(),
            first_seen_cancelled: BTreeMap::new(),
            crash_plan: None,
            executed: 0,
            armed: false,
            restarts: 0,
            kill_at: None,
            unsent: Vec::new(),
        };
        world.start_engine();
        if let Some(policy) = options.policy {
            let reply = world.send(Command::SetPolicy(Box::new(policy)));
            assert_eq!(
                reply,
                Reply::Done,
                "{}",
                world.context("the policy was refused")
            );
        }
        let register = world.runner.register();
        world.send(register);
        world
    }

    fn start_engine(&mut self) {
        let store = Store::open(
            &self.root,
            Options {
                durability: Durability::Off,
                migrate_at: None,
            },
        )
        .expect("the store opens");
        let adapters = universe::adapters(&self.universe, &self.forges);
        let engine = Engine::start(store, self.clock.clone(), adapters, self.config)
            .expect("the engine starts");
        self.engine = Some(engine);
        self.armed = false;
    }

    pub fn engine(&self) -> &Engine {
        self.engine.as_ref().expect("the engine is running")
    }

    /// What a failure message says: the seed, the step and the last things that happened.
    pub fn context(&self, what: &str) -> String {
        let tail: Vec<&String> = self.trail.iter().rev().take(12).collect();
        format!(
            "{what}\n  seed {} (repeat the run with it), step {}, last steps (newest first): {tail:?}",
            self.seed, self.steps
        )
    }

    fn note(&mut self, text: impl Into<String>) {
        self.steps += 1;
        self.trail.push(text.into());
        if self.trail.len() > 200 {
            self.trail.drain(..100);
        }
    }

    // ----------------------------------------------------------------------- time

    pub fn now(&self) -> Time {
        self.clock.time()
    }

    pub fn advance(&self, span: Span) {
        self.clock.advance(span);
    }

    // ------------------------------------------------------------------- the state

    pub fn read<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        self.engine().read(f)
    }

    pub fn ticket_state(&self, ticket: &TicketId) -> TicketState {
        self.read(|s| s.ticket(ticket).map(|t| t.state))
            .expect("the ticket exists")
    }

    pub fn work_failures(&self, ticket: &TicketId) -> u32 {
        self.read(|s| s.ticket(ticket).map(|t| t.work_failures()))
            .expect("the ticket exists")
    }

    pub fn incidents_named(&self, fingerprint: &str) -> usize {
        self.read(|s| {
            s.incidents()
                .values()
                .filter(|i| i.fingerprint == fingerprint)
                .count()
        })
    }

    pub fn incident_fingerprints(&self) -> Vec<String> {
        self.read(|s| {
            s.incidents()
                .values()
                .map(|i| i.fingerprint.clone())
                .collect()
        })
    }

    // --------------------------------------------------------------------- checks

    /// Asserts everything that must hold after any step.
    pub fn check(&mut self) {
        let broken = self.read(invariants::check);
        assert!(
            broken.is_empty(),
            "{}",
            self.context(&format!("invariants broke: {broken:?}"))
        );
        self.check_forge();
        let tick = self.read(State::tick_number);
        let cancelled: Vec<TicketId> = self.read(|s| {
            s.tickets()
                .values()
                .filter(|t| t.state == TicketState::Cancelled)
                .map(|t| t.id.clone())
                .collect()
        });
        for id in cancelled {
            self.first_seen_cancelled.entry(id).or_insert(tick);
        }
    }

    /// Invariant 6 as the outside sees it: `main` never moved to a tree a gate fails on.
    fn check_forge(&self) {
        let u = lock(&self.universe);
        for merge in u.merges.iter().filter(|m| m.moved) {
            let files = u
                .repos
                .get(&merge.project)
                .map(|r| r.files(&merge.candidate))
                .unwrap_or_default();
            let names: Vec<&str> = GATES.iter().map(|(g, _)| *g).collect();
            assert!(
                green(&files, &names),
                "{}",
                self.context(&format!(
                    "the forge moved main of {} to a red tree ({})",
                    merge.project, merge.ticket
                ))
            );
        }
    }

    /// Invariants 7 and 9 as the outside and the log can see them. Run when the outbox is
    /// quiet, since an effect that is waiting for a forge that is down holds a ticket's
    /// change request open for as long as it waits.
    pub fn check_when_quiet(&mut self) {
        let effects = self.read(|s| s.effects().clone());
        let pending = effects.values().any(|e| e.state != EffectState::Applied);
        let applied: BTreeSet<EffectId> = effects
            .values()
            .filter(|e| e.state == EffectState::Applied)
            .map(|e| e.id)
            .collect();
        // Invariant 7: each applied result was applied once, and the world was asked at least once.
        let events = self.applied_events();
        for id in &applied {
            let n = events
                .iter()
                .filter(|e| **e == format!("effect/{id}"))
                .count();
            assert_eq!(
                n,
                1,
                "{}",
                self.context(&format!("the result of effect {id} was applied {n} times"))
            );
        }
        assert_eq!(
            events.len(),
            applied.len(),
            "{}",
            self.context("a result was applied for an effect that is not marked applied")
        );
        // The polls of the forge and the meters are not actions, so they are not counted.
        let calls = lock(&self.universe)
            .calls
            .iter()
            .filter(|c| !is_reading(c))
            .count();
        assert!(
            calls + self.skipped_effects() >= applied.len(),
            "{}",
            self.context("an effect was applied that no adapter was asked to perform")
        );
        // Invariant 9: two ticks after a cancel, no change request is left open.
        if !pending {
            let tick = self.read(State::tick_number);
            let open: Vec<TicketId> = lock(&self.universe).open_changes.iter().cloned().collect();
            for ticket in open {
                let refused = lock(&self.universe)
                    .refused
                    .contains(&format!("close {ticket}"));
                if refused && self.first_seen_cancelled.contains_key(&ticket) {
                    // A forge that refuses to close is not the kernel's doing, but it is not silent.
                    assert!(
                        self.incidents_named(&format!("close-refused:{ticket}")) >= 1,
                        "{}",
                        self.context(&format!(
                            "the forge refused to close {ticket} and no incident says so; calls {:?}; incidents {:?}",
                            lock(&self.universe).calls.iter().filter(|c| c.ends_with(&ticket.to_string())).collect::<Vec<_>>(),
                            self.incident_fingerprints()
                        ))
                    );
                }
                if let Some(first) = self.first_seen_cancelled.get(&ticket).filter(|_| !refused) {
                    assert!(
                        tick < first + 3,
                        "{}",
                        self.context(&format!("{ticket} was cancelled and its change request is still open; the calls about it: {:?}", lock(&self.universe).calls.iter().filter(|c| c.ends_with(&ticket.to_string())).collect::<Vec<_>>()))
                    );
                }
            }
        }
    }

    fn applied_events(&self) -> Vec<String> {
        self.events_of("effect.applied")
            .into_iter()
            .map(|e| e.stream)
            .collect()
    }

    /// Effects the engine did not carry out, because their ticket was closed first: their
    /// result was applied without a call to the world.
    fn skipped_effects(&self) -> usize {
        self.events_of("effect.done")
            .iter()
            .filter(|e| {
                e.payload
                    .to_string()
                    .contains("before this was carried out")
            })
            .count()
    }

    fn events_of(&self, kind: &str) -> Vec<domain::model::event::Event> {
        self.events(vec![kind.to_string()])
    }

    /// The audit events of these kinds; of every kind when none is named.
    pub fn events(&self, kinds: Vec<String>) -> Vec<domain::model::event::Event> {
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let page = self.engine().read_store(|s| {
                let query = EventQuery {
                    kinds: kinds.clone(),
                    ..EventQuery::default()
                };
                s.events(&query, after, 1000)
            });
            let page = page.expect("the events can be read");
            found.extend(page.items.iter().map(|e| e.event.clone()));
            match page.next {
                Some(next) => after = Some(next),
                None => return found,
            }
        }
    }

    /// Everything that follows a step: the checks. The kernel hears of a `main` that moved from
    /// the forge, at the first phase of the next tick.
    fn after(&mut self) {
        self.check();
        if self.kill_at.is_some_and(|at| self.steps >= at) {
            self.kill_at = None;
            self.restart();
        }
    }

    /// How many effects have been carried out (or tried) so far.
    pub fn effects_executed(&self) -> usize {
        self.executed
    }

    // ------------------------------------------------------------------- commands

    /// Submits one command; a failure to save is an error for the caller to look at.
    pub fn try_send(&mut self, command: Command) -> Result<Reply, EngineError> {
        self.note(format!("send {}", describe(&command)));
        let reply = self.engine().submit(command);
        self.after();
        reply
    }

    pub fn send(&mut self, command: Command) -> Reply {
        let text = describe(&command).to_string();
        match self.try_send(command) {
            Ok(reply) => reply,
            Err(e) => panic!("{}", self.context(&format!("{text} was not saved: {e:?}"))),
        }
    }

    pub fn project(&mut self, id: &str, key: &str, kernel: bool) -> ProjectId {
        self.add_project(id, key, kernel, "local", None)
    }

    /// A project with the three gates of `GATES`.
    pub fn gated_project(&mut self, id: &str, key: &str) -> ProjectId {
        self.add_project(id, key, false, "local", Some(gated_manifest(key)))
    }

    pub fn add_project(
        &mut self,
        id: &str,
        key: &str,
        kernel: bool,
        forge: &str,
        manifest: Option<Manifest>,
    ) -> ProjectId {
        let project = ProjectId::parse(id).expect("a project id");
        let reply = self.send(Command::AddProject(Box::new(NewProject {
            id: project.clone(),
            key: ProjectKey::parse(key).expect("a key"),
            name: id.to_string(),
            forge: ForgeId::parse(forge).expect("a forge id"),
            remote: None,
            default_branch: None,
            kernel_project: kernel,
            folder: None,
            manifest,
        })));
        assert_eq!(
            reply,
            Reply::Done,
            "{}",
            self.context("the project was refused")
        );
        project
    }

    pub fn ticket(&mut self, project: &ProjectId, title: &str) -> TicketId {
        self.create(NewTicket::change(
            project.clone(),
            title,
            vec![domain::output::Criterion::Command {
                run: "true".to_string(),
                says: "it passes".to_string(),
            }],
        ))
    }

    pub fn create(&mut self, new: NewTicket) -> TicketId {
        let reply = self.send(Command::CreateTicket(Box::new(new)));
        let Reply::Created(id) = reply else {
            panic!(
                "{}",
                self.context(&format!("expected a ticket, got {reply:?}"))
            );
        };
        id
    }

    // ------------------------------------------------------------- the tick and effects

    /// One tick, five seconds on.
    pub fn tick(&mut self) -> TickReport {
        self.advance(Span::from_secs(5));
        self.tick_now()
    }

    pub fn tick_now(&mut self) -> TickReport {
        self.note("tick");
        let report = self.engine().tick();
        self.after();
        report
    }

    /// Runs the outbox until nothing is due. Returns how many calls were made. A simulated
    /// crash ends in a restart, and the work goes on.
    pub fn settle(&mut self) -> usize {
        let mut calls = 0;
        for _ in 0..300 {
            self.arm_crash();
            let step = self.engine().run_outbox_once();
            self.note(format!("outbox {step:?}"));
            match step {
                OutboxStep::Idle => break,
                OutboxStep::Executed | OutboxStep::Retrying => {
                    calls += 1;
                    self.executed += 1;
                }
                OutboxStep::Crashed => {
                    self.crash_plan = None;
                    self.restart();
                    continue;
                }
            }
            self.after();
        }
        self.after();
        calls
    }

    fn arm_crash(&mut self) {
        if let Some(plan) = self.crash_plan
            && !self.armed
            && self.executed >= plan.nth
        {
            self.engine().crash_at(Some(plan.point));
            self.armed = true;
        }
    }

    /// Kills the engine as a crash would (nothing is saved that was not already saved) and
    /// starts it again on the same folder.
    pub fn restart(&mut self) {
        self.note("restart");
        self.engine = None;
        self.restarts += 1;
        self.start_engine();
        self.after();
    }

    // ------------------------------------------------------------------ the runner

    /// Hands in the reports kept back by `Act::Late` whose attempts have ended since, and
    /// returns what the kernel answered to each.
    pub fn deliver_late(&mut self) -> Vec<(AttemptId, Reply)> {
        let mut replies = Vec::new();
        for (a, report) in std::mem::take(&mut self.runner.late) {
            if self.read(|s| s.attempt(&a.attempt).is_some_and(|x| x.is_live())) {
                self.runner.late.push((a, report));
            } else {
                let reply = self.report(&a, report);
                replies.push((a.attempt, reply));
            }
        }
        replies
    }

    /// The runner asks for work. When the answer could not be saved nothing was given.
    pub fn claim(&mut self) -> Vec<Assignment> {
        let command = self.runner.claim();
        match self.try_send(command) {
            Ok(Reply::Assignments(list)) => list,
            Err(_) => Vec::new(),
            Ok(other) => panic!(
                "{}",
                self.context(&format!("expected assignments, got {other:?}"))
            ),
        }
    }

    /// The runner hands in a report. A report that could not be saved is kept and sent again
    /// at the next `play`, as a real runner does.
    pub fn report(&mut self, a: &Assignment, report: Report) -> Reply {
        let command = Command::RunnerReport {
            runner: self.runner.id.clone(),
            attempt: a.attempt,
            report: Box::new(report.clone()),
        };
        match self.try_send(command) {
            Ok(reply) => reply,
            Err(_) => {
                self.unsent.push((a.clone(), report));
                Reply::Done
            }
        }
    }

    fn resend(&mut self) {
        for (a, report) in std::mem::take(&mut self.unsent) {
            // The first try may have been saved after all, or the lease may have ended
            // meanwhile: a refusal is an answer.
            self.report(&a, report);
        }
    }

    /// The runner says what it is running; the kernel's answer says what to stop.
    pub fn heartbeat(&mut self) -> Vec<AttemptId> {
        let command = self.runner.heartbeat();
        if let Ok(Reply::Cancellations(stop)) = self.try_send(command) {
            self.runner.hung.retain(|a| !stop.contains(a));
            return stop;
        }
        Vec::new()
    }

    /// Reads the meters of the runtime once and tells the kernel what they said.
    pub fn poll_meters(&mut self) -> usize {
        self.note("poll meters");
        let sent = self.engine().poll_meters();
        self.after();
        sent
    }

    /// Rounds until the runner is given work of `kind`; every other assignment on the way is
    /// played to its end. The assignment returned is not yet reported.
    pub fn next_of(&mut self, kind: StepKind) -> Assignment {
        for _ in 0..200 {
            self.advance(Span::from_secs(30));
            self.tick_now();
            let list = self.claim();
            let mut found = None;
            for a in list {
                if found.is_none() && kind_of(&a) == kind {
                    found = Some(a);
                    continue;
                }
                let artifact = self.artifact_of(&a);
                if let Some(report) = self.runner.play(&self.universe, &a, artifact.as_deref()) {
                    self.report(&a, report);
                }
            }
            if let Some(a) = found {
                return a;
            }
            self.settle();
        }
        panic!("{}", self.context(&format!("no {kind:?} work was offered")));
    }

    /// Plays an assignment the way `act` says and hands in the report.
    pub fn finish(&mut self, a: &Assignment, act: Act) -> Option<Reply> {
        let artifact = self.artifact_of(a);
        let report = self
            .runner
            .play_act(&self.universe, a, act, artifact.as_deref())?;
        Some(self.report(a, report))
    }

    fn artifact_of(&self, a: &Assignment) -> Option<String> {
        let ticket = a.ticket.as_ref()?;
        self.read(|s| {
            s.ticket(ticket).and_then(|t| match &t.kind {
                TicketKind::Task { artifact, .. } => Some(artifact.clone()),
                TicketKind::Change | TicketKind::Question(_) | TicketKind::Todo => None,
            })
        })
    }

    /// The runner claims and plays everything it was given, then the outbox is settled.
    /// Returns what was played.
    pub fn play(&mut self) -> Vec<Assignment> {
        self.play_with(Play::default())
    }

    pub fn play_with(&mut self, how: Play) -> Vec<Assignment> {
        self.resend();
        if !self.runner.hung.is_empty() {
            self.heartbeat();
        }
        let list = self.claim();
        let mut reports = Vec::new();
        for a in &list {
            let artifact = self.artifact_of(a);
            if let Some(report) = self.runner.play(&self.universe, a, artifact.as_deref()) {
                reports.push((a.clone(), report));
            }
        }
        if self.runner.died {
            // What it had in hand goes with it.
            reports.clear();
            let register = self.runner.start_again();
            self.send(register);
        }
        if how.reversed {
            reports.reverse();
        }
        for (a, report) in reports {
            let first = self.report(&a, report.clone());
            let saved = !self.unsent.iter().any(|(u, _)| u.attempt == a.attempt);
            if how.duplicate && saved && first == Reply::Done {
                let second = self.report(&a, report);
                assert!(
                    matches!(second, Reply::Refused(_)),
                    "{}",
                    self.context(&format!("a repeated report was accepted: {second:?}"))
                );
            }
        }
        self.settle();
        list
    }

    /// Like `play`, with the behaviour of each assignment decided by the caller.
    pub fn play_deciding(
        &mut self,
        decide: &mut dyn FnMut(&World, &Assignment) -> Act,
    ) -> Vec<Assignment> {
        self.resend();
        if !self.runner.hung.is_empty() {
            self.heartbeat();
        }
        let list = self.claim();
        let mut reports = Vec::new();
        for a in &list {
            let act = decide(self, a);
            let artifact = self.artifact_of(a);
            if let Some(report) = self
                .runner
                .play_act(&self.universe, a, act, artifact.as_deref())
            {
                reports.push((a.clone(), report));
            }
        }
        for (a, report) in reports {
            self.report(&a, report);
        }
        self.settle();
        list
    }

    /// Half a minute on, a tick, and the runner plays what it is given.
    pub fn round(&mut self) -> Vec<Assignment> {
        self.advance(Span::from_secs(30));
        self.tick_now();
        // A tick that finds a probe due wakes the engine's meters; here they are read by hand.
        let now = self.now();
        if self.read(|s| !s.probes_due(now).is_empty()) {
            self.poll_meters();
        }
        self.play()
    }

    /// Plays rounds until `done` is true; fails with the seed when `limit` rounds are not enough.
    pub fn until(&mut self, limit: u32, what: &str, done: impl Fn(&World) -> bool) {
        for _ in 0..limit {
            if done(self) {
                return;
            }
            self.round();
        }
        assert!(
            done(self),
            "{}",
            self.context(&format!("not reached in {limit} rounds: {what}"))
        );
    }

    /// True when nothing is running, nothing waits for the outside and every ticket is over,
    /// parked for a person, or behind one that is.
    pub fn quiet(&self) -> bool {
        self.read(|s| {
            s.attempts().values().all(|a| !a.is_live())
                && s.runs().values().all(|r| r.state.is_terminal())
                && s.effects()
                    .values()
                    .all(|e| e.state == EffectState::Applied)
                && s.tickets().values().all(|t| {
                    t.state.is_closed() || t.state == TicketState::Parked || behind_parked(s, t)
                })
        })
    }

    /// Rounds of five minutes until `quiet`; the backoffs of the domain are all shorter.
    pub fn converge(&mut self, limit: u32) {
        for _ in 0..limit {
            if self.quiet() {
                break;
            }
            self.advance(Span::from_minutes(5));
            self.round();
        }
        assert!(
            self.quiet(),
            "{}",
            self.context("the work did not come to rest")
        );
        self.check_when_quiet();
    }

    /// Takes every fault away.
    pub fn heal(&mut self) {
        {
            let mut u = lock(&self.universe);
            u.forge_mode.clear();
            u.host_mode = None;
            u.runtime_mode = None;
            u.lag_base_moved = 0;
            u.credential_ok.clear();
            u.forge_refused.clear();
            u.readings.clear();
        }
        self.runner.script.clear();
        if self.read(|s| s.is_paused()) {
            self.send(Command::Resume);
        }
    }

    /// Moves `main` of a project without the kernel's help, and tells the kernel.
    pub fn outside_push(&mut self, project: &ProjectId, path: &str, content: &str) {
        {
            let mut u = lock(&self.universe);
            u.repo(project).push_outside(path, content);
        }
        // The forge is asked at the first phase of the tick.
        self.tick_now();
    }

    /// The end of a run, as far as an observer can tell, to compare two runs by.
    pub fn outcome(&self) -> Outcome {
        let (tickets, state_mains, applied) = self.read(|s| {
            let tickets = s
                .tickets()
                .values()
                .map(|t| {
                    (
                        t.id.to_string(),
                        (format!("{:?}", t.state), t.work_failures()),
                    )
                })
                .collect();
            let mains = s
                .projects()
                .values()
                .map(|p| (p.id.to_string(), p.main.as_ref().map(ToString::to_string)))
                .collect();
            let mut applied: BTreeMap<String, usize> = BTreeMap::new();
            for e in s
                .effects()
                .values()
                .filter(|e| e.state == EffectState::Applied)
            {
                *applied.entry(effect_label(&e.kind)).or_default() += 1;
            }
            (tickets, mains, applied)
        });
        let u = lock(&self.universe);
        Outcome {
            tickets,
            state_mains,
            forge_mains: u
                .repos
                .iter()
                .map(|(p, r)| (p.to_string(), r.main.to_string()))
                .collect(),
            applied,
            open_changes: u.open_changes.iter().map(ToString::to_string).collect(),
            merges_that_moved: u.merges.iter().filter(|m| m.moved).count(),
        }
    }
}

/// Open and `blocked` (spec 04 section 1) with every dependency it lacks parked, or behind
/// one that is: the person is asked about that one, and this one goes on after it.
fn behind_parked(s: &State, t: &Ticket) -> bool {
    let mut lacking = t
        .deps
        .iter()
        .filter_map(|d| s.ticket(d))
        .filter(|d| d.state != TicketState::Done)
        .peekable();
    // A split whole does not stay open behind a parked part: the next tick parks it.
    t.state == TicketState::Open
        && t.children.is_empty()
        && lacking.peek().is_some()
        && lacking.all(|d| d.state == TicketState::Parked || behind_parked(s, d))
}

/// A call that only reads (where `main` is, a meter): it carries out no action.
fn is_reading(call: &str) -> bool {
    ["main ", "manifest ", "usage ", "probe "]
        .iter()
        .any(|p| call.starts_with(p))
}

/// A manifest with the three gates of `GATES`.
pub fn gated_manifest(key: &str) -> Manifest {
    let mut manifest = Manifest::default_for(&ProjectKey::parse(key).expect("a key"));
    for (name, stage) in GATES {
        manifest.gates.push(Gate {
            id: GateId::parse(name).expect("a gate id"),
            stage,
            run: format!("run-{name}"),
            timeout: Span::from_minutes(5),
            junit: None,
            network: GateNetwork::None,
        });
    }
    manifest
}

/// One command criterion that any run passes.
pub(crate) fn criteria() -> Vec<Criterion> {
    vec![Criterion::Command {
        run: "true".to_string(),
        says: "it passes".to_string(),
    }]
}

/// Limits that never make a ticket of these tests wait.
pub(crate) fn roomy() -> Policy {
    let mut policy = Policy::default();
    policy.limits.per_project = 8;
    policy.limits.max_parallel = 8;
    policy
}

/// What a finished run looks like from outside (invariant 8 compares two of these).
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub tickets: BTreeMap<String, (String, u32)>,
    pub state_mains: BTreeMap<String, Option<String>>,
    pub forge_mains: BTreeMap<String, String>,
    pub applied: BTreeMap<String, usize>,
    pub open_changes: BTreeSet<String>,
    pub merges_that_moved: usize,
}

fn effect_label(kind: &domain::model::effect::EffectKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_object().and_then(|o| o.keys().next().cloned()))
        .unwrap_or_else(|| "effect".to_string())
}

fn describe(command: &Command) -> String {
    let text = serde_json::to_string(command).unwrap_or_default();
    text.chars().take(90).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::state::{Changes, Entity, EntityRef};

    #[test]
    fn a_world_starts_registers_its_runner_and_checks_itself() {
        let mut world = World::new(1);
        let project = world.project("app", "APP", false);
        let ticket = world.ticket(&project, "make it work");
        assert_eq!(world.ticket_state(&ticket), TicketState::Open);
        world.tick();
        world.check_when_quiet();
        assert!(world.steps > 3);
    }

    /// enforces: INV7
    #[test]
    #[should_panic(expected = "no adapter was asked to perform")]
    fn a_result_applied_with_no_call_for_it_is_caught_even_though_the_forge_is_polled() {
        let mut world = World::new(3);
        let project = world.gated_project("app", "APP");
        world.ticket(&project, "make it work");
        world.converge(60);
        // Forget every call but the polls and the meters: the applied results now stand alone.
        lock(&world.universe).calls.retain(|c| is_reading(c));
        assert!(
            !lock(&world.universe).calls.is_empty(),
            "the forge was polled"
        );
        world.check_when_quiet();
    }

    /// A ticket written as finished with nothing merged: invariant 5 is broken, behind the
    /// back of the rules, and the next step of the world has to notice.
    /// enforces: INV5
    #[test]
    #[should_panic(expected = "invariants broke")]
    fn a_step_after_which_an_invariant_is_broken_stops_the_run() {
        let mut world = World::new(4);
        let project = world.project("app", "APP", false);
        let ticket = world.ticket(&project, "make it work");
        world.engine = None;
        {
            let mut store = Store::open(
                &world.root,
                Options {
                    durability: Durability::Off,
                    migrate_at: None,
                },
            )
            .expect("the store opens");
            let mut state = store.load().expect("the state loads");
            let mut broken = state.ticket(&ticket).expect("the ticket").clone();
            broken.state = TicketState::Done;
            state.restore(Entity::Ticket(Box::new(broken)));
            let changes = Changes {
                touched: vec![EntityRef::Ticket(ticket)],
                ..Changes::default()
            };
            store
                .persist(&changes, &state, None, None)
                .expect("it is written");
        }
        world.start_engine();
        world.tick_now();
    }

    #[test]
    fn a_restart_keeps_what_was_saved() {
        let mut world = World::new(2);
        let project = world.project("app", "APP", false);
        let ticket = world.ticket(&project, "make it work");
        world.restart();
        assert_eq!(world.ticket_state(&ticket), TicketState::Open);
        assert_eq!(world.restarts, 1);
    }
}
