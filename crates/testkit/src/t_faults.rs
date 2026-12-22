//! (b) Invariants 6 to 9 hold under faults. Every step of every run asserts all invariants
//! (`World::check`), the outbox is audited when it is quiet, and after the faults stop the work
//! comes to rest.
//! enforces: M3

use crate::chaos::Chaos;
use crate::world::World;

/// One run: `steps` steps of faults over three projects, then the faults stop and the work
/// has to come to rest.
fn run(seed: u64, steps: u32) {
    let mut world = World::new(seed);
    let a = world.gated_project("alpha", "ALP");
    let b = world.gated_project("beta", "BET");
    let c = world.project("gamma", "GAM", false);
    for n in 0..3 {
        world.ticket(&a, &format!("alpha {n}"));
        world.ticket(&b, &format!("beta {n}"));
        world.ticket(&c, &format!("gamma {n}"));
    }
    let mut chaos = Chaos::new(50, 6);
    for _ in 0..steps {
        world.chaos(&mut chaos);
    }
    world.heal();
    // The slow fakes of the last steps have finished by now.
    std::thread::sleep(std::time::Duration::from_millis(450));
    world.converge(400);
}

#[test]
fn invariants_hold_through_faults_for_a_few_seeds() {
    for seed in 1..=4 {
        run(seed, 120);
    }
}

/// A long soak, behind `--ignored`. Repeat a failure with its seed:
/// `SIM_SEED=<seed> cargo test -p testkit soak -- --ignored`.
#[test]
#[ignore = "a long run; use --ignored"]
fn soak_many_seeds_with_faults() {
    let first: u64 = std::env::var("SIM_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1000);
    let count: u64 = std::env::var("SIM_RUNS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(50);
    for seed in first..first + count {
        eprintln!("soak seed {seed}");
        run(seed, 400);
    }
}
