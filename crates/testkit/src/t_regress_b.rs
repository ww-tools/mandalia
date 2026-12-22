//! The regression scenarios R11 to R20 (see `t_regress_a` for R1 to R10).

use crate::runner::{Act, Rule, StepKind};
use crate::universe::lock;
use crate::world::{World, WorldOptions};
use domain::command::{Command, NewTicket};
use domain::model::account::{Reading, UsageWindow};
use domain::model::attempt::{EnvDetail, Outcome};
use domain::model::infra::IncidentKind;
use domain::model::ticket::{TicketKind, TicketState};
use domain::output::{Criterion, DiagnoseOutput};
use domain::policy::Policy;
use domain::state::HoldReason;
use domain::time::{Money, Span};
use domain::types::{AccountId, Priority, TicketId};
use engine::Housekeeping;

fn roomy() -> Policy {
    let mut policy = Policy::default();
    policy.limits.per_project = 8;
    policy.limits.max_parallel = 8;
    policy
}

fn criteria() -> Vec<Criterion> {
    vec![Criterion::Command {
        run: "true".to_string(),
        says: "it passes".to_string(),
    }]
}

fn questions(world: &World) -> usize {
    world.read(|s| {
        s.tickets()
            .values()
            .filter(|t| matches!(t.kind, TicketKind::Question(_)))
            .count()
    })
}

// ------------------------------------------------------------------------------------ R11

/// enforces: R11
/// The kernel half: cancelling one of four running tickets stops exactly one attempt, the
/// others are untouched. Stopping the container itself is the sandbox layer's (M5).
#[test]
fn r11_cancelling_one_of_four_running_tickets_stops_exactly_one_attempt() {
    let mut world = World::with(
        111,
        WorldOptions {
            policy: Some(roomy()),
            ..WorldOptions::default()
        },
    );
    let project = world.project("app", "APP", false);
    let tickets: Vec<TicketId> = (0..4)
        .map(|n| world.ticket(&project, &format!("job number {n}")))
        .collect();
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Hang, 4));
    world.until(10, "four attempts run", |w| w.runner.hung.len() == 4);
    let victim = world
        .read(|s| {
            s.attempts()
                .values()
                .find(|a| a.ticket.as_ref() == Some(&tickets[1]) && a.is_live())
                .map(|a| a.id)
        })
        .expect("the attempt of the second ticket");
    world.send(Command::CancelTicket {
        ticket: tickets[1].clone(),
    });
    let stop = world.heartbeat();
    assert_eq!(stop, vec![victim], "exactly one attempt is to be stopped");
    let live = world.read(|s| s.attempts().values().filter(|a| a.is_live()).count());
    assert_eq!(live, 3, "the other three keep running");
}

// ------------------------------------------------------------------------------------ R12

/// enforces: R12
#[test]
fn r12_a_backup_that_cannot_be_made_is_an_incident_at_the_first_miss_and_a_good_one_restores() {
    let mut options = WorldOptions::default();
    options.config.housekeeping = Some(Housekeeping::default());
    let mut world = World::with(112, options);
    let project = world.project("app", "APP", false);
    world.ticket(&project, "some work");
    world.tick();
    let first = world
        .engine()
        .read_store(|s| s.backups().expect("backups").len());
    assert_eq!(first, 1, "the first tick made a backup");
    let name = world
        .engine()
        .read_store(|s| s.backups().expect("backups")[0].name.clone());
    let scratch = world.root.join("scratch-restore");
    let verified = world
        .engine()
        .read_store(|s| s.verify_backup(&name, &scratch))
        .expect("the backup restores and compares");
    assert!(verified.tables > 0 && verified.rows > 0);
    // Put a file where the backups folder should be, then let the next backup fall due.
    let dir = world.engine().read_store(|s| s.layout().backups.clone());
    std::fs::remove_dir_all(&dir).expect("remove the folder");
    std::fs::write(&dir, b"not a folder").expect("block the folder");
    world.advance(Span::from_hours(25));
    world.tick_now();
    assert_eq!(
        world.incidents_named("backup-missed"),
        1,
        "an incident at the first miss"
    );
    world.advance(Span::from_hours(2));
    world.tick_now();
    assert_eq!(
        world.incidents_named("backup-missed"),
        1,
        "the same incident, counted again"
    );
}

// ------------------------------------------------------------------------------------ R13

fn windows(percent: u32, resets: domain::time::Time) -> Reading {
    Reading::Windows(vec![UsageWindow {
        name: "5h".to_string(),
        percent,
        resets,
    }])
}

/// enforces: R13 L27
#[test]
fn r13_a_reading_over_the_reserve_holds_agent_steps_until_the_reset_with_no_command() {
    let mut world = World::new(113);
    let project = world.project("app", "APP", false);
    world.ticket(&project, "wait for the reset");
    let resets = world.now().plus(Span::from_hours(3));
    lock(&world.universe)
        .readings
        .insert(AccountId::scripted(), windows(85, resets));
    assert!(world.poll_meters() >= 1);
    world.tick();
    assert!(
        world.claim().is_empty(),
        "85% used leaves less than the 20% reserve"
    );
    let (reason, until) = world.read(|s| {
        let hold = s.holds().values().next().expect("a hold");
        (hold.reason.clone(), hold.until)
    });
    assert_eq!(
        (reason, until),
        (HoldReason::Budget(AccountId::scripted()), Some(resets))
    );
    // Nobody says anything; the clock passes the reset, and the next reading is low.
    world.advance(Span::from_hours(3).plus(Span::from_secs(1)));
    lock(&world.universe).readings.insert(
        AccountId::scripted(),
        windows(5, resets.plus(Span::from_hours(5))),
    );
    world.poll_meters();
    world.tick_now();
    assert_eq!(world.claim().len(), 1, "work resumes by itself");
}

/// enforces: R13 L27
#[test]
fn r13_a_usage_limit_in_the_middle_of_an_attempt_is_budget_not_work() {
    let mut world = World::new(123);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "limit hit");
    let a = world.next_of(StepKind::Implement);
    let resets = world.now().plus(Span::from_hours(5));
    world.finish(&a, Act::UsageLimit(Some(resets)));
    assert_eq!(
        world.read(|s| s.attempt(&a.attempt).and_then(|x| x.outcome().cloned())),
        Some(Outcome::Budget)
    );
    assert_eq!(world.work_failures(&ticket), 0);
}

// ------------------------------------------------------------------------------------ R14

/// enforces: R14 L26
#[test]
fn r14_self_work_at_its_share_waits_except_p0_and_product_work_goes_on() {
    let mut policy = roomy();
    policy.budget.weekly_floor = Money::from_units(10);
    let mut world = World::with(
        114,
        WorldOptions {
            policy: Some(policy),
            ..WorldOptions::default()
        },
    );
    let kernel = world.project("kern", "KRN", true);
    let product = world.project("app", "APP", false);
    let first = world.ticket(&kernel, "self work one");
    world.runner.cost = Money::from_units(3);
    let a = world.next_of(StepKind::Implement);
    assert_eq!(a.ticket.as_ref(), Some(&first));
    world.finish(&a, Act::Ok);
    world.runner.cost = Money::ZERO;
    // The share is 20% of a floor of $10: $2. One kernel attempt spent $3.
    let more = world.ticket(&kernel, "self work two");
    let mut urgent = NewTicket::change(kernel.clone(), "self work urgent", criteria());
    urgent.priority = Priority::P0;
    let urgent = world.create(urgent);
    let other = world.ticket(&product, "customer work");
    world.advance(Span::from_secs(30));
    world.tick_now();
    let offered: Vec<TicketId> = world
        .claim()
        .iter()
        .filter_map(|a| a.ticket.clone())
        .collect();
    assert!(offered.contains(&urgent), "p0 is exempt: {offered:?}");
    assert!(
        offered.contains(&other),
        "product work goes on: {offered:?}"
    );
    assert!(!offered.contains(&more), "self work two waits: {offered:?}");
    let held = world.read(|s| {
        s.holds()
            .values()
            .filter(|h| h.reason == HoldReason::SelfWorkShare)
            .all(|h| h.until.is_some())
    });
    assert!(held, "a held ticket always says until when");
    // A sprint lifts the share.
    let mut policy = world.read(|s| s.policy().clone());
    policy.budget.self_work_sprint_until = Some(world.now().plus(Span::from_hours(2)));
    world.send(Command::SetPolicy(Box::new(policy)));
    world.advance(Span::from_secs(30));
    world.tick_now();
    let offered: Vec<TicketId> = world
        .claim()
        .iter()
        .filter_map(|a| a.ticket.clone())
        .collect();
    assert!(
        offered.contains(&more),
        "the sprint lets it go: {offered:?}"
    );
}

// ------------------------------------------------------------------------------------ R15

/// enforces: R15
#[test]
fn r15_two_changes_that_pass_alone_and_fail_together_never_turn_main_red() {
    let mut world = World::new(115);
    let project = world.gated_project("app", "APP");
    let a = world.ticket(&project, "first clash");
    let b = world.ticket(&project, "second clash");
    for (ticket, file) in [(&a, "clash-a.txt"), (&b, "clash-b.txt")] {
        let clash = Act::Write(vec![(file.to_string(), "CLASH shared".to_string())]);
        let fixed = Act::Write(vec![(file.to_string(), "fixed".to_string())]);
        for act in [clash, fixed] {
            world
                .runner
                .script
                .push(Rule::times(StepKind::Implement, act, 1).for_ticket(ticket));
        }
    }
    // Every step of the way the World checks that the forge's main is never a red tree.
    world.converge(300);
    assert_eq!(world.ticket_state(&a), TicketState::Done);
    assert_eq!(world.ticket_state(&b), TicketState::Done);
    let failures = world.work_failures(&a) + world.work_failures(&b);
    assert_eq!(failures, 1, "the second one went back to rework once");
}

// ------------------------------------------------------------------------------------ R16

/// enforces: R16
#[test]
fn r16_a_base_that_moves_three_times_is_rebuilt_each_time_and_merged() {
    let mut world = World::new(116);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "persistent");
    lock(&world.universe).lag_base_moved = 3;
    world.converge(300);
    assert_eq!(world.ticket_state(&ticket), TicketState::Done);
    assert_eq!(world.incidents_named("merge-rounds"), 0);
    assert!(world.read(|s| {
        !s.incidents()
            .values()
            .any(|i| i.kind == IncidentKind::MergeRounds)
    }));
}

/// enforces: R16
#[test]
fn r16_past_the_bound_there_is_an_incident_and_a_bounded_wait_that_ends_in_a_park() {
    let mut world = World::new(126);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "never lands");
    lock(&world.universe).lag_base_moved = 1000;
    world.until(300, "the incident", |w| {
        w.read(|s| {
            s.incidents()
                .values()
                .any(|i| i.kind == IncidentKind::MergeRounds)
        })
    });
    assert_ne!(world.ticket_state(&ticket), TicketState::Done);
    let wait = world.read(|s| s.waits().values().next().map(|w| w.deadline()));
    assert!(wait.is_some_and(|d| d > world.now()), "a bounded wait");
    let limit = world.read(|s| s.policy().timeouts.incident_wait);
    world.advance(limit.plus(Span::from_secs(1)));
    world.tick_now();
    world.settle();
    world.tick();
    assert_eq!(world.ticket_state(&ticket), TicketState::Parked);
}

// ------------------------------------------------------------------------------------ R17

fn rewrite() -> DiagnoseOutput {
    DiagnoseOutput::Rewrite {
        why: "the request was unclear".to_string(),
        body: "a clear request".to_string(),
        criteria: criteria(),
    }
}

/// enforces: R17
#[test]
fn r17_the_diagnosis_rewrite_is_applied_by_code_and_no_question_is_asked() {
    let mut world = World::new(117);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "unclear");
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Crash, 3));
    world
        .runner
        .script
        .push(Rule::always(StepKind::Diagnose, Act::Diagnose(rewrite())));
    world.converge(200);
    assert_eq!(questions(&world), 0, "no question was made");
    let (body, state, diagnoses) = world.read(|s| {
        let t = s.ticket(&ticket).expect("the ticket");
        (t.body.clone(), t.state, t.diagnoses)
    });
    assert_eq!(body, "a clear request");
    assert_eq!(state, TicketState::Done);
    assert_eq!(diagnoses, 1);
}

/// enforces: R17
#[test]
fn r17_a_diagnosis_that_names_the_environment_is_an_incident_not_a_question() {
    let mut world = World::new(127);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "blame the machine");
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Crash, 3));
    world.runner.script.push(Rule::always(
        StepKind::Diagnose,
        Act::Diagnose(DiagnoseOutput::Environment {
            what: "the disk is full".to_string(),
        }),
    ));
    world.converge(300);
    assert!(world.read(|s| {
        s.incidents()
            .values()
            .any(|i| i.kind == IncidentKind::Environment)
    }));
    assert_eq!(questions(&world), 0);
    assert_eq!(world.ticket_state(&ticket), TicketState::Done);
}

// ------------------------------------------------------------------------------------ R18

/// enforces: R18
#[test]
fn r18_an_empty_queue_for_a_simulated_day_makes_no_attempt_and_spends_nothing() {
    let mut world = World::new(118);
    world.project("app", "APP", false);
    let events = |w: &World| {
        w.engine()
            .read_store(|s| {
                s.events(&store::EventQuery::default(), None, 1000)
                    .map(|p| p.items.len())
            })
            .expect("events")
    };
    let before = events(&world);
    for n in 0..1440 {
        world.advance(Span::from_secs(60));
        world.tick_now();
        if n % 60 == 0 {
            assert!(world.claim().is_empty());
        }
    }
    assert!(world.read(|s| s.attempts().is_empty()));
    assert!(world.read(|s| s.spend().is_empty()));
    assert!(world.read(|s| s.incidents().is_empty()));
    assert_eq!(
        world.effects_executed(),
        0,
        "nothing was asked of any adapter"
    );
    assert_eq!(events(&world), before, "an idle tick writes no audit event");
}

// ------------------------------------------------------------------------------------ R19

/// enforces: R19
/// Shown: a truncated agent result and a workspace deleted under a running step each become a
/// classed outcome and the loop goes on; one damaged blob is found by the store's scan and
/// the kernel keeps working.
#[test]
fn r19_a_truncated_result_a_lost_workspace_and_a_damaged_blob_never_stop_the_loop() {
    let mut world = World::new(119);
    let project = world.gated_project("app", "APP");
    let cut = world.ticket(&project, "result cut short");
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::NoResult, 1).for_ticket(&cut));
    let a = world.next_of(StepKind::Implement);
    assert_eq!(a.ticket.as_ref(), Some(&cut));
    world.finish(&a, Act::NoResult);
    let outcome = world.read(|s| s.attempt(&a.attempt).and_then(|x| x.outcome().cloned()));
    assert!(
        matches!(outcome, Some(Outcome::Work(_))),
        "a classed outcome: {outcome:?}"
    );

    let lost = world.ticket(&project, "workspace deleted");
    let verify = world.next_of(StepKind::Verify);
    assert_eq!(verify.ticket.as_ref(), Some(&lost));
    let workspace = lock(&world.universe).branches.remove(&lost);
    world.finish(&verify, Act::Ok);
    // The runner makes a new workspace for the retry.
    if let Some(branch) = workspace {
        lock(&world.universe).branches.insert(lost.clone(), branch);
    }
    let outcome = world.read(|s| {
        s.attempt(&verify.attempt)
            .and_then(|x| x.outcome().cloned())
    });
    assert_eq!(outcome, Some(Outcome::Environment(EnvDetail::EngineError)));

    let hash = world
        .engine()
        .read_store(|s| s.blobs().put(b"one blob that will be damaged"))
        .expect("a blob");
    let blobs = world.engine().read_store(|s| s.layout().blobs.clone());
    let path = blobs.join(&hash.as_str()[..2]).join(hash.as_str());
    let found = path.is_file();
    if found {
        std::fs::write(&path, b"damaged").expect("damage it");
        let report = world
            .engine()
            .read_store(|s| s.blobs().check_all())
            .expect("the scan itself works");
        assert_eq!(report.damaged, vec![hash]);
    }
    assert!(
        found,
        "the blob folder is where this test expects it: {}",
        path.display()
    );
    world.converge(300);
    assert_eq!(world.ticket_state(&cut), TicketState::Done);
    assert_eq!(world.ticket_state(&lost), TicketState::Done);
}

// ------------------------------------------------------------------------------------ R20

/// enforces: R20 L29
#[test]
fn r20_every_attempt_records_the_kernel_version_that_made_its_brief() {
    let mut world = World::new(120);
    let project = world.gated_project("app", "APP");
    world.ticket(&project, "one");
    world.ticket(&project, "two");
    world.converge(200);
    let rows: Vec<(String, u32)> = world.read(|s| {
        s.attempts()
            .values()
            .map(|a| (a.kernel_version.clone(), a.brief_version))
            .collect()
    });
    assert!(rows.len() >= 6, "attempts were made: {}", rows.len());
    let brief = rows[0].1;
    for (kernel, version) in &rows {
        assert_eq!(
            kernel,
            env!("CARGO_PKG_VERSION"),
            "the running release's version"
        );
        assert_eq!(*version, brief, "one brief template for every step");
    }
}
