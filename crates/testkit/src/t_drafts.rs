//! From a sentence to merged work, and from a new project to a setup file that is in force:
//! the real engine, a real store and the fakes, with the recorded answers of the planner and
//! the setup role. Each story runs once undisturbed and then once for every place it can be
//! cut off: the kernel killed after each step and at each place around each action, and the
//! worker killed holding each piece of work. The places are cut into shards that the test
//! runner plays side by side.

use crate::world::{CrashPlan, Outcome, World};
use crate::{runner::Rule, runner::StepKind};
use domain::command::{Command, Reply};
use domain::model::draft::{DraftState, OnboardState};
use domain::model::ticket::TicketState;
use domain::output::AgentOutput;
use domain::types::{DraftId, GateId, ProjectId, TicketId};
use engine::CrashPoint;

const VAGUE: &str = include_str!("../../agents/examples/recorded/intake.vague.json");
const OVERSIZED: &str = include_str!("../../agents/examples/recorded/intake.oversized.json");
const TESTED: &str = include_str!("../../agents/examples/recorded/onboard.tests.json");

const CHECKS: [&str; 3] = ["lint", "types", "tests"];
const ROUNDS: u32 = 300;

/// From now on the role of `kind` answers this.
fn answers(world: &mut World, kind: StepKind, result: AgentOutput) {
    world.runner.script.retain(|r| r.kind != Some(kind));
    let act = world.runner.answer(result);
    world.runner.script.push(Rule::always(kind, act));
}

fn planner(world: &mut World, text: &str) {
    let output = AgentOutput::Intake(serde_json::from_str(text).unwrap());
    answers(world, StepKind::Intake, output);
}

fn all_done(world: &World, tickets: &[TicketId]) -> bool {
    tickets
        .iter()
        .all(|t| world.ticket_state(t) == TicketState::Done)
}

fn draft_state(world: &World, draft: DraftId) -> DraftState {
    world
        .read(|s| s.draft(&draft).map(|d| d.state.clone()))
        .expect("the draft exists")
}

/// A vague sentence, the planner's question, the answer, three requests that wait for one
/// another, the person's start, and every one of them merged in that order.
fn sentence(world: &mut World) {
    let project = world.gated_project("app", "APP");
    planner(world, VAGUE);
    let reply = world.send(Command::CreateDraft {
        project,
        text: "make the shop better".to_string(),
    });
    let Reply::Drafted(draft) = reply else {
        panic!("{}", world.context(&format!("no draft: {reply:?}")));
    };
    for _ in 0..ROUNDS {
        match draft_state(world, draft) {
            DraftState::Question { .. } => {
                planner(world, OVERSIZED);
                let text = "customers need accounts".to_string();
                assert_eq!(
                    world.send(Command::ReviseDraft { draft, text }),
                    Reply::Done
                );
            }
            DraftState::Ready { requests, .. } => {
                assert_eq!(requests.len(), 3);
                let reply = world.send(Command::StartDraft { draft });
                assert!(matches!(reply, Reply::Imported { .. }), "{reply:?}");
            }
            DraftState::Started { tickets } if all_done(world, &tickets) => {
                world.converge(60);
                let merged: Vec<TicketId> = crate::universe::lock(&world.universe)
                    .merges
                    .iter()
                    .filter(|m| m.moved)
                    .map(|m| m.ticket.clone())
                    .collect();
                assert_eq!(merged, tickets, "{}", world.context("the order of merges"));
                // Each waits for the one before it: the order is not the queue's by chance.
                let deps: Vec<Vec<TicketId>> = world.read(|s| {
                    let of = |t| s.ticket(t).map(|t| t.deps.clone()).unwrap_or_default();
                    tickets.iter().map(of).collect()
                });
                assert_eq!(deps[0], Vec::<TicketId>::new());
                assert_eq!(
                    deps[1..],
                    [vec![tickets[0].clone()], vec![tickets[1].clone()]]
                );
                for pair in tickets.windows(2) {
                    let at = |ticket: &TicketId, kind| {
                        world
                            .runner
                            .played
                            .iter()
                            .position(|(_, t, k)| t.as_ref() == Some(ticket) && *k == kind)
                    };
                    assert!(
                        at(&pair[0], StepKind::Merge) < at(&pair[1], StepKind::Implement),
                        "{}",
                        world.context("a request was started before the one it waits for")
                    );
                }
                return;
            }
            DraftState::Drafting { .. } | DraftState::Started { .. } => {
                world.round();
            }
            state @ (DraftState::Failed { .. } | DraftState::Dropped) => {
                panic!("{}", world.context(&format!("the draft ended: {state:?}")));
            }
        }
    }
    panic!("{}", world.context("the sentence was never merged"));
}

fn has_checks(world: &World, project: &ProjectId) -> bool {
    world.read(|s| {
        let manifest = &s.project(project).unwrap().manifest;
        CHECKS
            .iter()
            .all(|c| manifest.gate(&GateId::parse(c).unwrap()).is_some())
    })
}

/// A project with no checks is read, the proposal accepted, the setup file merged, and the
/// next change is checked by what it says.
fn setup(world: &mut World) {
    let project = world.project("app", "APP", false);
    let output = AgentOutput::Onboard(serde_json::from_str(TESTED).unwrap());
    answers(world, StepKind::Onboard, output);
    let reply = world.send(Command::StartOnboard {
        project: project.clone(),
    });
    assert_eq!(reply, Reply::Done);
    assert!(!has_checks(world, &project), "nothing is in force yet");
    let mut next = None;
    for _ in 0..ROUNDS {
        let state = world.read(|s| s.onboarding(&project).map(|o| o.state.clone()));
        match state.expect("the project is being set up") {
            OnboardState::Ready { .. } => {
                let reply = world.send(Command::AcceptOnboard {
                    project: project.clone(),
                    text: None,
                });
                assert!(matches!(reply, Reply::Created(_)), "{reply:?}");
            }
            OnboardState::Accepted { ticket } if next.is_none() => {
                if world.ticket_state(&ticket) == TicketState::Done && has_checks(world, &project) {
                    next = Some(world.ticket(&project, "work under the new checks"));
                } else {
                    world.round();
                }
            }
            OnboardState::Accepted { .. } | OnboardState::Reading { .. } => {
                let next = next.as_ref().filter(|t| all_done(world, &[(*t).clone()]));
                let Some(ticket) = next else {
                    world.round();
                    continue;
                };
                let run: Vec<&String> = world
                    .runner
                    .verified
                    .iter()
                    .filter(|(t, _)| t == ticket)
                    .flat_map(|(_, gates)| gates)
                    .collect();
                for check in CHECKS {
                    assert!(
                        run.iter().any(|g| *g == check),
                        "{}",
                        world.context(&format!("{check} was not run: {run:?}"))
                    );
                }
                world.converge(60);
                return;
            }
            state @ OnboardState::Failed { .. } => {
                panic!("{}", world.context(&format!("reading failed: {state:?}")));
            }
        }
    }
    panic!("{}", world.context("the setup file never came into force"));
}

/// Where a run is cut off.
#[derive(Clone, Copy, Debug)]
enum Kill {
    Never,
    /// The kernel, right after this step of the world.
    AfterStep(u64),
    /// The kernel, while it carries out this action.
    AtAction(CrashPlan),
    /// The worker, holding this piece of work.
    Worker(usize),
}

struct Run {
    outcome: Outcome,
    steps: u64,
    actions: usize,
    works: usize,
}

fn run(story: fn(&mut World), kill: Kill) -> Run {
    let mut world = World::new(21);
    match kill {
        Kill::Never => {}
        Kill::AfterStep(at) => world.kill_at = Some(at),
        Kill::AtAction(plan) => world.crash_plan = Some(plan),
        Kill::Worker(at) => world.runner.dies_at = Some(at),
    }
    story(&mut world);
    world.check_when_quiet();
    let happened = match kill {
        Kill::Never => world.restarts == 0,
        Kill::AfterStep(_) | Kill::AtAction(_) => world.restarts == 1,
        // Cleared by the death itself, so that a place never reached is not a pass.
        Kill::Worker(_) => world.runner.dies_at.is_none() && !world.runner.died,
    };
    assert!(happened, "{}", world.context(&format!("{kill:?} missed")));
    Run {
        outcome: world.outcome(),
        steps: world.steps,
        actions: world.effects_executed(),
        works: world.runner.played.len(),
    }
}

/// How many tests each story's places are cut into.
const SHARDS: usize = 4;

/// Every place of one story whose number falls to `shard`.
fn sweep(story: fn(&mut World), shard: usize) {
    let calm = run(story, Kill::Never);
    let steps = (1..=calm.steps).map(Kill::AfterStep);
    let points = [
        CrashPoint::Claimed,
        CrashPoint::Called,
        CrashPoint::Recorded,
    ];
    let actions = (0..calm.actions)
        .flat_map(|nth| points.map(|point| Kill::AtAction(CrashPlan { nth, point })));
    let works = (0..calm.works).map(Kill::Worker);
    for kill in steps
        .chain(actions)
        .chain(works)
        .skip(shard)
        .step_by(SHARDS)
    {
        eprintln!("{kill:?}");
        let cut = run(story, kill);
        let (got, want) = (&cut.outcome, &calm.outcome);
        if matches!(kill, Kill::Worker(_)) {
            // Work done again makes other commits; what became of it is the same.
            assert_eq!(got.tickets, want.tickets, "{kill:?}");
            assert_eq!(got.merges_that_moved, want.merges_that_moved, "{kill:?}");
            assert_eq!(got.open_changes, want.open_changes, "{kill:?}");
        } else {
            assert_eq!(got, want, "{kill:?}");
        }
    }
}

macro_rules! sweeps {
    ($($name:ident: $story:ident, $shard:literal;)+) => {
        $(
            /// enforces: INV8
            #[test]
            fn $name() {
                sweep($story, $shard);
            }
        )+
    };
}

sweeps! {
    inv8_a_sentence_is_merged_however_it_is_cut_off_1: sentence, 0;
    inv8_a_sentence_is_merged_however_it_is_cut_off_2: sentence, 1;
    inv8_a_sentence_is_merged_however_it_is_cut_off_3: sentence, 2;
    inv8_a_sentence_is_merged_however_it_is_cut_off_4: sentence, 3;
    inv8_a_setup_comes_into_force_however_it_is_cut_off_1: setup, 0;
    inv8_a_setup_comes_into_force_however_it_is_cut_off_2: setup, 1;
    inv8_a_setup_comes_into_force_however_it_is_cut_off_3: setup, 2;
    inv8_a_setup_comes_into_force_however_it_is_cut_off_4: setup, 3;
}

#[test]
fn a_story_with_no_trouble_reaches_its_end() {
    for story in [sentence, setup] {
        let calm = run(story, Kill::Never);
        assert!(calm.actions > 0 && calm.works > 0);
        eprintln!(
            "{} steps, {} actions, {} works",
            calm.steps, calm.actions, calm.works
        );
    }
}
