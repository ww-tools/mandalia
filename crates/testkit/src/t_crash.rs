//! (c) Crash at every effect boundary (invariant 8, spec 04 section 13). A full scenario runs
//! once without trouble. Then, for each effect it carried out and for each place the executor
//! can die (the effect claimed and not yet called, called and not yet recorded, recorded and
//! not yet applied), it runs again, kills the engine there, starts it again on the same
//! folder, and must come to the same end. A second sweep kills the engine after each step of
//! the world, at any point of the run.
//! enforces: M3 INV7 INV8 L5

use crate::world::{CrashPlan, Outcome, World};
use domain::command::Command;
use engine::CrashPoint;

/// Two changes through the whole flow; the second is cancelled once it has a change request
/// open, so closing a change request and removing a workspace are among the effects.
fn scenario(world: &mut World) {
    let project = world.gated_project("app", "APP");
    let first = world.ticket(&project, "first change");
    let second = world.ticket(&project, "second change");
    world.until(60, "the second ticket has a head", |w| {
        w.read(|s| s.change(&second).is_some())
    });
    world.send(Command::CancelTicket {
        ticket: second.clone(),
    });
    world.until(80, "the first is merged", |w| {
        w.ticket_state(&first) == domain::model::ticket::TicketState::Done
    });
    world.converge(60);
}

struct Run {
    outcome: Outcome,
    effects: usize,
    calls: usize,
    restarts: usize,
}

fn run(plan: Option<CrashPlan>, kill_at: Option<u64>) -> Run {
    let mut world = World::new(7);
    world.crash_plan = plan;
    world.kill_at = kill_at;
    scenario(&mut world);
    // The state a restarted engine reads back is what the disk holds, and it passes every check.
    world.check_when_quiet();
    let calls = crate::universe::lock(&world.universe).calls.len();
    Run {
        outcome: world.outcome(),
        effects: world.effects_executed(),
        calls,
        restarts: world.restarts,
    }
}

#[test]
fn inv8_a_crash_at_every_effect_boundary_ends_where_an_uninterrupted_run_ends() {
    let calm = run(None, None);
    assert_eq!(calm.restarts, 0);
    assert!(
        calm.effects >= 4,
        "the scenario has effects to crash at: {}",
        calm.effects
    );
    eprintln!(
        "{} effects in the calm run, {} calls",
        calm.effects, calm.calls
    );
    let merged = calm.outcome.merges_that_moved;
    assert_eq!(merged, 1, "one change merged: {:?}", calm.outcome);
    for nth in 0..calm.effects {
        for point in [
            CrashPoint::Claimed,
            CrashPoint::Called,
            CrashPoint::Recorded,
        ] {
            let crashed = run(Some(CrashPlan { nth, point }), None);
            let at = format!("crash {point:?} at effect {nth}");
            assert_eq!(crashed.restarts, 1, "{at}: the engine was killed once");
            assert_eq!(crashed.outcome, calm.outcome, "{at}: the same end");
            // At least once: the world was asked again only after a crash that lost the
            // answer; a crash before the call or after the record asks no more than needed.
            let more = crashed.calls - calm.calls;
            match point {
                CrashPoint::Called => assert_eq!(more, 1, "{at}: asked twice"),
                CrashPoint::Claimed | CrashPoint::Recorded => {
                    assert_eq!(more, 0, "{at}: asked exactly as often")
                }
            }
        }
    }
}

#[test]
fn inv8_killing_the_engine_after_any_step_still_ends_in_the_same_place() {
    let calm = run(None, None);
    let steps = {
        let mut world = World::new(7);
        scenario(&mut world);
        world.steps
    };
    // Every third step by default keeps the default run short; the ignored test does all.
    for at in (1..steps).step_by(3) {
        let killed = run(None, Some(at));
        assert_eq!(killed.outcome, calm.outcome, "killed after step {at}");
    }
}

#[test]
#[ignore = "a long run; use --ignored"]
fn inv8_killing_the_engine_after_every_single_step() {
    let calm = run(None, None);
    let steps = {
        let mut world = World::new(7);
        scenario(&mut world);
        world.steps
    };
    for at in 1..steps {
        let killed = run(None, Some(at));
        assert_eq!(killed.outcome, calm.outcome, "killed after step {at}");
    }
}
