//! What milestones 2 and 3 left open: incidents written through a command, replay rows read back
//! after a restart, request keys on refusals, settings that reach the engine, an outage that is
//! an incident before ten minutes, `main` as the forge sees it, calls for one ticket in order,
//! and backups after the clock went back.

use super::fakes::{Mode, Rig, open_store};
use super::incident_fingerprints;
use super::submit::{add_project, new_change};
use crate::config::{EngineConfig, Housekeeping};
use crate::error::EngineError;
use crate::executor::OutboxStep;
use crate::record::{replay, same_bytes};
use domain::command::{RefusalCode, Reply};
use domain::model::effect::{EffectKind, StatusState};
use domain::model::infra::IncidentKind;
use domain::model::infra::IncidentState;
use domain::model::ticket::TicketState;
use domain::policy::Policy;
use domain::state::{Changes, Entity, EntityRef, State};
use domain::time::Span;
use domain::types::{CommitSha, ProjectId, TicketId};

fn commit(c: char) -> CommitSha {
    CommitSha::parse(&c.to_string().repeat(40)).unwrap()
}

// ------------------------------------------------------------------ incidents are commands

#[test]
fn an_incident_is_written_through_the_command_and_replays_to_the_same_state() {
    let rig = Rig::new("incident-command");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.fail_phase(Some((
        crate::phases::Phase::Garbage,
        crate::core::FailMode::Error,
    )));
    engine.tick();
    engine.fail_phase(None);
    let rows = engine.recent_inputs();
    assert!(
        rows.iter().any(|r| r.input.contains("record_incident")),
        "the incident is a recorded command"
    );
    let incident = engine.read(|s| s.incidents().values().next().cloned().unwrap());
    assert_eq!(incident.kind, IncidentKind::Phase);
    assert!(incident.replay.is_some());
    assert!(
        !incident.detail.is_empty(),
        "what failed is kept for a person to read"
    );
    let live = engine.read(Clone::clone);
    let got = replay(State::new(Policy::default()), &rows).unwrap();
    assert!(same_bytes(&got, &live));
}

// ------------------------------------------------------------------ replay rows after a restart

#[test]
fn after_a_restart_the_ring_is_read_back_and_an_incidents_ticks_can_be_replayed() {
    let rig = Rig::new("ring-refill");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.submit(new_change("app", "one")).unwrap();
    engine.tick();
    engine.fail_phase(Some((
        crate::phases::Phase::Garbage,
        crate::core::FailMode::Error,
    )));
    engine.tick();
    engine.fail_phase(None);
    engine.tick();
    let before = engine.recent_inputs();
    let live = engine.read(Clone::clone);
    let range = live.incidents().values().next().unwrap().replay.unwrap();
    drop(engine);

    let engine = rig.manual();
    let after = engine.recent_inputs();
    assert_eq!(
        after.iter().map(|r| &r.input).collect::<Vec<_>>(),
        before.iter().map(|r| &r.input).collect::<Vec<_>>(),
        "the inputs written before the restart are in memory again"
    );
    let named: Vec<u64> = after
        .iter()
        .map(|r| r.tick)
        .filter(|t| (range.from_tick..=range.to_tick).contains(t))
        .collect();
    assert!(!named.is_empty(), "the incident's ticks can be found");
    // Rows read straight from the store replay to the state the engine has.
    let rows = engine.read_store(|s| {
        s.replay_rows(0, live.tick_number(), None, 1_000)
            .unwrap()
            .items
    });
    let got = replay(State::new(Policy::default()), &rows).unwrap();
    assert!(same_bytes(&got, &engine.read(Clone::clone)));
}

// ------------------------------------------------------------------ request keys on refusals

#[test]
fn a_refused_request_is_saved_under_its_key_and_answered_the_same_whatever_happens_later() {
    let rig = Rig::new("refused-key");
    let engine = rig.manual();
    let first = engine
        .submit_keyed("k-late", new_change("late", "one"))
        .unwrap();
    let Reply::Refused(refusal) = &first else {
        panic!("not refused: {first:?}")
    };
    assert_eq!(refusal.code, RefusalCode::UnknownProject);
    // The state changes so that the same request would be accepted now.
    engine.submit(add_project("late", "LAT")).unwrap();
    let again = engine
        .submit_keyed("k-late", new_change("late", "one"))
        .unwrap();
    assert_eq!(again, first, "the key is answered once");
    assert_eq!(engine.read(|s| s.tickets().len()), 0, "nothing was done");
    // Another request under the key is still a mistake of the caller.
    assert!(matches!(
        engine.submit_keyed("k-late", new_change("late", "two")),
        Err(EngineError::KeyConflict)
    ));
    // The same request without the key goes through.
    assert!(matches!(
        engine.submit(new_change("late", "one")).unwrap(),
        Reply::Created(_)
    ));
    // The answer survives a restart.
    drop(engine);
    let engine = rig.manual();
    assert_eq!(
        engine
            .submit_keyed("k-late", new_change("late", "one"))
            .unwrap(),
        first
    );
}

// ------------------------------------------------------------------ settings reach the engine

fn settings_with(edit: impl FnOnce(&mut config::Config)) -> config::Config {
    let mut settings = config::Config::defaults();
    edit(&mut settings);
    settings
}

#[test]
fn a_changed_setting_reaches_the_running_engine_unless_it_needs_a_restart() {
    let rig = Rig::new("settings");
    let engine = rig.manual();
    let changed = settings_with(|c| {
        c.limits.max_parallel = 7;
        c.limits.tick_seconds = 9;
        c.retention.verdicts_days = 40;
    });
    assert_eq!(engine.reload_settings(&changed).unwrap(), Reply::Done);
    let policy = engine.read(|s| s.policy().clone());
    assert_eq!(policy.limits.max_parallel, 7, "applied at once");
    assert_eq!(policy.retention.verdicts, Span::from_days(40));
    assert_eq!(policy.limits.tick_seconds, 5, "waits for a restart");
    // It went in through the command, so it is recorded and survives a restart.
    assert!(
        engine
            .recent_inputs()
            .iter()
            .any(|r| r.input.contains("set_policy"))
    );
    // The same settings again change nothing and send nothing.
    let rows = engine.recent_inputs().len();
    assert_eq!(engine.reload_settings(&changed).unwrap(), Reply::Done);
    assert_eq!(engine.recent_inputs().len(), rows);
    // At the next start every setting is taken.
    drop(engine);
    let engine = rig.manual();
    assert_eq!(engine.load_settings(&changed).unwrap(), Reply::Done);
    assert_eq!(engine.read(|s| s.policy().limits.tick_seconds), 9);
    assert_eq!(engine.read(|s| s.policy().limits.max_parallel), 7);
}

#[test]
fn the_backup_settings_decide_how_often_one_is_made_and_how_many_are_kept() {
    let rig = Rig::new("backup-settings");
    let engine = rig.start(EngineConfig {
        housekeeping: Some(Housekeeping::default()),
        ..EngineConfig::manual()
    });
    assert!(engine.tick().failed().is_empty());
    let numbers = || -> Vec<u64> {
        engine.read_store(|s| s.backups().unwrap().into_iter().map(|b| b.number).collect())
    };
    let changed = settings_with(|c| {
        c.backup.every_hours = 2;
        c.backup.keep = 3;
    });
    assert_eq!(engine.reload_settings(&changed).unwrap(), Reply::Done);
    // Every two hours from the last one, not every day.
    for _ in 0..4 {
        rig.clock.advance(Span::from_hours(2));
        assert!(engine.tick().failed().is_empty());
    }
    assert_eq!(numbers(), vec![3, 4, 5]);
}

#[test]
fn settings_that_make_no_policy_are_refused_in_words_that_name_the_key() {
    let rig = Rig::new("settings-bad");
    let engine = rig.manual();
    let bad = settings_with(|c| c.retention.spend_days = 3);
    let Reply::Refused(refusal) = engine.reload_settings(&bad).unwrap() else {
        panic!("a policy that cannot be kept was accepted")
    };
    assert_eq!(refusal.code, RefusalCode::InvalidPolicy);
    assert!(refusal.message.contains("retention.spend"), "{refusal:?}");
    assert_eq!(engine.read(|s| s.policy().clone()), Policy::default());
}

// ------------------------------------------------------------------ R9: the outage rule

fn seeded_status(rig: &Rig) -> domain::types::EffectId {
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    rig.seed_effect(EffectKind::ForgePostStatus {
        project: ProjectId::parse("app").unwrap(),
        commit: commit('a'),
        name: "check".to_string(),
        state: StatusState::Success,
        text: "ok".to_string(),
    })
}

/// enforces: R9
#[test]
fn r09_an_outage_is_one_incident_after_five_minutes_even_with_fewer_than_six_tries() {
    let rig = Rig::new("outage-time");
    seeded_status(&rig);
    let engine = rig.manual();
    rig.fake.set(Mode::Down);
    let started = rig.clock.now_time();
    let mut failures = 0;
    let found = loop {
        match engine.run_outbox_once() {
            OutboxStep::Retrying => failures += 1,
            OutboxStep::Idle => rig.clock.advance(Span::from_secs(10)),
            OutboxStep::Executed | OutboxStep::Crashed => panic!("the call should have failed"),
        }
        if !incident_fingerprints(&engine).is_empty() {
            break rig.clock.now_time().since(started);
        }
        assert!(
            rig.clock.now_time().since(started) < Span::from_minutes(10),
            "no incident in ten minutes after {failures} failures"
        );
    };
    assert_eq!(incident_fingerprints(&engine), vec!["outage:local"]);
    assert_eq!(failures, 5, "five tries at 30 s doubling, not six");
    assert!(found >= Span::from_minutes(5) && found < Span::from_minutes(10));
    // More tries are sightings of the same incident, never a second one.
    rig.clock.advance(Span::from_minutes(20));
    engine.run_outbox_once();
    assert_eq!(incident_fingerprints(&engine).len(), 1);
    // It ends by itself when the place answers, and stays in the history.
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_minutes(31));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(open_fingerprints(&engine), Vec::<String>::new());
    assert_eq!(incident_fingerprints(&engine), vec!["outage:local"]);
}

// ------------------------------------------------------------------ main as the forge sees it

fn open_fingerprints(engine: &crate::Engine) -> Vec<String> {
    engine.read(|s| {
        s.incidents()
            .values()
            .filter(|i| i.state == IncidentState::Open)
            .map(|i| i.fingerprint.clone())
            .collect()
    })
}

fn polling() -> EngineConfig {
    EngineConfig {
        main_every: Some(Span::ZERO),
        ..EngineConfig::manual()
    }
}

fn main_of(engine: &crate::Engine) -> Option<CommitSha> {
    engine.read(|s| {
        s.project(&ProjectId::parse("app").unwrap())
            .unwrap()
            .main
            .clone()
    })
}

/// enforces: R9
#[test]
fn r09_an_outage_stays_open_while_an_action_still_gets_no_answer() {
    let rig = Rig::new("outage-half");
    seeded_status(&rig);
    let engine = rig.start(polling());
    rig.fake.set(Mode::ActionsDown);
    for _ in 0..12 {
        rig.clock.advance(Span::from_minutes(31));
        assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
        // The same connection answers the question about `main`.
        rig.clock.advance(Span::from_minutes(31));
        let asked = rig.fake.count();
        engine.tick();
        assert!(rig.fake.count() > asked, "`main` was not asked");
    }
    assert_eq!(incident_fingerprints(&engine), vec!["outage:local"]);
    assert_eq!(open_fingerprints(&engine), vec!["outage:local"]);
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_minutes(31));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(open_fingerprints(&engine), Vec::<String>::new());
}

#[test]
fn the_forge_is_not_asked_about_a_project_the_person_stopped_using() {
    let rig = Rig::new("poll-stopped");
    let engine = rig.start(polling());
    engine.submit(add_project("app", "APP")).unwrap();
    let project = ProjectId::parse("app").unwrap();
    engine
        .submit(domain::command::Command::RemoveProject { project })
        .unwrap();
    engine.tick();
    assert_eq!(rig.fake.count(), 0);
}

#[test]
fn the_first_phase_of_the_tick_asks_the_forge_and_reports_a_main_that_moved() {
    let rig = Rig::new("poll-main");
    let engine = rig.start(polling());
    engine.submit(add_project("app", "APP")).unwrap();
    assert_eq!(main_of(&engine), None);
    engine.tick();
    assert_eq!(main_of(&engine), Some(commit('a')));
    // Asked again with the same answer, nothing is sent.
    let rows = engine.recent_inputs().len();
    engine.tick();
    let sent = engine
        .recent_inputs()
        .iter()
        .skip(rows)
        .filter(|r| r.input.contains("main_moved"))
        .count();
    assert_eq!(sent, 0, "main did not move");
    // The forge says it moved.
    rig.fake.main.lock().unwrap().commit = commit('c');
    engine.tick();
    assert_eq!(main_of(&engine), Some(commit('c')));
    assert!(
        rig.fake
            .calls
            .lock()
            .unwrap()
            .iter()
            .all(|c| c == "main app")
    );
}

#[test]
fn the_interval_decides_how_often_the_forge_is_asked() {
    let rig = Rig::new("poll-interval");
    let engine = rig.start(EngineConfig {
        main_every: Some(Span::from_secs(30)),
        ..EngineConfig::manual()
    });
    engine.submit(add_project("app", "APP")).unwrap();
    for _ in 0..3 {
        engine.tick();
    }
    assert_eq!(rig.fake.count(), 1, "three ticks in a row, asked once");
    rig.clock.advance(Span::from_secs(31));
    engine.tick();
    assert_eq!(rig.fake.count(), 2);
}

/// enforces: R9
#[test]
fn r09_a_forge_that_is_down_is_an_outage_like_any_call_and_recovers() {
    let rig = Rig::new("poll-down");
    let engine = rig.start(polling());
    engine.submit(add_project("app", "APP")).unwrap();
    rig.fake.set(Mode::Down);
    let started = rig.clock.now_time();
    while rig.clock.now_time().since(started) < Span::from_minutes(10) {
        engine.tick();
        rig.clock.advance(Span::from_secs(10));
    }
    assert_eq!(
        incident_fingerprints(&engine),
        vec!["outage:local"],
        "one incident for ten minutes of errors"
    );
    assert!(
        rig.fake.count() <= 8,
        "a forge that is down is asked with a growing wait, not at every tick: {}",
        rig.fake.count()
    );
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_minutes(31));
    engine.tick();
    assert_eq!(main_of(&engine), Some(commit('a')), "it recovered");
    assert_eq!(incident_fingerprints(&engine).len(), 1);
    assert_eq!(open_fingerprints(&engine), Vec::<String>::new());
}

#[test]
fn a_forge_that_says_no_about_main_is_an_incident_for_that_project_only() {
    let rig = Rig::new("poll-no");
    let engine = rig.start(polling());
    engine.submit(add_project("app", "APP")).unwrap();
    rig.fake.set(Mode::SaysNo);
    engine.tick();
    assert_eq!(open_fingerprints(&engine), vec!["main-refused:app"]);
    super::assert_plain_summaries(&engine);
    rig.fake.set(Mode::Works);
    engine.tick();
    assert_eq!(open_fingerprints(&engine), Vec::<String>::new());
    assert_eq!(incident_fingerprints(&engine), vec!["main-refused:app"]);
}

// ------------------------------------------------------------------ order of calls for a ticket

#[test]
fn a_call_that_timed_out_and_still_runs_is_not_overtaken_by_the_next_call_for_its_ticket() {
    let rig = Rig::new("ticket-order");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    let ticket = TicketId::parse("APP-1").unwrap();
    rig.seed_effect(EffectKind::ForgeOpenChange {
        project: ProjectId::parse("app").unwrap(),
        ticket: ticket.clone(),
        branch: "t/app-1".to_string(),
        head: commit('d'),
        title: "one".to_string(),
    });
    rig.seed_effect(EffectKind::ForgeCloseChange {
        project: ProjectId::parse("app").unwrap(),
        ticket: ticket.clone(),
        why: "cancelled".to_string(),
    });
    let mut config = EngineConfig::manual();
    config.call_timeout = std::time::Duration::from_millis(80);
    let engine = rig.start(config);
    rig.fake.set(Mode::Hangs);
    // The open is asked for and does not answer in time.
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    // The close is next, but the open is still running: it waits, and is not asked.
    for _ in 0..3 {
        assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
        rig.clock.advance(Span::from_secs(1));
    }
    assert_eq!(
        rig.fake.calls.lock().unwrap().clone(),
        vec!["open app APP-1".to_string()],
        "no second call for the ticket while the first one runs"
    );
    // The open returns; then the close goes, in its turn.
    rig.fake.set(Mode::Works);
    std::thread::sleep(std::time::Duration::from_millis(100));
    rig.clock.advance(Span::from_minutes(2));
    let mut steps = 0;
    while rig.fake.count() < 3 && steps < 10 {
        engine.run_outbox_once();
        rig.clock.advance(Span::from_secs(31));
        steps += 1;
    }
    let calls = rig.fake.calls.lock().unwrap().clone();
    // The close was asked for only after the first call had returned, and it was asked for.
    assert_eq!(calls[0], "open app APP-1", "{calls:?}");
    assert!(calls.iter().any(|c| c == "close app APP-1"), "{calls:?}");
}

#[test]
fn calls_for_other_tickets_do_not_wait_for_a_call_that_hangs() {
    let rig = Rig::new("ticket-parallel");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    for n in 1..=2 {
        rig.seed_effect(EffectKind::ForgeOpenChange {
            project: ProjectId::parse("app").unwrap(),
            ticket: TicketId::parse(&format!("APP-{n}")).unwrap(),
            branch: format!("t/app-{n}"),
            head: commit('d'),
            title: "one".to_string(),
        });
    }
    let mut config = EngineConfig::manual();
    config.call_timeout = std::time::Duration::from_millis(80);
    let engine = rig.start(config);
    rig.fake.set(Mode::Hangs);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    assert_eq!(rig.fake.count(), 2, "each ticket had its own call");
    rig.fake.set(Mode::Works);
}

// ------------------------------------------------------------------ backups and the clock

#[test]
fn backups_after_the_clock_went_back_are_made_on_time_and_counted_in_order() {
    let rig = Rig::new("backup-clock");
    let config = EngineConfig {
        housekeeping: Some(Housekeeping {
            backups_kept: 2,
            ..Housekeeping::default()
        }),
        ..EngineConfig::manual()
    };
    rig.clock.advance(Span::from_days(5));
    let engine = rig.start(config);
    assert!(engine.tick().failed().is_empty());
    assert_eq!(engine.read_store(|s| s.backups().unwrap().len()), 1);
    drop(engine);
    // The clock is set back four days. The backup is still due a day after the new time, not
    // four days after.
    rig.clock
        .set(rig.clock.now_time().minus(Span::from_days(4)).millis());
    let engine = rig.start(config);
    rig.clock.advance(Span::from_hours(25));
    assert!(engine.tick().failed().is_empty());
    let numbers: Vec<u64> =
        engine.read_store(|s| s.backups().unwrap().into_iter().map(|b| b.number).collect());
    assert_eq!(numbers, vec![1, 2]);
    // Keeping two keeps the two made last, not the two with the latest clock.
    rig.clock.advance(Span::from_hours(25));
    engine.tick();
    let numbers: Vec<u64> =
        engine.read_store(|s| s.backups().unwrap().into_iter().map(|b| b.number).collect());
    assert_eq!(numbers, vec![2, 3]);
    drop(engine);
    let _ = open_store(&rig.root);
}

/// enforces: R9
#[test]
fn r09_a_slow_retry_setting_cannot_push_the_outage_incident_past_ten_minutes() {
    let rig = Rig::new("outage-slow-retry");
    seeded_status(&rig);
    let engine = rig.manual();
    let mut slow = Policy::default();
    // First retry after four minutes, the next after eight: the second failure comes at four
    // minutes and the third at twelve, so only a clock-driven check can meet the rule.
    slow.backoff.base = Span::from_minutes(4);
    let sent = engine
        .submit(domain::command::Command::SetPolicy(Box::new(slow)))
        .unwrap();
    assert_eq!(sent, Reply::Done);
    rig.fake.set(Mode::Down);
    let started = rig.clock.now_time();
    while incident_fingerprints(&engine).is_empty() {
        engine.run_outbox_once();
        engine.tick();
        rig.clock.advance(Span::from_secs(10));
        assert!(
            rig.clock.now_time().since(started) < Span::from_minutes(10),
            "ten minutes of outage and still no incident"
        );
    }
    assert_eq!(incident_fingerprints(&engine), vec!["outage:local"]);
}

/// enforces: R9
#[test]
fn r09_a_connection_that_came_back_is_not_reported_by_the_clock_check() {
    let rig = Rig::new("outage-recovered");
    seeded_status(&rig);
    let engine = rig.manual();
    rig.fake.set(Mode::Down);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_minutes(1));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    rig.clock.advance(Span::from_minutes(20));
    engine.tick();
    assert!(incident_fingerprints(&engine).is_empty());
}

#[test]
fn a_refused_reading_of_the_settings_file_is_one_incident_that_ends_and_is_not_asked_nonstop() {
    let rig = Rig::new("file-refused");
    let engine = rig.start(EngineConfig {
        main_every: Some(Span::from_secs(30)),
        ..EngineConfig::manual()
    });
    engine.submit(add_project("app", "APP")).unwrap();
    *rig.fake.file_refused.lock().unwrap() = true;
    let open = || {
        engine.read(|s| {
            s.incidents()
                .values()
                .filter(|i| i.state == IncidentState::Open)
                .map(|i| i.fingerprint.clone())
                .collect::<Vec<_>>()
        })
    };
    let asked = || *rig.fake.files_asked.lock().unwrap();
    engine.tick();
    engine.tick();
    assert_eq!(open(), vec!["manifest:app"]);
    assert_eq!(asked(), 1, "asked again only after the interval");
    super::assert_plain_summaries(&engine);
    *rig.fake.file_refused.lock().unwrap() = false;
    rig.clock.advance(Span::from_minutes(1));
    engine.tick();
    assert_eq!(asked(), 2);
    assert_eq!(open(), Vec::<String>::new());
}

#[test]
fn an_incident_is_not_lost_because_what_the_other_side_said_is_long() {
    let rig = Rig::new("long-reason");
    let engine = rig.start(polling());
    engine.submit(add_project("app", "APP")).unwrap();
    *rig.fake.refusal.lock().unwrap() = "x".repeat(20_000);
    rig.fake.set(Mode::SaysNo);
    engine.tick();
    assert_eq!(incident_fingerprints(&engine), vec!["main-refused:app"]);
    let detail = engine.read(|s| s.incidents().values().next().unwrap().detail.clone());
    assert!(
        !detail.is_empty() && detail.len() <= 4_000,
        "{}",
        detail.len()
    );
}

#[test]
fn a_late_answer_for_an_older_main_is_not_made_true_by_a_report_that_skipped_the_current_one() {
    let rig = Rig::new("main-doubt");
    let engine = rig.start(polling());
    engine.submit(add_project("app", "APP")).unwrap();
    let say = |c: char| {
        rig.fake.main.lock().unwrap().commit = commit(c);
        engine.tick();
    };
    say('a');
    say('b');
    assert_eq!(main_of(&engine), Some(commit('b')));
    // An older answer arrives once: doubted, and `main` stays.
    say('a');
    assert_eq!(main_of(&engine), Some(commit('b')));
    // The forge says `b` again: the doubt is over. A later `a` is a new doubt, not a repeat.
    say('b');
    say('a');
    assert_eq!(main_of(&engine), Some(commit('b')));
}

// ------------------------------------------------------------------ calls that never return

fn short_calls() -> EngineConfig {
    let mut config = polling();
    config.call_timeout = std::time::Duration::from_millis(60);
    config.max_in_flight = 3;
    config
}

fn calls_starting(rig: &Rig, prefix: &str) -> usize {
    rig.fake
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.starts_with(prefix))
        .count()
}

/// enforces: R9
#[test]
fn r09_a_forge_that_never_answers_about_main_does_not_use_up_the_calls_the_engine_may_make() {
    let rig = Rig::new("main-hangs");
    let engine = rig.start(short_calls());
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    rig.seed_effect(super::fakes::stop_service("web"));
    let engine = rig.start(short_calls());
    rig.fake.set(Mode::MainHangs);
    for _ in 0..6 {
        engine.tick();
        rig.clock.advance(Span::from_minutes(31));
    }
    assert_eq!(
        calls_starting(&rig, "main "),
        1,
        "the question that has not come back is not asked again beside itself"
    );
    assert!(
        incident_fingerprints(&engine).contains(&"outage:local".to_string()),
        "a forge that stays silent is still an outage"
    );
    assert_eq!(
        engine.run_outbox_once(),
        OutboxStep::Executed,
        "other work goes on"
    );
    rig.fake.set(Mode::Works);
}

#[test]
fn a_meter_that_never_answers_is_asked_once_and_leaves_room_for_the_work() {
    let rig = Rig::new("meter-pile");
    rig.seed_effect(super::fakes::stop_service("web"));
    let engine = rig.start(short_calls());
    rig.fake.set(Mode::MetersHang);
    for _ in 0..6 {
        engine.poll_meters();
    }
    assert_eq!(calls_starting(&rig, "usage "), 1);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    rig.fake.set(Mode::Works);
}

#[test]
fn an_action_that_hangs_is_not_started_again_beside_itself() {
    let rig = Rig::new("effect-pile");
    rig.seed_effect(super::fakes::stop_service("web"));
    let engine = rig.start(short_calls());
    rig.fake.set(Mode::Hangs);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    for _ in 0..4 {
        rig.clock.advance(Span::from_minutes(31));
        assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    }
    assert_eq!(calls_starting(&rig, "stop "), 1);
    rig.fake.set(Mode::Works);
}

// ------------------------------------------------------------------ whose fault a failure is

/// enforces: R9
#[test]
fn r09_a_result_that_cannot_be_saved_is_not_blamed_on_the_connection() {
    let rig = Rig::new("save-not-outage");
    seeded_status(&rig);
    let engine = rig.manual();
    engine.fail_recording_results(true);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    engine.fail_recording_results(false);
    rig.clock.advance(Span::from_minutes(6));
    engine.tick();
    assert_eq!(
        incident_fingerprints(&engine),
        vec!["result-not-saved"],
        "the connection answered; it is the record that failed, and that is said"
    );
    super::assert_plain_summaries(&engine);
}

// ------------------------------------------------------------------ a clock set back

#[test]
fn a_clock_set_back_while_running_does_not_stop_the_forge_being_asked() {
    let rig = Rig::new("clock-poll");
    let engine = rig.start(EngineConfig {
        main_every: Some(Span::from_secs(30)),
        ..EngineConfig::manual()
    });
    engine.submit(add_project("app", "APP")).unwrap();
    engine.tick();
    assert_eq!(rig.fake.count(), 1);
    rig.clock
        .set(rig.clock.now_time().minus(Span::from_days(2)).millis());
    engine.tick();
    assert_eq!(rig.fake.count(), 2, "not two days from now");
}

/// enforces: R12
#[test]
fn a_clock_set_back_while_running_does_not_put_the_backup_off() {
    let rig = Rig::new("clock-backup-running");
    rig.clock.advance(Span::from_days(5));
    let engine = rig.start(EngineConfig {
        housekeeping: Some(Housekeeping::default()),
        ..EngineConfig::manual()
    });
    engine.tick();
    assert_eq!(engine.read_store(|s| s.backups().unwrap().len()), 1);
    rig.clock
        .set(rig.clock.now_time().minus(Span::from_days(4)).millis());
    engine.tick();
    rig.clock.advance(Span::from_hours(25));
    engine.tick();
    assert_eq!(engine.read_store(|s| s.backups().unwrap().len()), 2);
}

// ------------------------------------------------------------------ a late open

fn finish_ticket(rig: &Rig, ticket: &TicketId) {
    let mut store = open_store(&rig.root);
    let mut state = store.load().unwrap();
    let mut done = state.ticket(ticket).unwrap().clone();
    done.state = TicketState::Done;
    state.restore(Entity::Ticket(Box::new(done)));
    let changes = Changes {
        touched: vec![EntityRef::Ticket(ticket.clone())],
        ..Changes::default()
    };
    store.persist(&changes, &state, None, None).unwrap();
}

#[test]
fn a_change_request_is_not_opened_for_a_ticket_that_is_already_finished() {
    let rig = Rig::new("late-open");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.submit(new_change("app", "one")).unwrap();
    drop(engine);
    let ticket = TicketId::parse("APP-1").unwrap();
    // The open was waiting out a failed try while the change was merged.
    rig.seed_effect(EffectKind::ForgeOpenChange {
        project: ProjectId::parse("app").unwrap(),
        ticket: ticket.clone(),
        branch: "t/app-1".to_string(),
        head: commit('d'),
        title: "one".to_string(),
    });
    finish_ticket(&rig, &ticket);
    let engine = rig.manual();
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(rig.fake.count(), 0, "no request is left open for good");
}

#[test]
fn a_ring_longer_than_one_page_is_read_back_whole_after_a_restart() {
    let rig = Rig::new("ring-pages");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    // More rows than the store hands out at once (500), all inside the kept ticks.
    for _ in 0..90 {
        engine.tick();
    }
    let before = engine.recent_inputs().len();
    assert!(before > 600, "{before}");
    drop(engine);
    assert_eq!(rig.manual().recent_inputs().len(), before);
}
