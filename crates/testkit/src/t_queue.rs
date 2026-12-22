//! The interesting traces of the merge-queue model (`models/merge_queue.rs`, ADR 0004), played
//! on the real kernel: the base moves between candidate and merge, the engine dies between
//! the merge and its record, and the base breaks while a change is at the head of the queue.
//! enforces: INV6 INV7 INV8

use crate::runner::{Act, StepKind, kind_of};
use crate::universe::lock;
use crate::world::{Outcome, World};
use domain::command::{Assignment, Reply};
use domain::model::run::{StepSpec, StepState};
use domain::model::ticket::TicketState;
use domain::types::{ProjectId, TicketId};
use engine::{CrashPoint, OutboxStep};

/// One change whose candidate the runner has been given and not yet reported.
fn at_the_head(seed: u64) -> (World, ProjectId, TicketId, Assignment) {
    let mut world = World::new(seed);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "add the greeting");
    let candidate = world.next_of(StepKind::Merge);
    world.settle();
    (world, project, ticket, candidate)
}

/// Done, not blamed, and `main` holds both the change and what came from outside.
fn assert_merged_on_top(world: &World, project: &ProjectId, ticket: &TicketId, outside: &str) {
    assert_eq!(world.ticket_state(ticket), TicketState::Done);
    assert_eq!(world.work_failures(ticket), 0);
    let main = world.read(|s| s.project(project).unwrap().main.clone().unwrap());
    let u = lock(&world.universe);
    assert_eq!(u.repos[project].main, main);
    let files = u.repos[project].files(&main);
    assert!(files.contains_key(outside), "{:?}", files.keys());
    assert!(
        files.keys().any(|k| k.starts_with("src/APP-1")),
        "{:?}",
        files.keys()
    );
    assert_eq!(u.merges.iter().filter(|m| m.moved).count(), 1);
}

/// The model's "main moves from outside" after the effect is recorded.
#[test]
fn inv6_main_moving_after_the_merge_was_queued_builds_the_candidate_again() {
    let (mut world, project, ticket, candidate) = at_the_head(31);
    world.finish(&candidate, Act::Ok);
    world.outside_push(&project, "outside.txt", "someone else");
    world.converge(60);
    assert_merged_on_top(&world, &project, &ticket, "outside.txt");
    let moved: Vec<bool> = lock(&world.universe)
        .merges
        .iter()
        .map(|m| m.moved)
        .collect();
    assert_eq!(moved, [false, true], "the forge said the base had moved");
}

/// The same move heard of before the candidate is reported: the forge is not even asked.
#[test]
fn inv6_a_candidate_built_on_an_old_main_is_never_offered_to_the_forge() {
    let (mut world, project, ticket, candidate) = at_the_head(32);
    world.outside_push(&project, "outside.txt", "someone else");
    world.finish(&candidate, Act::Ok);
    world.converge(60);
    assert_merged_on_top(&world, &project, &ticket, "outside.txt");
    assert_eq!(lock(&world.universe).count("merge "), 1);
}

/// The model's lost answer: the forge merged, the engine died before writing it down, and
/// `main` moved on before the effect ran again.
#[test]
fn inv7_a_crash_between_the_merge_and_its_record_merges_once() {
    let (mut world, project, ticket, candidate) = at_the_head(33);
    world.finish(&candidate, Act::Ok);
    world.engine().crash_at(Some(CrashPoint::Called));
    assert_eq!(world.engine().run_outbox_once(), OutboxStep::Crashed);
    assert_eq!(lock(&world.universe).count("merge "), 1);
    world.restart();
    assert_ne!(world.ticket_state(&ticket), TicketState::Done);
    world.outside_push(&project, "outside.txt", "someone else");
    world.settle();
    world.converge(60);
    // Applying the late result sets the kernel's `main` back to the candidate. The commit on
    // top of it is one the kernel has seen, so it believes it when told twice.
    world.tick();
    world.tick();
    assert_merged_on_top(&world, &project, &ticket, "outside.txt");
    assert_eq!(lock(&world.universe).count("merge "), 2, "asked again");
    assert_eq!(world.incident_fingerprints(), Vec::<String>::new());
    assert_eq!(world.outcome(), never_crashed(&project), "INV8");
}

/// The same story as the crash test with the record written: what it must end like.
fn never_crashed(project: &ProjectId) -> Outcome {
    let (mut world, _, _, candidate) = at_the_head(33);
    world.finish(&candidate, Act::Ok);
    world.settle();
    world.outside_push(project, "outside.txt", "someone else");
    world.converge(60);
    world.outcome()
}

/// The merge step of a ticket that has not ended.
fn open_merge_step(world: &World, ticket: &TicketId) -> bool {
    world.read(|s| {
        let run = s.ticket(ticket).and_then(|t| t.run);
        let steps = run.and_then(|r| s.run(&r)).map(|r| r.steps.clone());
        steps.unwrap_or_default().iter().any(|id| {
            s.step(id)
                .is_some_and(|s| s.spec == StepSpec::Merge && s.state != StepState::Cancelled)
        })
    })
}

/// The model's "another ticket finds the base broken" while a change is at the head: the head
/// steps aside, the repair goes first, and nobody is blamed.
#[test]
fn l21_a_base_that_breaks_under_the_head_of_the_queue_is_repaired_first() {
    let (mut world, project, first, candidate) = at_the_head(34);
    world.outside_push(&project, "broken.txt", "FAIL tests suite::base");
    let second = world.ticket(&project, "add the farewell");
    let fix_the_base = |w: &World, a: &Assignment| {
        let repair = a
            .ticket
            .as_ref()
            .is_some_and(|t| w.read(|s| s.ticket(t).is_some_and(|t| t.repair)));
        if repair && kind_of(a) == StepKind::Implement {
            Act::Write(vec![("broken.txt".to_string(), "mended".to_string())])
        } else {
            Act::Ok
        }
    };
    for _ in 0..60 {
        if world.read(|s| s.project(&project).unwrap().base_broken.is_some()) {
            break;
        }
        world.advance(domain::time::Span::from_secs(30));
        world.tick_now();
        world.play_deciding(&mut { fix_the_base });
    }
    let repair = world
        .read(|s| s.project(&project).unwrap().base_broken.clone())
        .expect("the base was found broken");
    let queue = world.read(|s| s.project(&project).unwrap().merge_queue.clone());
    assert!(queue.contains(&first), "it keeps its place: {queue:?}");
    assert!(!open_merge_step(&world, &first), "it stepped aside");
    let late = world.finish(&candidate, Act::Ok);
    assert!(matches!(late, Some(Reply::Refused(_))), "{late:?}");

    for _ in 0..200 {
        if [&first, &second, &repair]
            .iter()
            .all(|t| world.ticket_state(t) == TicketState::Done)
        {
            break;
        }
        world.advance(domain::time::Span::from_minutes(1));
        world.tick_now();
        world.play_deciding(&mut { fix_the_base });
    }
    world.converge(30);
    for t in [&first, &second, &repair] {
        assert_eq!(world.ticket_state(t), TicketState::Done, "{t}");
        assert_eq!(world.work_failures(t), 0, "{t}");
    }
    let merged: Vec<TicketId> = lock(&world.universe)
        .merges
        .iter()
        .filter(|m| m.moved)
        .map(|m| m.ticket.clone())
        .collect();
    assert_eq!(merged, [repair, first, second], "the head kept its place");
    assert!(world.read(|s| s.project(&project).unwrap().base_broken.is_none()));
}
