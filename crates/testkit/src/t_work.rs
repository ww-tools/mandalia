//! The flow of work, each from its first command to a stable end: a result that cannot be
//! read, questions, discovered work, every diagnosis (R17), a usage limit (R13), and the
//! merge queue and the sorting of a failed gate under a broken base.

use crate::runner::{Act, Rule, StepKind, kind_of};
use crate::universe::lock;
use crate::world::{World, WorldOptions, criteria};
use domain::command::{Assignment, Command, Reply, Work};
use domain::model::account::{Reading, UsageWindow};
use domain::model::attempt::{Outcome, WorkDetail};
use domain::model::infra::IncidentKind;
use domain::model::ticket::{Ticket, TicketKind, TicketState};
use domain::output::{DiagnoseOutput, Discovered, DraftRequest, Question, WorkKind};
use domain::policy::Policy;
use domain::state::HoldReason;
use domain::time::Span;
use domain::types::{AccountId, Profile, TicketId};

/// Room for every ticket of a scenario at once.
fn roomy(seed: u64) -> World {
    let mut policy = Policy::default();
    policy.limits.per_project = 8;
    policy.limits.max_parallel = 8;
    World::with(
        seed,
        WorldOptions {
            policy: Some(policy),
            ..WorldOptions::default()
        },
    )
}

fn done(world: &World, ticket: &TicketId) -> bool {
    world.ticket_state(ticket) == TicketState::Done
}

fn ticket_of(world: &World, id: &TicketId) -> Ticket {
    world
        .read(|s| s.ticket(id).cloned())
        .expect("the ticket exists")
}

fn tickets(world: &World, wanted: impl Fn(&Ticket) -> bool) -> Vec<Ticket> {
    world.read(|s| {
        s.tickets()
            .values()
            .filter(|t| wanted(t))
            .cloned()
            .collect()
    })
}

fn questions(world: &World) -> Vec<Ticket> {
    tickets(world, |t| matches!(t.kind, TicketKind::Question(_)))
}

fn outcome_of(world: &World, a: &Assignment) -> Option<Outcome> {
    world.read(|s| s.attempt(&a.attempt).and_then(|x| x.outcome().cloned()))
}

fn question(reversible: bool) -> Question {
    Question {
        text: "Which way should the list be sorted?".to_string(),
        options: vec!["By name".to_string(), "By date".to_string()],
        recommended: 1,
        reversible,
        effects: Vec::new(),
    }
}

fn write(path: &str, content: &str) -> Act {
    Act::Write(vec![(path.to_string(), content.to_string())])
}

/// Rounds in which the caller decides each step, until `done`.
fn drive(
    world: &mut World,
    what: &str,
    decide: &mut dyn FnMut(&World, &Assignment) -> Act,
    end: impl Fn(&World) -> bool,
) {
    for _ in 0..300 {
        if end(world) && world.quiet() {
            world.check_when_quiet();
            return;
        }
        world.advance(Span::from_secs(30));
        world.tick_now();
        world.play_deciding(decide);
    }
    panic!("{}", world.context(&format!("not reached: {what}")));
}

// ------------------------------------------------------------------ a result that cannot be read

/// A broken and a cut-off result, from each role: the kernel classes it, hands it back once
/// with the reasons, counts nothing for it, and the ticket ends.
#[test]
fn g3_a_broken_or_cut_off_result_is_handed_back_once_and_the_ticket_still_ends() {
    for (seed, kind, act) in [
        (3001, StepKind::Implement, Act::Broken),
        (3002, StepKind::Implement, Act::Truncated),
        (3003, StepKind::Review, Act::Broken),
        (3004, StepKind::Review, Act::Truncated),
    ] {
        let mut world = World::new(seed);
        let project = world.gated_project("app", "APP");
        let ticket = world.ticket(&project, "add the greeting");
        let first = world.next_of(kind);
        world.finish(&first, act);
        assert_eq!(
            outcome_of(&world, &first),
            Some(Outcome::Work(WorkDetail::NoResult))
        );
        assert_eq!(world.work_failures(&ticket), 0, "the hand-back is free");
        let again = world.next_of(kind);
        assert_eq!(again.step, first.step, "the same step is handed back");
        let Work::Agent(agent) = &again.work else {
            panic!("an agent step");
        };
        assert!(!agent.brief.refused.is_empty(), "it is told why");
        world.finish(&again, Act::Ok);
        world.converge(60);
        assert!(done(&world, &ticket), "{kind:?}");
        assert_eq!(world.work_failures(&ticket), 0);
    }
}

/// The second bad result of a step is the work's failure, once.
#[test]
fn g3_a_result_still_broken_after_its_hand_back_counts_one_failure() {
    let mut world = World::new(3005);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "add the greeting");
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Broken, 1));
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Truncated, 1));
    world.converge(100);
    assert!(done(&world, &ticket));
    assert_eq!(world.work_failures(&ticket), 1);
}

// --------------------------------------------------------------------------------- questions

/// A question blocks only the ticket that asked; the person's answer reaches the next brief
/// and the ticket is merged.
#[test]
fn an_answered_question_reaches_the_builder_and_the_ticket_is_merged() {
    let mut world = roomy(3010);
    let project = world.gated_project("app", "APP");
    let asker = world.ticket(&project, "sort the list");
    let other = world.ticket(&project, "something else");
    world.runner.script.push(
        Rule::times(StepKind::Implement, Act::Ask(vec![question(false)]), 1).for_ticket(&asker),
    );
    world.until(60, "the other ticket is merged", |w| done(w, &other));
    let asked = questions(&world);
    assert_eq!(asked.len(), 1);
    assert!(!asked[0].state.is_closed());
    assert!(!done(&world, &asker), "the asker waits");
    assert_eq!(world.work_failures(&asker), 0);
    // It cannot be undone, so no amount of waiting answers it.
    world.advance(Span::from_days(3));
    world.round();
    assert!(!questions(&world)[0].state.is_closed() && !done(&world, &asker));
    assert_eq!(
        world.send(Command::AnswerQuestion {
            ticket: asked[0].id.clone(),
            choice: 0,
            note: "names, please".to_string(),
        }),
        Reply::Done
    );
    let again = world.next_of(StepKind::Implement);
    assert_eq!(again.ticket.as_ref(), Some(&asker));
    let Work::Agent(agent) = &again.work else {
        panic!("an agent step");
    };
    assert_eq!(agent.brief.answers.len(), 1, "the answer is in the brief");
    let told = format!("{:?}", agent.brief.answers);
    assert!(told.contains("names, please"), "{told}");
    world.finish(&again, Act::Ok);
    world.converge(60);
    assert!(done(&world, &asker));
    assert!(world.read(|s| s.waits().is_empty()));
}

/// Nobody answers a question that can be undone: the recommended choice applies at the set
/// time and the work ends by itself.
#[test]
fn a_reversible_question_nobody_answers_takes_the_recommended_choice_and_ends() {
    let mut world = World::new(3011);
    let project = world.gated_project("app", "APP");
    let asker = world.ticket(&project, "sort the list");
    world.runner.script.push(Rule::times(
        StepKind::Implement,
        Act::Ask(vec![question(true)]),
        1,
    ));
    world.until(10, "it asked", |w| !questions(w).is_empty());
    world.advance(Span::from_hours(23));
    world.round();
    assert!(
        !questions(&world)[0].state.is_closed(),
        "not before its time"
    );
    world.advance(Span::from_hours(2));
    world.converge(60);
    assert!(done(&world, &asker));
    let TicketKind::Question(data) = &questions(&world)[0].kind else {
        panic!("a question");
    };
    let answer = data.answer.as_ref().expect("an answer");
    assert_eq!((answer.choice, answer.by_default), (1, true));
}

// ---------------------------------------------------------------------------- discovered work

/// Work an agent finds is filed once, linked to where it was found, and is itself worked to
/// its end.
#[test]
fn discovered_work_is_filed_once_linked_and_worked_to_its_end() {
    let mut world = roomy(3020);
    let project = world.gated_project("app", "APP");
    let first = world.ticket(&project, "add the greeting");
    let found = vec![
        Discovered {
            kind: WorkKind::Change,
            title: "The footer is cut off".to_string(),
            body: "It is cut off on small screens.".to_string(),
        },
        Discovered {
            kind: WorkKind::Task,
            title: "Write down how to start it".to_string(),
            body: "Nobody has written it down.".to_string(),
        },
    ];
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Discover(found.clone()), 1).for_ticket(&first));
    world.until(20, "filed", |w| {
        !tickets(w, |t| t.discovered_from.is_some()).is_empty()
    });
    // Another ticket finds the same two things while they are open.
    let second = world.ticket(&project, "add the farewell");
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Discover(found), 1).for_ticket(&second));
    world.converge(200);
    let filed = tickets(&world, |t| t.discovered_from.is_some());
    assert_eq!(filed.len(), 2, "{filed:?}");
    for t in &filed {
        assert_eq!(t.discovered_from.as_ref(), Some(&first));
        assert!(matches!(t.kind, TicketKind::Task { .. }), "filed to triage");
        assert_eq!(t.state, TicketState::Done);
    }
    assert!(done(&world, &first) && done(&world, &second));
}

// -------------------------------------------------------------------------------- diagnoses

/// A ticket whose builder fails until the diagnose threshold, and the diagnosis it then gets.
/// R17: no question is made, and code applies the result.
fn diagnosed(seed: u64, diagnosis: DiagnoseOutput) -> (World, TicketId) {
    let mut world = roomy(seed);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "the hard one");
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Crash, 3).for_ticket(&ticket));
    world
        .runner
        .script
        .push(Rule::times(StepKind::Diagnose, Act::Diagnose(diagnosis), 1).for_ticket(&ticket));
    world.until(60, "diagnosed", |w| {
        w.events(vec!["ticket.diagnosed".to_string()]).len() == 1
    });
    assert!(questions(&world).is_empty(), "no question is created");
    (world, ticket)
}

fn part(title: &str, after: Vec<usize>) -> DraftRequest {
    DraftRequest {
        title: title.to_string(),
        plain_summary: "A smaller piece.".to_string(),
        body: "Do this piece.".to_string(),
        criteria: criteria(),
        profile: Profile::Small,
        after,
    }
}

/// enforces: R17
#[test]
fn r17_a_split_is_worked_to_the_end_of_every_part_and_then_of_the_whole() {
    let split = DiagnoseOutput::Split {
        why: "it is two things".to_string(),
        children: vec![
            part("the first half", vec![]),
            part("the second half", vec![0]),
        ],
    };
    let (mut world, ticket) = diagnosed(3030, split);
    world.converge(200);
    let whole = ticket_of(&world, &ticket);
    assert_eq!(whole.children.len(), 2);
    for child in &whole.children {
        assert!(done(&world, child), "{child}");
    }
    assert_eq!(whole.state, TicketState::Done);
    assert!(questions(&world).is_empty());
    assert!(tickets(&world, Ticket::needs_human).is_empty());
}

/// enforces: R17 L03
/// A part that parks parks the whole and leaves the part behind it blocked, not lost: once
/// the person starts the parked one again, both parts are worked to their end.
#[test]
fn r17_a_part_behind_a_parked_part_is_blocked_and_goes_on_when_that_one_is_started_again() {
    let split = DiagnoseOutput::Split {
        why: "it is two things".to_string(),
        children: vec![
            part("the first half", vec![]),
            part("the second half", vec![0]),
        ],
    };
    let (mut world, ticket) = diagnosed(3036, split);
    let parts = ticket_of(&world, &ticket).children;
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Crash, 6).for_ticket(&parts[0]));
    world
        .runner
        .script
        .push(Rule::always(StepKind::Diagnose, Act::Broken).for_ticket(&parts[0]));
    world.converge(200);
    assert_eq!(world.ticket_state(&parts[0]), TicketState::Parked);
    assert_eq!(world.ticket_state(&ticket), TicketState::Parked);
    assert_eq!(world.ticket_state(&parts[1]), TicketState::Open);
    world.runner.script.clear();
    assert_eq!(world.send(restart(&parts[0], None)), Reply::Done);
    world.converge(200);
    assert!(done(&world, &parts[0]) && done(&world, &parts[1]));
    // The whole was parked with its part; the person's one restart ends it, with no new work.
    assert_eq!(world.ticket_state(&ticket), TicketState::Parked);
    let attempts = world.read(|s| s.attempts().len());
    assert_eq!(world.send(restart(&ticket, None)), Reply::Done);
    world.converge(60);
    assert!(done(&world, &ticket));
    assert_eq!(world.read(|s| s.attempts().len()), attempts);
}

fn restart(ticket: &TicketId, body: Option<&str>) -> Command {
    Command::RestartTicket {
        ticket: ticket.clone(),
        body: body.map(str::to_string),
        criteria: None,
    }
}

/// enforces: R17
#[test]
fn r17_a_diagnosis_of_cancel_ends_the_ticket_and_leaves_nothing_of_it() {
    let mut world = World::new(3031);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "the hard one");
    // The checks fail, so the ticket has a branch of its own when it is diagnosed.
    world
        .runner
        .script
        .push(Rule::times(StepKind::Verify, Act::GateFails, 3));
    let cancel = DiagnoseOutput::Cancel {
        why: "it is already there".to_string(),
    };
    world
        .runner
        .script
        .push(Rule::times(StepKind::Diagnose, Act::Diagnose(cancel), 1));
    let diagnose = world.next_of(StepKind::Diagnose);
    assert!(lock(&world.universe).branches.contains_key(&ticket));
    let act = world.runner.script.pop().expect("the rule").act;
    world.finish(&diagnose, act);
    world.converge(60);
    assert_eq!(world.ticket_state(&ticket), TicketState::Cancelled);
    let grace = world.read(|s| s.policy().workspace_grace);
    world.advance(grace.plus(Span::from_minutes(5)));
    world.round();
    world.converge(20);
    let u = lock(&world.universe);
    assert!(u.open_changes.is_empty());
    assert!(!u.branches.contains_key(&ticket), "its folder is gone");
    drop(u);
    assert!(questions(&world).is_empty());
    assert!(!world.read(|s| s.needs_human(&ticket)));
}

/// enforces: R17
#[test]
fn r17_only_a_diagnosis_that_parks_waits_for_a_person_who_can_start_it_again_to_the_end() {
    let park = DiagnoseOutput::Park {
        why: "it needs a choice".to_string(),
        question: question(false),
    };
    let (mut world, ticket) = diagnosed(3032, park);
    world.converge(60);
    let parked = ticket_of(&world, &ticket);
    assert_eq!(parked.state, TicketState::Parked);
    assert_eq!(
        parked.park.and_then(|p| p.question),
        Some(question(false)),
        "the person is shown the choice"
    );
    assert!(questions(&world).is_empty());
    assert!(world.read(|s| s.needs_human(&ticket)));
    let attempts = world.read(|s| s.attempts().len());
    world.advance(Span::from_days(2));
    world.round();
    assert_eq!(world.read(|s| s.attempts().len()), attempts, "nothing runs");
    assert_eq!(
        world.send(restart(&ticket, Some("Sort it by date."))),
        Reply::Done
    );
    world.converge(60);
    assert!(done(&world, &ticket));
}

/// enforces: R17
#[test]
fn r17_a_rewrite_is_applied_by_code_and_the_new_request_is_merged() {
    let rewrite = DiagnoseOutput::Rewrite {
        why: "the request was unclear".to_string(),
        body: "a clear request".to_string(),
        criteria: criteria(),
        effort: Some(Profile::Large),
    };
    let (mut world, ticket) = diagnosed(3033, rewrite);
    assert_eq!(ticket_of(&world, &ticket).body, "a clear request");
    let again = world.next_of(StepKind::Implement);
    let profile = world.read(|s| s.step(&again.step).map(|x| x.profile));
    assert_eq!(profile, Some(Profile::Large), "the effort it named");
    world.finish(&again, Act::Ok);
    world.converge(300);
    assert!(done(&world, &ticket));
    assert!(questions(&world).is_empty());
    assert!(tickets(&world, Ticket::needs_human).is_empty());
}

/// enforces: R17
#[test]
fn r17_a_blamed_environment_is_an_incident_clears_the_failures_and_waits_before_it_goes_on() {
    let environment = DiagnoseOutput::Environment {
        what: "the disk is full".to_string(),
    };
    let (mut world, ticket) = diagnosed(3034, environment);
    assert_eq!(world.work_failures(&ticket), 0, "they were not its own");
    assert_eq!(world.incidents_named(&format!("diagnosis:{ticket}")), 1);
    let attempts = world.read(|s| s.attempts().len());
    world.round();
    assert_eq!(world.read(|s| s.attempts().len()), attempts, "it waits");
    world.converge(300);
    assert!(done(&world, &ticket));
    assert!(questions(&world).is_empty());
    assert!(tickets(&world, Ticket::needs_human).is_empty());
}

/// enforces: R17
#[test]
fn r17_a_troubleshooter_whose_result_cannot_be_read_twice_parks_the_ticket() {
    let mut world = World::new(3035);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "the hard one");
    world
        .runner
        .script
        .push(Rule::always(StepKind::Implement, Act::Crash));
    world
        .runner
        .script
        .push(Rule::always(StepKind::Diagnose, Act::Truncated));
    world.converge(200);
    assert_eq!(world.ticket_state(&ticket), TicketState::Parked);
    assert!(questions(&world).is_empty());
    let asked = world.runner.played.iter();
    let asked = asked.filter(|(_, _, k)| *k == StepKind::Diagnose).count();
    // Two diagnoses, each handed back once for its unreadable result.
    assert_eq!((ticket_of(&world, &ticket).diagnoses, asked), (2, 4));
}

// ------------------------------------------------------------------------------------ R13

fn used(percent: u32, resets: domain::time::Time) -> Reading {
    Reading::Windows(vec![UsageWindow {
        name: "5h".to_string(),
        percent,
        resets,
    }])
}

fn agent_attempts(world: &World) -> usize {
    world.read(|s| s.attempts().values().filter(|a| a.role.is_some()).count())
}

/// enforces: R13 L27
/// A reading crosses the reserve, then a limit hits mid-attempt: no new agent steps, command
/// steps continue, the cut-off attempt is `budget` and not `work`, and everything resumes at
/// the reset time with nothing said by a person.
#[test]
fn r13_at_the_limit_commands_go_on_agents_wait_and_everything_ends_after_the_reset() {
    let mut world = roomy(3040);
    let project = world.gated_project("app", "APP");
    let checked = world.ticket(&project, "about to be checked");
    let cut_off = world.ticket(&project, "about to hit the limit");
    world.tick();
    let mut steps = world.claim();
    steps.sort_by_key(|a| a.ticket.clone());
    assert_eq!(steps.len(), 2);
    world.finish(&steps[0], Act::Ok);
    world.settle();

    let resets = world.now().plus(Span::from_hours(3));
    lock(&world.universe)
        .readings
        .insert(AccountId::scripted(), used(85, resets));
    assert!(world.poll_meters() >= 1);
    let later = world.ticket(&project, "asked for during the hold");
    let agents_before = agent_attempts(&world);

    world.tick();
    let during = world.claim();
    assert_eq!(
        during.iter().map(kind_of).collect::<Vec<_>>(),
        vec![StepKind::Verify],
        "the command step goes on, no agent step starts"
    );
    world.finish(&during[0], Act::Ok);
    world.finish(&steps[1], Act::UsageLimit(Some(resets)));
    assert_eq!(outcome_of(&world, &steps[1]), Some(Outcome::Budget));
    for t in [&checked, &cut_off, &later] {
        assert_eq!(world.work_failures(t), 0);
    }
    for _ in 0..10 {
        world.round();
    }
    assert_eq!(agent_attempts(&world), agents_before);
    assert!(world.now() < resets);

    // Up to the last seconds of the window nothing starts.
    world.advance(resets.since(world.now()).minus(Span::from_secs(60)));
    world.tick();
    assert!(world.claim().iter().all(|a| a.ticket.is_none()));
    assert_eq!(agent_attempts(&world), agents_before);
    world.advance(resets.since(world.now()).plus(Span::from_secs(1)));
    lock(&world.universe).readings.clear();
    let before = agent_attempts(&world);
    world.tick();
    let resumed = world.claim();
    assert!(
        agent_attempts(&world) > before,
        "agent work starts at the reset time, before any new reading"
    );
    for a in &resumed {
        world.finish(a, Act::Ok);
    }
    world.converge(60);
    for t in [&checked, &cut_off, &later] {
        assert!(done(&world, t), "{t}");
        assert_eq!(world.work_failures(t), 0);
    }
    assert!(tickets(&world, |t| t.state == TicketState::Parked).is_empty());
}

// ------------------------------------------------------- a broken base: the queue and the sorting

fn repair(world: &World) -> Option<Ticket> {
    tickets(world, |t| t.repair).pop()
}

fn is_repair(world: &World, a: &Assignment) -> bool {
    a.ticket
        .as_ref()
        .is_some_and(|t| ticket_of(world, t).repair)
}

fn moved(world: &World) -> Vec<TicketId> {
    let u = lock(&world.universe);
    u.merges
        .iter()
        .filter(|m| m.moved)
        .map(|m| m.ticket.clone())
        .collect()
}

fn base_restored(world: &World) -> bool {
    world.read(|s| s.projects().values().all(|p| p.base_broken.is_none()))
}

/// enforces: L03 L21
/// Main is broken for the last check before a merge: one urgent repair is filed, it merges
/// ahead of the changes that were waiting, which keep their order and lose nothing.
#[test]
fn l21_a_broken_base_is_repaired_first_and_the_waiting_changes_then_merge() {
    let mut world = roomy(3050);
    let project = world.gated_project("app", "APP");
    world.outside_push(&project, "shared.txt", "FAIL integration suite::base");
    let first = world.ticket(&project, "first change");
    let second = world.ticket(&project, "second change");
    drive(
        &mut world,
        "everything merged",
        &mut |w, a| {
            if is_repair(w, a) && kind_of(a) == StepKind::Implement {
                write("shared.txt", "mended")
            } else {
                Act::Ok
            }
        },
        |w| done(w, &first) && done(w, &second),
    );
    let fix = repair(&world).expect("a repair was filed").id;
    assert!(done(&world, &fix));
    assert_eq!(moved(&world), vec![fix, first.clone(), second.clone()]);
    assert_eq!(tickets(&world, |t| t.repair).len(), 1);
    for t in [&first, &second] {
        assert_eq!(world.work_failures(t), 0);
    }
    assert!(base_restored(&world));
    assert_eq!(world.incidents_named("stall"), 0);
}

/// enforces: L18 L21
/// Main fails a full check. A repair that still fails it is the repair's own failure; the
/// change that found the breakage is brought up to date by the kernel and not blamed.
#[test]
fn l21_a_failing_repair_is_work_and_the_change_behind_it_is_brought_up_to_date() {
    let mut world = roomy(3051);
    let project = world.gated_project("app", "APP");
    world.outside_push(&project, "shared.txt", "FAIL tests suite::base");
    let finder = world.ticket(&project, "finds it");
    let (mut builds, mut updates) = (0, 0);
    drive(
        &mut world,
        "both merged",
        &mut |w, a| {
            if let Work::Verify(v) = &a.work
                && a.ticket.as_ref() == Some(&finder)
            {
                updates += u32::from(v.workspace.merge_base_first);
            }
            if is_repair(w, a) && kind_of(a) == StepKind::Implement {
                builds += 1;
                if builds > 1 {
                    return write("shared.txt", "mended");
                }
            }
            Act::Ok
        },
        |w| done(w, &finder),
    );
    let fix = repair(&world).expect("a repair was filed").id;
    assert!(done(&world, &fix));
    assert_eq!((builds, world.work_failures(&fix)), (2, 1));
    assert_eq!(updates, 1);
    assert_eq!(world.work_failures(&finder), 0);
    assert_eq!(moved(&world), vec![fix, finder.clone()]);
    assert!(base_restored(&world));
}

/// enforces: L18
/// Main was mended while the change was being checked: nothing is filed, nothing is counted,
/// the branch takes main in and is merged.
#[test]
fn l18_a_change_checked_against_an_old_broken_main_takes_the_new_one_in_and_merges() {
    let mut world = World::new(3052);
    let project = world.gated_project("app", "APP");
    world.outside_push(&project, "shared.txt", "FAIL tests suite::base");
    let ticket = world.ticket(&project, "built on the old main");
    let verify = world.next_of(StepKind::Verify);
    world.outside_push(&project, "shared.txt", "mended");
    world.finish(&verify, Act::Ok);
    let again = world.next_of(StepKind::Verify);
    let Work::Verify(v) = &again.work else {
        panic!("a check");
    };
    assert!(v.workspace.merge_base_first);
    world.finish(&again, Act::Ok);
    world.converge(60);
    assert!(done(&world, &ticket));
    assert_eq!(world.work_failures(&ticket), 0);
    assert!(
        repair(&world).is_none(),
        "main was never shown to be broken"
    );
    assert!(world.read(|s| {
        !s.incidents()
            .values()
            .any(|i| i.kind == IncidentKind::BaseBroken)
    }));
}

/// enforces: L18 L22
/// Main was mended, but in a way the branch does not apply on: taking it in is a conflict,
/// the builder resolves it, and nothing is counted against the work.
#[test]
fn l18_a_conflict_while_bringing_a_branch_up_to_date_is_resolved_and_not_counted() {
    let mut world = World::new(3053);
    let project = world.gated_project("app", "APP");
    world.outside_push(&project, "shared.txt", "FAIL tests suite::base");
    let ticket = world.ticket(&project, "built on the old main");
    world.runner.script.push(Rule::times(
        StepKind::Implement,
        write("notes.txt", "mine"),
        1,
    ));
    let verify = world.next_of(StepKind::Verify);
    world.outside_push(&project, "shared.txt", "mended");
    world.outside_push(&project, "notes.txt", "theirs");
    world.finish(&verify, Act::Ok);
    let again = world.next_of(StepKind::Verify);
    world.finish(&again, Act::Ok);
    assert_eq!(outcome_of(&world, &again), Some(Outcome::Conflict));
    world.converge(60);
    assert!(done(&world, &ticket));
    assert_eq!(world.work_failures(&ticket), 0);
    assert!(repair(&world).is_none());
}

/// enforces: L03 L21
/// A change that waits for a broken base keeps the end its hold was first given.
#[test]
fn l03_the_hold_of_a_broken_base_is_given_its_end_once() {
    let mut world = roomy(3054);
    let project = world.gated_project("app", "APP");
    world.outside_push(&project, "shared.txt", "FAIL tests suite::base");
    world.ticket(&project, "finds it");
    world
        .runner
        .script
        .push(Rule::always(StepKind::Implement, Act::Ok));
    world.until(20, "a repair is filed", |w| repair(w).is_some());
    let fix = repair(&world).expect("the repair").id;
    world.runner.script.clear();
    world
        .runner
        .script
        .push(Rule::always(StepKind::Implement, Act::Hang).for_ticket(&fix));
    world.ticket(&project, "waits for the repair");
    let ends = |w: &World| -> Vec<_> {
        w.read(|s| {
            s.holds()
                .iter()
                .filter(|(_, h)| h.reason == HoldReason::BaseBroken)
                .map(|(step, h)| (*step, h.until))
                .collect()
        })
    };
    world.until(10, "held", |w| !ends(w).is_empty());
    let first = ends(&world);
    for _ in 0..3 {
        world.round();
        world.heartbeat();
    }
    let now = ends(&world);
    for held in &first {
        assert!(now.contains(held), "{first:?} became {now:?}");
    }
}
