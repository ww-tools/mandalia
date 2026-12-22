//! (a) A change request goes from open to merged in simulation, through the real engine, a
//! real store and the fakes: implement, verify (the domain's plan, run by the fake runner on
//! the toy repository), review, merge candidate, the compare-and-swap at the forge.
//! enforces: M3

use crate::world::World;
use domain::model::effect::{EffectKind, EffectState};
use domain::model::ticket::TicketState;

#[test]
fn a_change_ticket_goes_from_open_to_merged() {
    let mut world = World::new(11);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "add the greeting");
    assert_eq!(world.ticket_state(&ticket), TicketState::Open);

    world.until(60, "the ticket is done", |w| {
        w.ticket_state(&ticket) == TicketState::Done
    });
    world.converge(20);

    // The kernel's belief and the forge agree, and `main` holds the change.
    let (main, merged) = world.read(|s| {
        let p = s.project(&project).unwrap();
        (
            p.main.clone().unwrap(),
            s.change(&ticket).map(|c| c.head.clone()),
        )
    });
    assert!(merged.is_some(), "the change is on record");
    let u = crate::universe::lock(&world.universe);
    assert_eq!(u.repos[&project].main, main);
    let files = u.repos[&project].files(&main);
    assert!(
        files.keys().any(|k| k.starts_with("src/APP-1")),
        "the written file reached main: {:?}",
        files.keys().collect::<Vec<_>>()
    );
    assert_eq!(u.merges.iter().filter(|m| m.moved).count(), 1);
    drop(u);

    // Every effect that was queued was carried out and applied.
    let kinds = world.read(|s| {
        s.effects()
            .values()
            .inspect(|e| assert_eq!(e.state, EffectState::Applied))
            .map(|e| matches!(e.kind, EffectKind::ForgeMerge(_)))
            .collect::<Vec<_>>()
    });
    assert!(kinds.iter().any(|m| *m), "a merge effect ran");
}

#[test]
fn many_tickets_in_two_projects_all_get_merged_one_merge_at_a_time() {
    let mut world = World::new(12);
    let a = world.gated_project("alpha", "ALP");
    let b = world.gated_project("beta", "BET");
    let mut tickets = Vec::new();
    for n in 0..4 {
        tickets.push(world.ticket(&a, &format!("alpha change {n}")));
        tickets.push(world.ticket(&b, &format!("beta change {n}")));
    }
    world.converge(120);
    for t in &tickets {
        assert_eq!(world.ticket_state(t), TicketState::Done, "{t}");
    }
    let u = crate::universe::lock(&world.universe);
    assert_eq!(u.merges.iter().filter(|m| m.moved).count(), 8);
}
