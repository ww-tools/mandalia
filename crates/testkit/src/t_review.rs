//! Defects found by the review of M3: an action that was queued before a ticket was cancelled
//! must not be carried out afterwards.

use crate::runner::{Act, StepKind};
use crate::universe::{Mode, lock};
use crate::world::World;
use domain::command::Command;
use domain::model::effect::{EffectKind, EffectState};
use domain::model::ticket::TicketState;
use domain::time::Span;
use domain::types::ForgeId;

fn pending_of(world: &World, wanted: impl Fn(&EffectKind) -> bool) -> usize {
    world.read(|s| {
        s.effects()
            .values()
            .filter(|e| e.state == EffectState::Pending && wanted(&e.kind))
            .count()
    })
}

/// enforces: INV9 INV6
/// A merge was queued, then the person cancelled the ticket before the executor got to it:
/// `main` must not move for a change that was called off.
#[test]
fn a_merge_queued_for_a_ticket_that_is_then_cancelled_never_reaches_the_forge() {
    let mut world = World::new(901);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "will be called off");
    let candidate = world.next_of(StepKind::Merge);
    // Taken once the forge has been asked where main is (the first tick does it).
    let main_before = world.read(|s| s.project(&project).unwrap().main.clone());
    world.finish(&candidate, Act::Ok);
    assert_eq!(
        pending_of(&world, |k| matches!(k, EffectKind::ForgeMerge(_))),
        1,
        "the merge is queued and not yet carried out"
    );
    world.send(Command::CancelTicket {
        ticket: ticket.clone(),
    });
    world.settle();
    world.converge(30);
    assert_eq!(world.ticket_state(&ticket), TicketState::Cancelled);
    let u = lock(&world.universe);
    assert_eq!(
        u.count("merge "),
        0,
        "the forge was never asked: {:?}",
        u.calls
    );
    assert!(u.merges.is_empty());
    drop(u);
    let main_after = world.read(|s| s.project(&project).unwrap().main.clone());
    assert_eq!(main_before, main_after, "main did not move");
}

/// enforces: INV9
/// The forge is down, so the "open" is tried again later; the ticket is cancelled meanwhile.
/// When the forge returns, no change request may be opened for the cancelled ticket.
#[test]
fn an_open_that_is_retried_after_its_ticket_was_cancelled_is_not_carried_out() {
    let mut world = World::new(902);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "cancelled while the forge is down");
    lock(&world.universe)
        .forge_mode
        .insert(ForgeId::parse("local").unwrap(), Mode::Down);
    let building = world.next_of(StepKind::Implement);
    world.finish(&building, Act::Ok);
    world.settle();
    assert!(
        pending_of(&world, |k| matches!(k, EffectKind::ForgeOpenChange { .. })) == 1,
        "the open is waiting for its next try"
    );
    world.send(Command::CancelTicket {
        ticket: ticket.clone(),
    });
    world.heal();
    world.advance(Span::from_minutes(45));
    world.settle();
    world.converge(30);
    let u = lock(&world.universe);
    assert!(
        u.open_changes.is_empty(),
        "a change request was left open: {:?}",
        u.calls
    );
    let close = u.calls.iter().rposition(|c| c.starts_with("close "));
    let open = u.calls.iter().rposition(|c| c.starts_with("open "));
    assert!(
        close.zip(open).is_none_or(|(c, o)| o < c),
        "an open came after the close: {:?}",
        u.calls
    );
}

/// enforces: R9
/// A forge that refuses to close a change request is an incident (the domain treats the
/// refusal as done), not silence.
#[test]
fn a_forge_that_refuses_to_close_a_change_request_is_an_incident() {
    let mut world = World::new(903);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "cancelled, close refused");
    let building = world.next_of(StepKind::Implement);
    world.finish(&building, Act::Ok);
    world.settle();
    lock(&world.universe)
        .forge_mode
        .insert(ForgeId::parse("local").unwrap(), Mode::SaysNo);
    world.send(Command::CancelTicket {
        ticket: ticket.clone(),
    });
    world.settle();
    assert_eq!(
        world.incidents_named(&format!("close-refused:{ticket}")),
        1,
        "{:?}",
        world.incident_fingerprints()
    );
}
