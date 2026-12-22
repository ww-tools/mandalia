//! (d) Model-based test (spec 09 section 2.7): random command sequences are played against the
//! real engine and against the small reference model, and they must agree on every ticket's
//! observable state. The sequence has tickets created and cancelled, rounds in which each
//! step ends well, with a work failure, with an environment failure or with a merge conflict,
//! time passing and the engine killed and started again. A disagreement prints the shrunk
//! sequence (proptest) and, for the long run, the seed.
//! enforces: M3

use crate::reference::{Ending, Model, Seen};
use crate::rng::Rng;
use crate::runner::{Act, StepKind, kind_of};
use crate::world::World;
use domain::command::{Assignment, Command, Reply};
use domain::model::attempt::EnvDetail;
use domain::model::ticket::TicketState;
use domain::output::{Finding, FindingKind};
use domain::time::Span;
use proptest::prelude::*;

#[derive(Clone, Debug)]
pub enum Op {
    Create,
    /// Cancels the nth ticket made so far, counting round.
    Cancel(u8),
    /// A round in which the steps end the way the bytes say, in turn.
    Round(Vec<u8>),
    /// The engine is killed and started again.
    Crash,
    /// Minutes pass, with a tick.
    Pass(u8),
}

fn ending(byte: u8) -> Ending {
    match byte % 10 {
        0..=5 => Ending::Good,
        6 | 7 => Ending::WorkFailure,
        8 => Ending::Environment,
        _ => Ending::Conflict,
    }
}

/// A word made of letters for a number, so that two numbers never give one description.
fn letters(mut n: usize) -> String {
    let mut out = String::new();
    loop {
        out.push(char::from(b'a' + u8::try_from(n % 26).unwrap_or(0)));
        n /= 26;
        if n == 0 {
            return out;
        }
    }
}

/// The behaviour of the runner for a step that ends as `ending` says.
fn act_for(kind: StepKind, ending: Ending, n: usize) -> Act {
    match (kind, ending) {
        (_, Ending::Good) => Act::Ok,
        (_, Ending::Environment) => Act::Infra(EnvDetail::ImageError),
        (StepKind::Implement, Ending::WorkFailure) => Act::Crash,
        (StepKind::Verify, Ending::WorkFailure) => Act::GateFails,
        (StepKind::Review, Ending::WorkFailure) => Act::Findings(vec![Finding {
            kind: FindingKind::Defect,
            blocking: true,
            file: Some("src/a.rs".to_string()),
            line: Some(1),
            // Each finding is of another class, or the kernel files a ticket for the second sighting.
            claim: format!("the {} part is wrong", letters(n)),
            evidence: "ran the check: it fails".to_string(),
            class: None,
        }]),
        (StepKind::Merge, Ending::Conflict | Ending::WorkFailure) => Act::Conflict,
        _ => Act::Ok,
    }
}

struct Rig {
    world: World,
    model: Model,
    project: domain::types::ProjectId,
    made: Vec<String>,
    findings: usize,
}

impl Rig {
    fn new(seed: u64) -> Rig {
        let mut world = World::new(seed);
        let project = world.gated_project("app", "APP");
        Rig {
            world,
            model: Model::new(),
            project,
            made: Vec::new(),
            findings: 0,
        }
    }

    fn create(&mut self) {
        let title = format!("change number {}", self.made.len());
        let id = self.world.ticket(&self.project.clone(), &title);
        self.model.create(&id.to_string());
        self.made.push(id.to_string());
    }

    fn cancel(&mut self, n: u8) {
        if self.made.is_empty() {
            return;
        }
        let id = self.made[usize::from(n) % self.made.len()].clone();
        let expected = self.model.cancel(&id);
        let ticket = domain::types::TicketId::parse(&id).unwrap();
        let reply = self.world.send(Command::CancelTicket { ticket });
        assert_eq!(
            reply == Reply::Done,
            expected,
            "{}",
            self.world.context(&format!(
                "cancel of {id}: engine said {reply:?}, model expected acceptance {expected}"
            ))
        );
    }

    /// One round: the engine offers steps, the model must expect exactly those, and each ends as
    /// `bytes` say, as far as the model allows.
    fn round(&mut self, bytes: &[u8]) {
        self.world.advance(Span::from_secs(30));
        self.world.tick_now();
        let mut at = 0;
        let model = &mut self.model;
        let findings = &mut self.findings;
        let mut seen: Vec<(String, Ending)> = Vec::new();
        let mut decide = |world: &World, a: &Assignment| -> Act {
            let kind = kind_of(a);
            let id = a
                .ticket
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            let expected = model.get(&id).map(|t| (t.seen, t.next));
            assert_eq!(
                expected,
                Some((Seen::Live, kind)),
                "{}",
                world.context(&format!(
                    "the engine offered {kind:?} for {id} ({:?}); the model expected {expected:?}",
                    a.ticket
                        .as_ref()
                        .and_then(|t| world.read(|s| s.ticket(t).map(|t| (
                            t.title.clone(),
                            t.repair,
                            t.parent.clone()
                        ))))
                ))
            );
            let t = model.get(&id).cloned().unwrap();
            let byte = if bytes.is_empty() {
                0
            } else {
                bytes[at % bytes.len()]
            };
            at += 1;
            let mut end = ending(byte);
            // Keep to the model's ground: at most two work failures and three environment
            // failures a ticket, and a conflict only where a merge can have one.
            let allowed = match end {
                Ending::WorkFailure => t.work_failures < 2 && kind != StepKind::Merge,
                Ending::Environment => t.environment_failures < 3,
                Ending::Conflict => kind == StepKind::Merge,
                Ending::Good => true,
            };
            if !allowed {
                end = Ending::Good;
            }
            seen.push((id, end));
            *findings += 1;
            act_for(kind, end, *findings)
        };
        self.world.play_deciding(&mut decide);
        for (id, end) in seen {
            self.model.end(&id, end);
        }
        self.agree();
    }

    /// The engine and the model show every ticket the same way.
    fn agree(&self) {
        for id in self.model.ids() {
            let m = self.model.get(&id).unwrap();
            let ticket = domain::types::TicketId::parse(&id).unwrap();
            let (state, failures) = self
                .world
                .read(|s| s.ticket(&ticket).map(|t| (t.state, t.work_failures())))
                .unwrap();
            let seen = match state {
                TicketState::Open | TicketState::Active => Seen::Live,
                TicketState::Done => Seen::Done,
                TicketState::Cancelled => Seen::Cancelled,
                TicketState::Parked => {
                    panic!("{}", self.world.context(&format!("{id} was parked")))
                }
            };
            assert_eq!(
                (seen, failures),
                (m.seen, m.work_failures),
                "{}",
                self.world
                    .context(&format!("the engine and the model disagree about {id}"))
            );
        }
    }

    fn apply(&mut self, op: &Op) {
        match op {
            Op::Create => {
                if self.made.len() < 8 {
                    self.create();
                }
            }
            Op::Cancel(n) => self.cancel(*n),
            Op::Round(bytes) => self.round(bytes),
            Op::Crash => {
                self.world.restart();
                self.agree();
            }
            Op::Pass(minutes) => {
                self.world
                    .advance(Span::from_minutes(i64::from(*minutes) % 40 + 1));
                self.world.tick_now();
                self.agree();
            }
        }
    }

    /// Every step from now on goes well; every ticket must end where the model says.
    fn drain(&mut self) {
        for _ in 0..400 {
            if self.model.finished() {
                break;
            }
            self.world.advance(Span::from_minutes(2));
            self.round(&[0]);
        }
        assert!(
            self.model.finished(),
            "{}",
            self.world.context("the tickets did not all finish")
        );
        self.world.converge(40);
        self.agree();
    }
}

fn play(seed: u64, ops: &[Op]) {
    let mut rig = Rig::new(seed);
    for op in ops {
        rig.apply(op);
    }
    rig.drain();
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => Just(Op::Create),
        1 => any::<u8>().prop_map(Op::Cancel),
        8 => prop::collection::vec(any::<u8>(), 1..10).prop_map(Op::Round),
        1 => Just(Op::Crash),
        1 => any::<u8>().prop_map(Op::Pass),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn the_engine_and_the_reference_model_agree_on_random_command_sequences(
        ops in prop::collection::vec(op(), 1..30)
    ) {
        play(5, &ops);
    }
}

/// The same with a seeded generator and long sequences, behind `--ignored`. A failure prints
/// its seed; repeat it with `SIM_SEED=<seed> cargo test -p testkit model_long -- --ignored`.
#[test]
#[ignore = "a long run; use --ignored"]
fn model_long_runs_from_seeds() {
    let first: u64 = std::env::var("SIM_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let count: u64 = std::env::var("SIM_RUNS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    for seed in first..first + count {
        eprintln!("model seed {seed}");
        let mut rng = Rng::new(seed);
        let ops: Vec<Op> = (0..120)
            .map(|_| match rng.below(14) {
                0..=2 => Op::Create,
                3 => Op::Cancel(u8::try_from(rng.below(256)).unwrap_or(0)),
                4..=11 => Op::Round(
                    (0..1 + rng.below(9))
                        .map(|_| u8::try_from(rng.below(256)).unwrap_or(0))
                        .collect(),
                ),
                12 => Op::Crash,
                _ => Op::Pass(u8::try_from(rng.below(256)).unwrap_or(0)),
            })
            .collect();
        play(seed, &ops);
    }
}
