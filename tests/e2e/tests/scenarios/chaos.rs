//! For a set time, kill the kernel, the worker or a step container at random while changes
//! are filed; then let it all settle. Every change is published once and every invariant
//! holds. `sh build/e2e.sh chaos MINUTES` runs it.

use crate::harness::{Options, World, scripted, suite_for_chaos};
use std::time::{Duration, Instant};

/// A small generator with a seed that is printed, so that a run can be told apart.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

fn open_of(world: &World, ids: &[String]) -> usize {
    ids.iter()
        .filter(|id| {
            world
                .try_get(&format!("/api/v1/tickets/{id}"))
                .is_none_or(|t| t["stage"] != "published")
        })
        .count()
}

/// Files one change. False when the kernel did not take it.
fn file_one(world: &World, ids: &mut Vec<String>) -> bool {
    // A title of its own: the same request twice is refused as a repeat.
    let title = format!("A note under chaos, number {}", ids.len() + 1);
    let filed = world.try_file(&title);
    let taken = filed.is_ok();
    ids.extend(filed);
    taken
}

/// Kills the first step container seen. Steps are short, so it watches for a while.
fn kill_a_step(world: &World) -> bool {
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        if let Some(step) = world.steps(None).first() {
            // It may have ended between the look and the kill.
            let killed = std::process::Command::new("docker")
                .args(["kill", step])
                .output();
            if killed.is_ok_and(|o| o.status.success()) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    false
}

#[test]
fn chaos() {
    let Some(suite) = suite_for_chaos() else {
        return;
    };
    let Some(minutes) = suite.chaos_minutes else {
        return;
    };
    let mut world = World::start(&suite, "chaos", &Options::remote());
    for n in 1..=200 {
        let id = format!("HI-{n}");
        world.script(&format!("10-{id}"), &scripted::slow(&id, 8));
    }
    let seed = crate::harness::now_seconds();
    println!("chaos: {minutes} minutes, seed {seed}");
    let mut dice = Dice(seed);
    let mut ids: Vec<String> = Vec::new();
    let mut kills = [0u32; 3];
    let mut round = dice.roll(3);
    let end = Instant::now() + Duration::from_secs(minutes * 60);
    while Instant::now() < end {
        while open_of(&world, &ids) < 3 && file_one(&world, &mut ids) {}
        std::thread::sleep(Duration::from_secs(5 + dice.roll(15)));
        // Each of the three in turn, at a random moment.
        round += 1;
        match round % 3 {
            0 => {
                world.kill_kernel();
                std::thread::sleep(Duration::from_secs(dice.roll(4)));
                world.start_kernel();
                kills[0] += 1;
            }
            1 => {
                world.kill_worker();
                std::thread::sleep(Duration::from_secs(dice.roll(4)));
                world.start_worker();
                kills[1] += 1;
            }
            _ => {
                file_one(&world, &mut ids);
                kills[2] += u32::from(kill_a_step(&world));
            }
        }
    }
    println!(
        "chaos: killed the kernel {} times, the worker {} times, a step {} times; {} changes filed",
        kills[0],
        kills[1],
        kills[2],
        ids.len()
    );
    crate::harness::wait_until("every change published", Duration::from_secs(600), || {
        (open_of(&world, &ids) == 0).then_some(())
    });
    // Each change's one commit is on main once, whatever was killed around its merge.
    let commits: Vec<String> = ids.iter().map(|id| format!("note for {id}")).collect();
    world.merged_once(&commits);
    let records = world.stop_and_read();
    let filed: Vec<&str> = ids.iter().map(String::as_str).collect();
    records.sound(&filed);
    assert!(
        kills.iter().all(|n| *n > 0),
        "each kind was killed: {kills:?}"
    );
    let disrupted = filed
        .iter()
        .filter(|id| {
            records
                .outcomes(id)
                .iter()
                .any(|o| matches!(o, domain::model::attempt::Outcome::Environment(_)))
        })
        .count();
    println!("chaos: {disrupted} changes had a step cut off by a kill");
    assert!(disrupted > 0, "no kill came while a step was running");
    let failures: u32 = filed.iter().map(|id| records.work_failures(id)).sum();
    println!(
        "chaos: all {} published once, invariants hold, work failures {failures}",
        filed.len()
    );
    assert_eq!(failures, 0);
}
