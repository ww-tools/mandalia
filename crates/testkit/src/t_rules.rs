//! Rules of the whole loop: what is lost or changed behind the kernel's back is put right by
//! the same tick, and every attempt leaves its record.

use crate::runner::{Act, Rule, StepKind};
use crate::universe::{Mode, lock};
use crate::world::World;
use domain::model::event::EventKind;
use domain::model::ticket::TicketState;
use domain::time::{Money, Span, Time};
use domain::types::ForgeId;
use std::collections::BTreeMap;
use store::EventQuery;

/// enforces: L2
#[test]
fn l02_whatever_is_lost_or_changed_behind_the_kernel_is_put_right_by_the_same_tick() {
    let mut world = World::new(130);
    let project = world.gated_project("app", "APP");
    let tickets: Vec<_> = (0..3)
        .map(|n| world.ticket(&project, &format!("drifts {n}")))
        .collect();
    // The answer of a step is lost, and the kernel forgets everything it held in memory.
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Lose, 1));
    world.round();
    world.restart();
    // Somebody else moves `main`, then the forge goes away for a while.
    world.outside_push(&project, "outside.txt", "not the kernel's\n");
    let forge = ForgeId::parse("local").unwrap();
    lock(&world.universe).forge_mode.insert(forge, Mode::Down);
    for _ in 0..6 {
        world.advance(Span::from_minutes(1));
        world.round();
    }
    // A change request is closed by hand while the forge is coming back.
    lock(&world.universe).open_changes.clear();
    world.heal();
    // No command but the passing of time and the runner's own reports from here on.
    world.converge(300);
    for ticket in &tickets {
        assert_eq!(world.ticket_state(ticket), TicketState::Done, "{ticket}");
        assert_eq!(world.work_failures(ticket), 0, "{ticket}");
    }
}

/// When each attempt's event of one kind was written, by the attempt it names.
fn times_of(world: &World, kind: EventKind) -> BTreeMap<String, Time> {
    let query = EventQuery {
        kinds: vec![kind.as_str().to_string()],
        ..EventQuery::default()
    };
    let page = world
        .engine()
        .read_store(|s| s.events(&query, None, 1000))
        .unwrap();
    assert!(page.next.is_none(), "one page holds them all");
    page.items
        .into_iter()
        .map(|e| {
            let attempt = match e.event.payload["attempt"].as_str() {
                Some(id) => Some(id.to_string()),
                None => e.event.stream.strip_prefix("attempt/").map(str::to_string),
            };
            (attempt.expect("the record names its attempt"), e.event.at)
        })
        .collect()
}

/// enforces: L29
#[test]
fn l29_every_ended_attempt_records_its_time_outcome_cost_and_use() {
    let mut world = World::new(131);
    let project = world.gated_project("app", "APP");
    world.ticket(&project, "one");
    world.runner.cost = Money::from_units(1);
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Crash, 1));
    world.converge(200);
    let began = times_of(&world, EventKind::AttemptLeased);
    let ended = times_of(&world, EventKind::AttemptFinished);
    let spend = world.read(|s| s.spend().to_vec());
    let attempts = world.read(|s| s.attempts().values().cloned().collect::<Vec<_>>());
    assert!(
        attempts.len() >= 4,
        "attempts were made: {}",
        attempts.len()
    );
    for attempt in &attempts {
        let id = attempt.id.to_string();
        // The duration is the time between the two records.
        assert!(began[&id] <= ended[&id], "{id}");
        let outcome = attempt.outcome().expect("it has ended");
        let row = spend.iter().find(|r| r.attempt == attempt.id).unwrap();
        assert_eq!(row.outcome, outcome.class(), "{id}");
        assert_eq!(
            (row.cost, row.tokens_in, row.tokens_out),
            (attempt.cost, attempt.tokens_in, attempt.tokens_out),
            "{id}"
        );
    }
    assert!(
        spend.iter().any(|r| r.tokens_in > 0 && r.tokens_out > 0),
        "the use of the model is recorded"
    );
    let total = spend.iter().fold(Money::ZERO, |sum, r| sum.plus(r.cost));
    assert!(
        total >= Money::from_units(2),
        "the failed try is paid for too"
    );
}
