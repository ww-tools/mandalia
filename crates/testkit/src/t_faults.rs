//! (b) Invariants 6 to 9 hold under faults. Every step of every run asserts all invariants
//! (`World::check`), the outbox is audited when it is quiet, and after the faults stop the work
//! comes to rest.
//! enforces: M3

use crate::chaos::Chaos;
use crate::world::World;
use domain::model::draft::{DraftState, OnboardState};
use domain::model::infra::IncidentState;
use std::ops::Range;

/// One run: `steps` steps of faults over three projects, then the faults stop and the work
/// has to come to rest.
fn run(seed: u64, steps: u32) -> Asked {
    let mut world = World::new(seed);
    let a = world.gated_project("alpha", "ALP");
    let b = world.gated_project("beta", "BET");
    let c = world.project("gamma", "GAM", false);
    for n in 0..3 {
        world.ticket(&a, &format!("alpha {n}"));
        world.ticket(&b, &format!("beta {n}"));
        world.ticket(&c, &format!("gamma {n}"));
    }
    let mut chaos = Chaos::new(50, 12);
    for _ in 0..steps {
        world.chaos(&mut chaos);
    }
    world.heal();
    // The slow fakes of the last steps have finished by now.
    std::thread::sleep(std::time::Duration::from_millis(450));
    // A person answers what is still asked; a report that could not be saved may ask more.
    for _ in 0..20 {
        world.round();
        world.answer_one();
    }
    world.converge(400);
    // The code host answers again: what was said about its silence has ended.
    world.round();
    let still_open = world.read(|s| {
        let open = s.incidents().values();
        let open = open.filter(|i| i.state == IncidentState::Open);
        open.map(|i| i.fingerprint.clone())
            .filter(|f| f.starts_with("outage:") || f.starts_with("main-refused:"))
            .collect::<Vec<_>>()
    });
    assert!(
        still_open.is_empty(),
        "{}",
        world.context(&format!("incidents left open: {still_open:?}"))
    );
    let unsettled = world.read(|s| {
        let drafting = s.drafts().values();
        let reading = s.onboardings().values();
        let drafting = drafting.filter(|d| matches!(d.state, DraftState::Drafting { .. }));
        let reading = reading.filter(|o| matches!(o.state, OnboardState::Reading { .. }));
        drafting.count() + reading.count()
    });
    assert_eq!(
        unsettled,
        0,
        "{}",
        world.context("a person is still waiting")
    );
    Asked {
        drafts: world.events(vec!["draft.started".to_string()]).len(),
        setups: world
            .events(vec!["project.onboard_accepted".to_string()])
            .len(),
    }
}

/// What the faults did not stop a person from getting done.
struct Asked {
    drafts: usize,
    setups: usize,
}

#[test]
fn invariants_hold_through_faults_for_a_few_seeds() {
    let (mut drafts, mut setups) = (0, 0);
    for seed in 1..=4 {
        let asked = run(seed, 120);
        drafts += asked.drafts;
        setups += asked.setups;
    }
    assert!(drafts > 0, "no draft was started under faults");
    assert!(setups > 0, "no setup was accepted under faults");
}

/// How many steps each seed of the long soak plays.
const SOAK_STEPS: u32 = 400;

/// The seeds of the long soak, all together. The shards below cover exactly these.
const SOAK_SEEDS: Range<u64> = 1000..1050;

/// Cuts the long soak into tests the runner plays side by side. The ranges are written here
/// and nowhere else: each line makes one test, and `the_soak_shards_join_up` checks that
/// together they are `SOAK_SEEDS`, with no seed left out or played twice.
macro_rules! soak_shards {
    ($($name:ident: $index:literal => $seeds:expr,)+) => {
        const SOAK_SHARDS: &[Range<u64>] = &[$($seeds),+];
        const SOAK_INDEXES: &[usize] = &[$($index),+];

        $(
            #[test]
            #[ignore = "a long run; use --ignored"]
            fn $name() {
                soak($index);
            }
        )+
    };
}

soak_shards! {
    soak_many_seeds_with_faults_1: 0 => 1000..1009,
    soak_many_seeds_with_faults_2: 1 => 1009..1017,
    soak_many_seeds_with_faults_3: 2 => 1017..1025,
    soak_many_seeds_with_faults_4: 3 => 1025..1033,
    soak_many_seeds_with_faults_5: 4 => 1033..1042,
    soak_many_seeds_with_faults_6: 5 => 1042..1050,
}

/// One shard of the long soak. Repeat a failure with its seed:
/// `SIM_SEED=<seed> SIM_RUNS=1 cargo test -p testkit soak -- --ignored`. When either is set,
/// the first shard plays what was asked for and the others have nothing to do.
fn soak(shard: usize) {
    let number = |name: &str| std::env::var(name).ok().and_then(|s| s.parse::<u64>().ok());
    let seeds = match (number("SIM_SEED"), number("SIM_RUNS")) {
        (None, None) => SOAK_SHARDS[shard].clone(),
        (first, count) if shard == 0 => {
            let first = first.unwrap_or(SOAK_SEEDS.start);
            first..first + count.unwrap_or(SOAK_SEEDS.end - SOAK_SEEDS.start)
        }
        _ => return,
    };
    for seed in seeds {
        eprintln!("soak seed {seed}");
        run(seed, SOAK_STEPS);
    }
}

#[test]
fn the_soak_shards_join_up() {
    let mut next = SOAK_SEEDS.start;
    for shard in SOAK_SHARDS {
        assert_eq!(shard.start, next, "a gap or an overlap before {shard:?}");
        assert!(shard.end > shard.start, "an empty shard {shard:?}");
        next = shard.end;
    }
    assert_eq!(
        next, SOAK_SEEDS.end,
        "the last seeds are played by no shard"
    );
    assert_eq!(SOAK_INDEXES, (0..SOAK_SHARDS.len()).collect::<Vec<_>>());
    assert_eq!(
        (SOAK_SEEDS, SOAK_STEPS),
        (1000..1050, 400),
        "the soak got smaller"
    );
}
