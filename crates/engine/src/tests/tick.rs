//! The tick: each phase behind its own failure boundary (L4), incidents with their captured
//! ticks, start-up, housekeeping and the meters.

use super::fakes::Rig;
use super::submit::{add_project, new_change};
use crate::config::{EngineConfig, Housekeeping};
use crate::core::FailMode;
use crate::phases::{Phase, PhaseOutcome};
use domain::command::Command;
use domain::model::account::{Reading, UsageWindow};
use domain::model::infra::IncidentKind;
use domain::time::Span;
use domain::types::AccountId;

fn phase_incidents(engine: &crate::Engine) -> Vec<(String, u32)> {
    engine.read(|s| {
        s.incidents()
            .values()
            .filter(|i| i.kind == IncidentKind::Phase)
            .map(|i| (i.fingerprint.clone(), i.count))
            .collect()
    })
}

/// enforces: L4
#[test]
fn l04_each_phase_failing_alone_leaves_the_others_running_and_records_one_incident() {
    for mode in [FailMode::Error, FailMode::Panic] {
        for failing in Phase::ALL {
            let rig = Rig::new("phase-fails");
            let engine = rig.manual();
            engine.fail_phase(Some((failing, mode)));
            let report = engine.tick();
            assert_eq!(report.phases.len(), Phase::ALL.len());
            assert_eq!(report.failed(), vec![failing], "{mode:?} {failing:?}");
            for p in &report.phases {
                if p.phase != failing {
                    assert_eq!(
                        p.outcome,
                        PhaseOutcome::Ok,
                        "{:?} after {failing:?}",
                        p.phase
                    );
                }
            }
            let name = format!("phase:{}", failing.name());
            assert_eq!(phase_incidents(&engine), vec![(name.clone(), 1)]);
            // The same failure again is one more sighting of the same incident.
            engine.tick();
            assert_eq!(phase_incidents(&engine), vec![(name, 2)]);
            // What a phase half did in memory before it stopped is not kept.
            assert!(!engine.read(|s| s.is_paused()), "{mode:?} {failing:?}");
            super::assert_plain_summaries(&engine);
            // The incident, and the state, are on the disk too.
            let live = engine.read(Clone::clone);
            let loaded = engine.read_store(|s| s.load().unwrap());
            assert!(
                crate::record::same_bytes(&live, &loaded),
                "{mode:?} {failing:?}"
            );
        }
    }
}

#[test]
fn a_phase_that_fails_does_not_stop_the_work_after_it() {
    let rig = Rig::new("work-goes-on");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.submit(new_change("app", "one")).unwrap();
    engine.fail_phase(Some((Phase::Expire, FailMode::Panic)));
    let report = engine.tick();
    assert_eq!(report.failed(), vec![Phase::Expire]);
    // Advance came after the failure and still started the ticket's run.
    assert!(engine.read(|s| s.tickets().values().all(|t| t.run.is_some())));
    // Once the fault is gone the engine is whole again.
    engine.fail_phase(None);
    assert!(engine.tick().failed().is_empty());
}

#[test]
fn an_incident_captures_the_ticks_of_its_inputs() {
    let rig = Rig::new("capture");
    let engine = rig.manual();
    engine.tick();
    engine.fail_phase(Some((Phase::Garbage, FailMode::Error)));
    engine.tick();
    let range = engine.read(|s| {
        s.incidents()
            .values()
            .find(|i| i.kind == IncidentKind::Phase)
            .and_then(|i| i.replay)
    });
    let range = range.expect("a range");
    assert!(range.from_tick <= range.to_tick);
    assert_eq!(range.to_tick, 2);
    // The rows of that range are available to replay.
    let rows = engine.recent_inputs();
    assert!(rows.iter().any(|r| r.tick == range.to_tick));
}

#[test]
fn an_incident_the_domain_opens_is_given_its_ticks_too() {
    let rig = Rig::new("capture-domain");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.submit(new_change("app", "one")).unwrap();
    engine
        .submit(Command::RunnerRegister(domain::command::NewRunner {
            id: domain::types::RunnerId::parse("r1").unwrap(),
            labels: vec!["linux".to_string()],
            capacity: 4,
            modes: vec![domain::model::infra::ExecMode::Container],
            holds_credentials: false,
        }))
        .unwrap();
    // A hold with no end, made through the test hook, is a stall after three ticks.
    let ticket = engine.read(|s| s.tickets().keys().next().cloned().unwrap());
    engine.submit(Command::InjectStuckHold { ticket }).unwrap();
    for _ in 0..4 {
        engine.tick();
    }
    let stalls: Vec<_> = engine.read(|s| {
        s.incidents()
            .values()
            .filter(|i| i.kind == IncidentKind::Stall)
            .map(|i| i.replay)
            .collect()
    });
    assert_eq!(stalls.len(), 1, "{stalls:?}");
    assert!(stalls[0].is_some());
}

#[test]
fn the_tick_reports_every_phase_with_its_time() {
    let rig = Rig::new("report");
    let engine = rig.manual();
    let report = engine.tick();
    let order: Vec<Phase> = report.phases.iter().map(|p| p.phase).collect();
    assert_eq!(order, Phase::ALL.to_vec());
    assert_eq!(engine.last_tick().unwrap(), report);
    assert_eq!(report.tick, 1);
}

fn with_house() -> EngineConfig {
    EngineConfig {
        housekeeping: Some(Housekeeping::default()),
        ..EngineConfig::manual()
    }
}

#[test]
fn housekeeping_backs_up_once_and_prunes_when_it_is_due() {
    let rig = Rig::new("house");
    let engine = rig.start(with_house());
    assert!(engine.tick().failed().is_empty());
    assert_eq!(engine.read_store(|s| s.backups().unwrap().len()), 1);
    // Nothing is due a minute later.
    rig.clock.advance(Span::from_minutes(1));
    engine.tick();
    assert_eq!(engine.read_store(|s| s.backups().unwrap().len()), 1);
    assert!(
        !engine
            .recent_inputs()
            .iter()
            .any(|r| r.input.contains("prune"))
    );
    // After an hour the prune command is sent, and it is recorded like any command.
    rig.clock.advance(Span::from_hours(1));
    engine.tick();
    assert!(
        engine
            .recent_inputs()
            .iter()
            .any(|r| r.input.contains("prune"))
    );
}

/// enforces: R12
#[test]
fn r12_a_backup_that_cannot_be_made_is_an_incident_at_the_first_miss() {
    let rig = Rig::new("backup-miss");
    let engine = rig.start(with_house());
    // Put a file where the backups folder should be.
    let dir = engine.read_store(|s| s.layout().backups.clone());
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(&dir, b"not a folder").unwrap();
    let report = engine.tick();
    assert!(report.failed().is_empty(), "the tick itself went on");
    let found = engine.read(|s| {
        s.incidents()
            .values()
            .filter(|i| i.fingerprint == "backup-missed")
            .count()
    });
    assert_eq!(found, 1);
}

#[test]
fn the_meters_hold_an_account_that_is_nearly_used_up() {
    let rig = Rig::new("meters");
    let engine = rig.manual();
    let resets = rig.clock.now_time().plus(Span::from_hours(3));
    *rig.fake.reading.lock().unwrap() = Reading::Windows(vec![UsageWindow {
        name: "5h".to_string(),
        percent: 97,
        resets,
    }]);
    assert!(engine.poll_meters() >= 1);
    let held = engine.read(|s| {
        s.accounts()
            .get(&AccountId::scripted())
            .and_then(|a| a.usage.hold_until)
    });
    assert_eq!(held, Some(resets));
}
/// enforces: R19
#[test]
fn r19_a_damaged_file_is_one_incident_whether_a_read_or_the_daily_check_finds_it() {
    let rig = Rig::new("damaged");
    let engine = rig.start(with_house());
    assert!(engine.tick().failed().is_empty());
    let blobs = engine.read_store(|s| s.blobs().clone());
    let dir = engine.read_store(|s| s.layout().blobs.clone());
    let damage = |bytes: &[u8]| {
        let hash = blobs.put(bytes).unwrap();
        let path = dir.join(&hash.as_str()[..2]).join(hash.as_str());
        std::fs::write(path, b"something else").unwrap();
        hash
    };
    let found = || {
        let all = engine.read(|s| s.incidents().values().cloned().collect::<Vec<_>>());
        all.iter()
            .filter(|i| i.fingerprint.starts_with("damaged-file:"))
            .count()
    };
    let read = damage(b"read by someone");
    assert!(blobs.get(&read).is_err());
    assert!(blobs.get(&read).is_err());
    engine.tick();
    assert_eq!(found(), 1, "a failed read");
    damage(b"found soon after the start");
    // A computer that is off every night never runs a whole day at a stretch.
    rig.clock.advance(Span::from_minutes(10));
    engine.tick();
    assert_eq!(found(), 2, "the first check");
    damage(b"nobody reads this one");
    rig.clock.advance(Span::from_days(1));
    engine.tick();
    assert_eq!(found(), 3, "the daily check");
}
