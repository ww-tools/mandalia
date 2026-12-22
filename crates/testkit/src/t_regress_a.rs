//! The regression scenarios R1 to R10 of spec 07 section 4, played through the real engine
//! (real store, simulated world). Each test is named for its scenario. The scenarios that the
//! kernel without containers cannot show are not here; the report lists them with the layer
//! that carries them.

use crate::runner::{Act, Rule, StepKind};
use crate::universe::lock;
use crate::world::{World, WorldOptions, gated_manifest, roomy};
use domain::command::{AgentEnd, AgentReport, Command, Reply, Report};
use domain::manifest::Manifest;
use domain::model::attempt::{EnvDetail, Outcome, WorkDetail};
use domain::model::infra::IncidentKind;
use domain::model::ticket::{TicketKind, TicketState};
use domain::output::{AgentClaim, AgentOutput, ImplementOutput, Question};
use domain::policy::Policy;
use domain::time::{Money, Span};
use domain::types::TicketId;

fn world_with(seed: u64, policy: Policy, capacity: u32) -> World {
    World::with(
        seed,
        WorldOptions {
            policy: Some(policy),
            runner_capacity: capacity,
            ..WorldOptions::default()
        },
    )
}

fn outcome_of(world: &World, attempt: &domain::types::AttemptId) -> Option<Outcome> {
    world.read(|s| s.attempt(attempt).and_then(|a| a.outcome().cloned()))
}

// ------------------------------------------------------------------------------------- R1

/// enforces: R1
#[test]
fn r01_two_hung_gates_are_ended_at_the_no_progress_timeout_and_the_other_tickets_proceed() {
    let mut world = world_with(101, roomy(), 4);
    let project = world.gated_project("app", "APP");
    let hung: Vec<TicketId> = (0..2)
        .map(|n| world.ticket(&project, &format!("hangs {n}")))
        .collect();
    world
        .runner
        .script
        .push(Rule::times(StepKind::Verify, Act::Hang, 2));
    world.until(20, "both gates hang", |w| w.runner.hung.len() == 2);
    let gates = world.runner.hung.clone();
    let others: Vec<TicketId> = (0..24)
        .map(|n| world.ticket(&project, &format!("waiting {n}")))
        .collect();
    world.advance(Span::from_secs(30));
    world.tick_now();
    assert!(
        world.claim().is_empty(),
        "the two hung gates hold all of the runner's capacity"
    );
    // Eleven minutes pass. The runner says it is running both, and they show no output: a
    // lease renewal is not progress (L30).
    for _ in 0..44 {
        world.advance(Span::from_secs(15));
        world.heartbeat();
    }
    world.tick_now();
    for gate in &gates {
        assert_eq!(
            outcome_of(&world, gate),
            Some(Outcome::Environment(EnvDetail::TimeoutInfra)),
            "ended at the no-progress timeout and classed environment"
        );
    }
    for t in &hung {
        assert_eq!(
            world.work_failures(t),
            0,
            "no ticket loses a work-failure count"
        );
    }
    let cancelled = world.heartbeat();
    assert_eq!(cancelled.len(), 2, "the runner is told to stop both");
    world.converge(200);
    for t in hung.iter().chain(&others) {
        assert_eq!(world.ticket_state(t), TicketState::Done, "{t}");
        assert_eq!(world.work_failures(t), 0);
    }
}

// ------------------------------------------------------------------------------------- R2

/// enforces: R2
#[test]
fn r02_a_kernel_restart_between_verify_and_review_dispatches_the_review_on_the_next_tick() {
    let mut world = World::new(102);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "green and waiting");
    let verify = world.next_of(StepKind::Verify);
    assert_eq!(verify.ticket.as_ref(), Some(&ticket));
    world.finish(&verify, Act::Ok);
    assert!(world.read(|s| s.change(&ticket).is_some_and(|c| c.verified)));
    // The kernel goes away before it dispatched the review, and comes back.
    world.restart();
    world.advance(Span::from_secs(30));
    world.tick_now();
    let offered = world.claim();
    assert!(
        offered
            .iter()
            .any(|a| crate::runner::kind_of(a) == StepKind::Review
                && a.ticket.as_ref() == Some(&ticket)),
        "the review is dispatched on the next tick: {:?}",
        offered
            .iter()
            .map(crate::runner::kind_of)
            .collect::<Vec<_>>()
    );
}

// ------------------------------------------------------------------------------------- R3

/// enforces: R3
#[test]
fn r03_a_ready_ticket_held_with_no_reason_makes_a_stall_incident_within_three_ticks() {
    let mut world = World::new(103);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "stuck for ever");
    // A bug injected through a test hook: a hold that never clears and gives no reason.
    assert_eq!(
        world.send(Command::InjectStuckHold {
            ticket: ticket.clone()
        }),
        Reply::Done
    );
    for _ in 0..2 {
        world.tick();
        world.heartbeat();
    }
    assert_eq!(world.incidents_named("stall"), 0, "not yet");
    world.tick();
    let (kind, subjects, replay) = world.read(|s| {
        let incident = s.incidents().values().next().expect("a stall incident");
        (incident.kind, incident.subjects.clone(), incident.replay)
    });
    assert_eq!(kind, IncidentKind::Stall);
    assert!(subjects.contains(&format!("ticket/{ticket}")));
    assert!(replay.is_some(), "the incident names the ticks to replay");
    assert!(world.claim().is_empty(), "the stuck ticket really is held");
}

/// enforces: R3 L3
/// Work that is taken just after each tick is moving, though every tick finds a new step ready.
#[test]
fn r03_a_step_ready_at_every_tick_and_taken_each_time_is_no_stall() {
    let mut world = World::new(133);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "one step after another");
    world.until(60, "merged", |w| {
        w.ticket_state(&ticket) == TicketState::Done
    });
    assert_eq!(world.incidents_named("stall"), 0);
}

// ------------------------------------------------------------------------------------- R4

/// enforces: R4
/// Shown here: an invalid value is refused, the old one is kept and the kernel keeps ticking.
/// The warning for an unknown key is the `config` crate's.
#[test]
fn r04_an_invalid_policy_or_manifest_is_refused_the_old_one_is_kept_and_the_kernel_ticks_on() {
    let mut world = World::new(104);
    let project = world.gated_project("app", "APP");
    let before = world.read(|s| serde_json::to_string(s).expect("a state"));
    let mut bad_policy = Policy::default();
    bad_policy.limits.max_parallel = 0;
    let reply = world.send(Command::SetPolicy(Box::new(bad_policy)));
    assert!(
        matches!(&reply, Reply::Refused(r) if r.code == domain::command::RefusalCode::InvalidPolicy),
        "{reply:?}"
    );
    // A manifest for another project (its numbers are checked when it is read from text).
    let bad_manifest: Manifest = gated_manifest("OTH");
    let reply = world.send(Command::SetManifest {
        project: project.clone(),
        manifest: Box::new(bad_manifest),
    });
    assert!(
        matches!(&reply, Reply::Refused(r) if r.code == domain::command::RefusalCode::InvalidManifest),
        "{reply:?}"
    );
    let after = world.read(|s| serde_json::to_string(s).expect("a state"));
    assert_eq!(
        before, after,
        "the old configuration is kept, byte for byte"
    );
    let ticket = world.ticket(&project, "still working");
    world.until(60, "the kernel still gets work done", |w| {
        w.ticket_state(&ticket) == TicketState::Done
    });
}

// ------------------------------------------------------------------------------------- R6

fn waiting_report(question: bool) -> Report {
    let q = Question {
        text: "which database?".to_string(),
        options: vec!["sqlite".to_string(), "postgres".to_string()],
        recommended: 0,
        reversible: false,
        effects: Vec::new(),
    };
    Report::Agent(Box::new(AgentReport {
        end: AgentEnd::Finished,
        result: Some(AgentOutput::Implement(ImplementOutput {
            claim: AgentClaim::Blocked,
            summary: "need an answer".to_string(),
            plain_summary: "need an answer".to_string(),
            evidence: Vec::new(),
            questions: if question { vec![q] } else { Vec::new() },
            discovered: Vec::new(),
        })),
        invalid: Vec::new(),
        head: None,
        cost: Money::ZERO,
        tokens_in: 0,
        tokens_out: 0,
        inputs_opened: Vec::new(),
        inputs_offered: Vec::new(),
        notes_cut: false,
        files: Vec::new(),
        usage: Vec::new(),
        cost_known: true,
    }))
}

/// enforces: R6
#[test]
fn r06_a_ticket_whose_agent_always_waits_is_bounded_by_its_wait_deadline_then_parked() {
    let mut world = World::new(106);
    let project = world.project("app", "APP", false);
    let asker = world.ticket(&project, "stuck on a question");
    world.runner.script.push(
        Rule::always(
            StepKind::Implement,
            Act::Raw(Box::new(waiting_report(true))),
        )
        .for_ticket(&asker),
    );
    world.until(10, "the agent said it waits", |w| {
        w.read(|s| {
            s.tickets()
                .values()
                .any(|t| matches!(t.kind, TicketKind::Question(_)))
        })
    });
    // Nobody answers. The wait has a deadline; after it the ticket parks, and only once.
    world.advance(Span::from_days(8));
    world.tick_now();
    assert_eq!(world.ticket_state(&asker), TicketState::Parked);
    assert!(world.read(|s| s.waits().is_empty()));
    let attempts = world.read(|s| s.attempts().len());
    assert!(
        attempts <= 2,
        "it did not go round and round: {attempts} attempts"
    );
}

/// enforces: R6
#[test]
fn r06_a_change_that_always_fails_review_parks_at_the_cap_with_its_cost_under_the_ceiling() {
    let mut world = World::new(116);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "never good enough");
    world.runner.cost = Money::from_micros(500_000);
    world.runner.script.push(
        Rule::always(
            StepKind::Review,
            Act::Findings(vec![domain::output::Finding {
                kind: domain::output::FindingKind::Defect,
                blocking: true,
                file: Some("src/a.rs".to_string()),
                line: Some(1),
                claim: "it breaks".to_string(),
                evidence: "cargo test: 1 failed".to_string(),
                class: None,
            }]),
        )
        .for_ticket(&ticket),
    );
    world.until(200, "the ticket parks", |w| {
        w.ticket_state(&ticket) == TicketState::Parked
    });
    let (failures, cost, ceiling, kept) = world.read(|s| {
        let t = s.ticket(&ticket).expect("the ticket");
        (
            t.work_failures(),
            t.cost,
            s.policy().ceiling(domain::types::Profile::Standard),
            s.eval_cases().iter().any(|c| c.ticket == ticket),
        )
    });
    assert_eq!(failures, 6, "it stopped at the cap");
    assert!(cost < ceiling, "and cost less than its ceiling: {cost}");
    assert!(kept, "a parked ticket is kept as an evaluation case");
}

// ------------------------------------------------------------------------------------- R7

/// enforces: R7
#[test]
fn r07_three_environment_outcomes_then_one_work_outcome_leave_the_profile_alone() {
    let mut world = World::new(107);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "flaky world");
    for detail in [
        EnvDetail::ImageError,
        EnvDetail::EngineError,
        EnvDetail::TimeoutInfra,
    ] {
        world.advance(Span::from_minutes(40));
        let a = world.next_of(StepKind::Implement);
        world.finish(&a, Act::Infra(detail));
        assert_eq!(world.work_failures(&ticket), 0);
    }
    world.advance(Span::from_minutes(40));
    let a = world.next_of(StepKind::Implement);
    world.finish(&a, Act::Crash);
    let (failures, profile, step_profile, attempts) = world.read(|s| {
        let t = s.ticket(&ticket).expect("the ticket");
        let step = s.step(&a.step).expect("the step");
        (
            t.work_failures(),
            t.profile,
            step.profile,
            step.attempts.len(),
        )
    });
    assert_eq!(failures, 1);
    assert_eq!(profile, domain::types::Profile::Standard);
    assert_eq!(
        step_profile,
        domain::types::Profile::Standard,
        "no raise before the second"
    );
    assert_eq!(attempts, 4);
}

// ------------------------------------------------------------------------------------- R8

/// enforces: R8
#[test]
fn r08_a_new_test_that_fails_intermittently_is_work_not_flaky() {
    let mut world = World::new(108);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "adds a shaky test");
    world.runner.script.push(
        Rule::times(
            StepKind::Implement,
            Act::Write(vec![(
                "tests/shaky.txt".to_string(),
                "FLAKY tests tests/shaky.txt".to_string(),
            )]),
            1,
        )
        .for_ticket(&ticket),
    );
    let verify = world.next_of(StepKind::Verify);
    world.finish(&verify, Act::Ok);
    assert_eq!(
        outcome_of(&world, &verify.attempt),
        Some(Outcome::Work(WorkDetail::GateFailed)),
        "the test is the change's own: work, not flaky"
    );
    assert!(
        world.read(|s| s.flakes().is_empty()),
        "nothing went into the flake registry"
    );
    assert_eq!(world.work_failures(&ticket), 1);
}

/// enforces: R8
/// The other half: a test that was already on `main` and fails once and then passes is flaky
/// for the environment, and is entered in the registry.
#[test]
fn r08_an_old_test_that_fails_once_and_then_passes_is_flaky_and_goes_into_the_registry() {
    let mut world = World::new(118);
    let project = world.gated_project("app", "APP");
    world.outside_push(&project, "tests/old.txt", "FLAKY tests tests/old.txt");
    let ticket = world.ticket(&project, "an ordinary change");
    let verify = world.next_of(StepKind::Verify);
    world.finish(&verify, Act::Ok);
    assert_eq!(
        outcome_of(&world, &verify.attempt),
        Some(Outcome::Environment(EnvDetail::Flaky))
    );
    assert_eq!(world.work_failures(&ticket), 0);
    assert_eq!(world.read(|s| s.flakes().len()), 1);
}

// ------------------------------------------------------------------------------------- R9

/// enforces: R9
/// The forge of one project errors on every call; the other project, on another forge, keeps
/// working; the incidents name only what is stuck, once, however many tries it took; when the
/// forge comes back the merge goes through. The incident is there before the tenth minute: the
/// rule is six failures in a row or five minutes of outage, whichever comes first.
fn outage(seed: u64) -> (World, Vec<String>, usize) {
    let mut world = World::with(
        seed,
        WorldOptions {
            forges: vec!["local", "other"],
            ..WorldOptions::default()
        },
    );
    let down = world.add_project("down", "DWN", false, "local", Some(gated_manifest("DWN")));
    let up = world.add_project("up", "UPP", false, "other", Some(gated_manifest("UPP")));
    let stuck = world.ticket(&down, "needs its forge");
    let fine = world.ticket(&up, "has a good forge");
    lock(&world.universe).forge_mode.insert(
        domain::types::ForgeId::parse("local").expect("a forge id"),
        crate::universe::Mode::Down,
    );
    let started = world.now();
    let mut found_after = None;
    for _ in 0..40 {
        world.round();
        if found_after.is_none()
            && world
                .incident_fingerprints()
                .iter()
                .any(|f| f.starts_with("outage:"))
        {
            found_after = Some(world.now().since(started));
        }
    }
    let found_after = found_after.expect("the outage became an incident");
    assert!(
        found_after < Span::from_minutes(10),
        "the incident came after {found_after:?}, not before minute 10"
    );
    // Each stuck action is tried with a growing wait, not at every chance: a handful of calls
    // in twenty minutes, not hundreds.
    let asked = lock(&world.universe).calls.len();

    assert!(
        asked < 60,
        "the down forge was asked {asked} times in twenty minutes"
    );
    assert_eq!(
        world.ticket_state(&fine),
        TicketState::Done,
        "the other project is unharmed"
    );
    assert_ne!(world.ticket_state(&stuck), TicketState::Done);
    assert_eq!(world.incidents_named("phase:outbox"), 0, "no phase failed");
    let incidents: Vec<String> = world
        .incident_fingerprints()
        .into_iter()
        .filter(|f| f.starts_with("outage:"))
        .collect();
    let waiting = world.read(|s| {
        s.effects()
            .values()
            .filter(|e| e.state == domain::model::effect::EffectState::Pending)
            .count()
    });
    // The forge returns.
    world.heal();
    world.converge(120);
    assert_eq!(
        world.ticket_state(&stuck),
        TicketState::Done,
        "recovery when the forge returns"
    );
    (world, incidents, waiting)
}

#[test]
fn r09_a_forge_that_errors_leaves_the_other_projects_alone_is_an_incident_before_minute_ten_and_recovers()
 {
    let (_world, incidents, waiting) = outage(109);
    assert!(!incidents.is_empty(), "the outage is reported");
    assert!(
        incidents.len() <= waiting,
        "an incident for each stuck action at most, not one for every try: {incidents:?}"
    );
}

/// enforces: R9
/// The spec says one incident for the outage. The engine used to fingerprint each stuck
/// effect, so an outage with two actions waiting (open the change request, merge) gave two;
/// it now fingerprints the connection.
#[test]
fn r09_one_outage_is_one_incident() {
    let (_world, incidents, _) = outage(119);
    assert_eq!(incidents.len(), 1, "{incidents:?}");
}
// ------------------------------------------------------------------------------------ R10

/// enforces: R10
#[test]
fn r10_cancelled_mid_attempt_their_workspaces_go_after_the_grace_period_and_commits_are_salvaged() {
    let mut world = World::with(
        110,
        WorldOptions {
            policy: Some(roomy()),
            ..WorldOptions::default()
        },
    );
    let project = world.gated_project("app", "APP");
    // One ticket has committed and its verify step is running; the other was cancelled while
    // its builder had written nothing, which the kernel cannot know without looking.
    let with_commits = world.ticket(&project, "has commits");
    let verify = world.next_of(StepKind::Verify);
    assert_eq!(verify.ticket.as_ref(), Some(&with_commits));
    let bare = world.ticket(&project, "no commits");
    let building = world.next_of(StepKind::Implement);
    assert_eq!(building.ticket.as_ref(), Some(&bare));
    world.send(Command::CancelTicket {
        ticket: with_commits.clone(),
    });
    world.send(Command::CancelTicket {
        ticket: bare.clone(),
    });
    for _ in 0..3 {
        world.tick();
    }
    let grace = world.read(|s| s.policy().workspace_grace);
    world.advance(grace.minus(Span::from_minutes(5)));
    world.tick_now();
    world.settle();
    assert!(
        lock(&world.universe).removed.is_empty(),
        "nothing is removed during the grace period"
    );
    world.advance(Span::from_minutes(10));
    world.tick_now();
    world.settle();
    world.tick();
    world.settle();
    let mut removed = lock(&world.universe).removed.clone();
    removed.sort();
    let mut expected = vec![(with_commits.clone(), true), (bare.clone(), true)];
    expected.sort();
    assert_eq!(
        removed, expected,
        "every unfinished folder is looked through"
    );
    let u = lock(&world.universe);
    assert!(
        u.salvage.contains_key(&with_commits),
        "the unpushed commits exist under a salvage ref"
    );
    assert!(!u.salvage.contains_key(&bare));
    drop(u);
    world.converge(20);
}
