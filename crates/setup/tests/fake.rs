//! Whole-setup tests on a fake machine in memory (`setup::fake`). They run
//! the same steps as a real run on a Windows, a macOS and a Linux machine, and
//! compare what the machine holds afterwards. Nothing here touches the real
//! machine, the network or the clock.
//!
//! Paths on a fake are `/`-separated on every system, so a Windows fake looks
//! like `C:/Users/Example` and these tests also run on a Linux build host.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::result_large_err
)]

use setup::fake::{EngineSeed, FakeMachine, Place, STEP_IMAGE};
use setup::host::{BINARY_NAME, Host, System, TEMP_MARK, sha256_hex};
use setup::manifest::{Entry, Manifest};
use setup::model::{Answers, Log, State, StepId, Verdict};
use setup::record::Record;
use setup::secrets::{SecretMeta, SecretStore};
use setup::steps::{self, Ctx, Tables};
use setup::uninstall;
use std::collections::BTreeMap;
use std::path::Path;

type Dump = BTreeMap<String, Vec<u8>>;

fn places() -> Vec<(&'static str, Place)> {
    vec![
        ("windows", Place::windows()),
        ("macos", Place::macos()),
        ("linux", Place::linux()),
    ]
}

fn tables(with_image: bool) -> Tables {
    let mut tables = Tables::load().unwrap();
    tables.step_image = with_image.then(|| STEP_IMAGE.to_string());
    tables
}

/// What `mandalia setup --defaults` does: load what was saved, then run every
/// step with the lock held.
fn setup_run(
    machine: &FakeMachine,
    tables: &Tables,
    answers: &Answers,
) -> (State, Result<Result<(), StepId>, String>) {
    let host = machine.host().placed(answers);
    let mut state = State::new(answers.clone());
    if let Ok(Some(saved)) = State::load(&host) {
        state.resume_pending = saved.resume_pending;
        state.folders_to_record = saved.folders_to_record;
    }
    let log = Log::default();
    let result = steps::run_locked(&mut Ctx {
        host: &host,
        tables,
        state: &mut state,
        log: &log,
    });
    (state, result)
}

fn finished(result: Result<Result<(), StepId>, String>) {
    assert_eq!(result, Ok(Ok(())));
}

fn installing() -> Answers {
    let mut answers = Answers::default();
    answers.dependencies.install_missing = true;
    answers.dependencies.accept_terms = true;
    answers
}

fn fresh_dump(place: &Place) -> Dump {
    FakeMachine::new(place.clone()).dump()
}

/// Fails with the names and contents that differ, readably.
fn same(a: &Dump, b: &Dump, what: &str) {
    let mut out = Vec::new();
    for key in a
        .keys()
        .chain(b.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        if a.get(key) != b.get(key) {
            let show = |d: &Dump| d.get(key).map(|v| String::from_utf8_lossy(v).to_string());
            let (x, y) = (show(a), show(b));
            let detail = match (x, y) {
                (Some(x), Some(y)) => {
                    let (xl, yl): (Vec<&str>, Vec<&str>) =
                        (x.lines().collect(), y.lines().collect());
                    let only_x: Vec<&&str> = xl.iter().filter(|l| !yl.contains(l)).collect();
                    let only_y: Vec<&&str> = yl.iter().filter(|l| !xl.contains(l)).collect();
                    format!("only in first: {only_x:?}\nonly in second: {only_y:?}")
                }
                (Some(_), None) => "only in first".to_string(),
                (None, _) => "only in second".to_string(),
            };
            out.push(format!("{key}\n{detail}"));
        }
    }
    assert!(out.is_empty(), "{what}: {}", out.join("\n"));
}

fn engine_check(state: &State) -> Verdict {
    state
        .steps
        .iter()
        .flat_map(|step| &step.checks)
        .find(|check| check.id == "engine" && check.title == "Container engine")
        .map(|check| check.verdict)
        .unwrap()
}

fn text(dump: &Dump, key: &str) -> String {
    String::from_utf8(dump.get(key).cloned().unwrap_or_default()).unwrap()
}

// ---------------------------------------------------------------- R21 to R23

#[test]
fn r21_another_program_named_mandalia_on_the_path_stops_setup() {
    for (name, mut place) in places() {
        place.path_dirs = vec![Path::new("/opt/other").to_path_buf()];
        let machine = FakeMachine::new(place);
        machine.put_file(&Path::new("/opt/other").join(BINARY_NAME), b"not ours");
        let (state, result) = setup_run(&machine, &tables(true), &Answers::default());
        assert_eq!(result, Ok(Err(StepId::Preflight)), "{name}");
        let detail = format!("{:?}", state.steps);
        assert!(detail.contains("/opt/other"), "{name}: {detail}");
        // Nothing of setup's was made before the stop except its own progress.
        let dump = machine.dump();
        assert!(
            !dump
                .keys()
                .any(|k| k.contains("Programs") || k.contains("volume:mandalia-home")),
            "{name}: {dump:?}"
        );
    }
}

#[test]
fn r22_install_then_uninstall_leaves_the_machine_as_it_was() {
    for (name, place) in places() {
        let before = fresh_dump(&place);
        let machine = FakeMachine::new(place);
        let (_, result) = setup_run(&machine, &tables(true), &Answers::default());
        finished(result);
        assert_ne!(machine.dump(), before, "{name}");

        let host = machine.host();
        let outcome = uninstall::run(&host, Some("home"), &Log::default()).unwrap();
        assert!(
            outcome.leftovers.is_empty(),
            "{name}: {:?}",
            outcome.leftovers
        );
        same(&machine.dump(), &before, name);
    }
}

#[test]
fn r22_uninstall_keeps_an_instance_it_was_not_told_to_delete() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let (_, result) = setup_run(&machine, &tables(true), &Answers::default());
        finished(result);
        let host = machine.host();
        let outcome = uninstall::run(&host, None, &Log::default()).unwrap();
        assert_eq!(outcome.kept.len(), 1, "{name}: {:?}", outcome.kept);
        let dump = machine.dump();
        assert!(
            dump.contains_key("volume:mandalia-home-data/config.toml"),
            "{name}"
        );
        assert!(!dump.keys().any(|k| k.contains("progress.json")), "{name}");
    }
}

#[test]
fn r23_each_stored_credential_is_listed_for_revocation_when_uninstalling() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let (_, result) = setup_run(&machine, &tables(true), &Answers::default());
        finished(result);
        let host = machine.host();
        let value = setup::model::SecretValue::new("sk-canary-0123456789".to_string());
        let store = SecretStore::at(&host, &host.instance_dir("home"));
        let meta = SecretMeta {
            name: "runtime.main.api_key".to_string(),
            kind: setup::model::OptionKind::Runtime,
            account: "main".to_string(),
            option: "test.api_key".to_string(),
            fingerprint: value.fingerprint(),
            revoke_hint: "The provider's key page.".to_string(),
            expiry: String::new(),
        };
        store.set(meta, &value).unwrap();

        let plan = uninstall::plan(&host, None).unwrap();
        assert_eq!(plan.credentials.len(), 1, "{name}");
        assert_eq!(plan.credentials[0].revoke_hint, "The provider's key page.");
        let outcome = uninstall::run(&host, Some("home"), &Log::default()).unwrap();
        assert_eq!(outcome.credentials.len(), 1, "{name}");
    }
}

// ---------------------------------------------------------------- R24 and R25

#[test]
fn r25_a_second_run_changes_nothing() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let tables = tables(true);
        let answers = Answers::default();
        let (_, first) = setup_run(&machine, &tables, &answers);
        finished(first);
        let after_first = machine.dump();

        machine.revive();
        let (state, second) = setup_run(&machine, &tables, &answers);
        finished(second);
        same(&machine.dump(), &after_first, name);
        assert_eq!(engine_check(&state), Verdict::Pass, "{name}");
        // Run again after a day: still the same, because no date is in a file.
        machine.set_now(machine.place().now + 86_400);
        let (_, third) = setup_run(&machine, &tables, &answers);
        finished(third);
        same(&machine.dump(), &after_first, name);
    }
}

#[test]
fn r25_a_run_that_changes_something_says_what_in_a_separate_list() {
    let machine = FakeMachine::new(Place::linux());
    let host = machine.host();
    let mut state = State::new(Answers::default());
    let log = Log::default();
    let tables = tables(true);
    steps::run_locked(&mut Ctx {
        host: &host,
        tables: &tables,
        state: &mut state,
        log: &log,
    })
    .unwrap()
    .unwrap();
    assert!(!log.changes().is_empty());
    let again = Log::default();
    let mut state = State::new(Answers::default());
    steps::run_locked(&mut Ctx {
        host: &host,
        tables: &tables,
        state: &mut state,
        log: &again,
    })
    .unwrap()
    .unwrap();
    assert_eq!(again.changes(), Vec::<String>::new());
}

#[test]
fn r25_stopped_at_any_effect_and_run_again_gives_the_same_result() {
    for (name, place) in places() {
        let tables = tables(true);
        let answers = Answers::default();
        let baseline = FakeMachine::new(place.clone());
        finished(setup_run(&baseline, &tables, &answers).1);
        let expected = baseline.dump();
        let effects = baseline.effect_count();
        assert!(effects > 20, "{name}: only {effects} effects");

        for n in 1..=effects {
            let machine = FakeMachine::new(place.clone());
            machine.fail_at(n);
            let _ = setup_run(&machine, &tables, &answers);
            assert!(machine.is_dead(), "{name}: effect {n} was never reached");
            machine.revive();
            finished(setup_run(&machine, &tables, &answers).1);
            same(
                &machine.dump(),
                &expected,
                &format!("{name}: stopped before effect {n}"),
            );
        }
    }
}

#[test]
fn r25_one_setup_at_a_time_a_second_says_the_first_is_running_and_stops() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let host = machine.host();
        let held = host.lock_setup().unwrap();
        let before = machine.dump();
        let (_, result) = setup_run(&machine, &tables(true), &Answers::default());
        let message = result.unwrap_err();
        assert!(message.contains("already running"), "{name}: {message}");
        assert_eq!(
            machine.dump(),
            before,
            "{name}: the second setup changed something"
        );
        drop(held);
        finished(setup_run(&machine, &tables(true), &Answers::default()).1);
    }
}

#[test]
fn r25_the_lock_is_given_back_when_a_run_is_killed() {
    let machine = FakeMachine::new(Place::linux());
    machine.fail_at(5);
    let _ = setup_run(&machine, &tables(true), &Answers::default());
    machine.revive();
    finished(setup_run(&machine, &tables(true), &Answers::default()).1);
}

#[test]
fn r25_a_whole_file_write_is_old_or_new_and_leaves_no_temporary_file() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place.clone());
        let host = machine.host();
        let dir = place.home.join("notes");
        host.make_dirs(&dir).unwrap();
        let file = dir.join("a.txt");
        host.write_atomic(&file, b"old").unwrap();

        machine.revive();
        host.write_atomic(&file, b"new").unwrap();
        let own_effects = machine.effect_count();
        assert_eq!(own_effects, 4, "{name}: {:?}", machine.effects());

        for n in 1..=own_effects {
            machine.put_file(&file, b"old");
            machine.fail_at(n);
            assert!(host.write_atomic(&file, b"new").is_err(), "{name} {n}");
            let seen = machine.file(&file).unwrap();
            assert!(seen == b"old" || seen == b"new", "{name} {n}: {seen:?}");
            // A leftover never counts as something in the folder.
            assert!(!host.has_contents(&dir) || machine.file(&file).is_some());
            machine.revive();
            host.remove_leftovers(std::slice::from_ref(&dir));
            assert!(
                !machine.dump().keys().any(|k| k.contains(TEMP_MARK)),
                "{name} {n}: {:?}",
                machine.dump().keys().collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn r25_a_leftover_temporary_file_does_not_make_an_empty_folder_not_empty() {
    let machine = FakeMachine::new(Place::linux());
    let host = machine.host();
    let dir = Path::new("/home/example/app");
    host.make_dirs(dir).unwrap();
    machine.put_file(&dir.join(format!("manifest.json{TEMP_MARK}7")), b"half");
    assert!(host.is_empty_dir(dir));
    assert!(!host.has_contents(dir));
    machine.put_file(&dir.join("mine.txt"), b"x");
    assert!(!host.is_empty_dir(dir));
}

// ---------------------------------------------------------------- R26 and R27

#[test]
fn r26_a_missing_engine_is_installed_by_the_package_manager_after_the_licence_is_accepted() {
    for (name, mut place) in [
        ("windows", Place::windows().without_engine()),
        ("macos", Place::macos().without_engine()),
    ] {
        place.os_feature = true;
        let machine = FakeMachine::new(place);

        // Without the licence being accepted nothing is installed.
        let mut refused = installing();
        refused.dependencies.accept_terms = false;
        let (_, result) = setup_run(&machine, &tables(true), &refused);
        assert_eq!(result, Ok(Err(StepId::Dependencies)), "{name}");
        assert!(
            !machine
                .effects()
                .iter()
                .any(|e| e.starts_with("package_install")),
            "{name}"
        );
        machine.revive();

        let (state, result) = setup_run(&machine, &tables(true), &installing());
        finished(result);
        let installs: Vec<String> = machine
            .effects()
            .into_iter()
            .filter(|e| e.starts_with("package_install"))
            .collect();
        assert_eq!(installs.len(), 1, "{name}: {installs:?}");
        assert!(
            installs[0].contains("4.103.0") || name == "macos",
            "{name}: {installs:?}"
        );
        assert!(
            text(&machine.dump(), "engine:state").starts_with("running"),
            "{name}"
        );
        assert_eq!(engine_check(&state), Verdict::Pass, "{name}");
    }
}

#[test]
fn r26_the_engine_is_never_called_proven_without_an_image_id_to_run() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let (state, result) = setup_run(&machine, &tables(false), &Answers::default());
        finished(result);
        assert_eq!(engine_check(&state), Verdict::NotAvailable, "{name}");
        let proof = state
            .steps
            .iter()
            .filter(|s| s.id == StepId::Prove)
            .flat_map(|s| &s.checks)
            .find(|c| c.id == "engine")
            .unwrap();
        assert_eq!(proof.verdict, Verdict::NotAvailable, "{name}");
        // No container was ever started, and nothing was pulled.
        assert!(
            !machine
                .effects()
                .iter()
                .any(|e| e.starts_with("container_run")),
            "{name}"
        );
    }
}

#[test]
fn r26_an_engine_older_than_the_minimum_is_refused_not_reinstalled() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        machine.set_engine(EngineSeed::Running {
            version: "25.0.3".to_string(),
        });
        let (state, result) = setup_run(&machine, &tables(true), &installing());
        assert_eq!(result, Ok(Err(StepId::Dependencies)), "{name}");
        assert!(format!("{:?}", state.steps).contains("26.0.0"), "{name}");
        assert!(
            !machine
                .effects()
                .iter()
                .any(|e| e.starts_with("package_install")),
            "{name}"
        );
    }
}

#[test]
fn r26_with_no_package_manager_an_installer_is_downloaded_and_checked_by_hash_and_signer() {
    let mut place = Place::windows().without_engine();
    place.os_feature = true;
    place.package_manager = false;
    let mut tables = tables(true);
    let row = &mut tables.deps.engine[0];
    assert_eq!(row.platform, "windows");
    row.installer_url = "https://example.test/installer.exe".to_string();
    row.installer_version = "4.103.0".to_string();
    row.installer_sha256 = sha256_hex(&place.installer);
    row.installer_signer = "Docker Inc".to_string();

    // The right file and signer: installed, and the scratch folder is gone.
    let machine = FakeMachine::new(place.clone());
    finished(setup_run(&machine, &tables, &installing()).1);
    assert!(machine.effects().iter().any(|e| e.starts_with("fetch")));
    assert!(
        machine
            .effects()
            .iter()
            .any(|e| e.starts_with("elevated /tmp/mandalia-setup"))
    );
    assert!(!machine.dump().keys().any(|k| k.contains("mandalia-setup/")));

    // A file with another hash is deleted and never run.
    let mut changed = place.clone();
    changed.installer = b"something else".to_vec();
    let machine = FakeMachine::new(changed);
    let (state, result) = setup_run(&machine, &tables, &installing());
    assert_eq!(result, Ok(Err(StepId::Dependencies)));
    assert!(format!("{:?}", state.steps).contains("SHA-256"));
    assert!(!machine.effects().iter().any(|e| e.starts_with("elevated")));
    assert!(!machine.dump().keys().any(|k| k.contains("mandalia-setup/")));

    // The right file from the wrong publisher is deleted and never run.
    let mut forged = place;
    forged.installer_signer = "CN=Somebody Else".to_string();
    let machine = FakeMachine::new(forged);
    let (_, result) = setup_run(&machine, &tables, &installing());
    assert_eq!(result, Ok(Err(StepId::Dependencies)));
    assert!(!machine.effects().iter().any(|e| e.starts_with("elevated")));
}

#[test]
fn r26_where_nothing_can_be_installed_the_person_gets_instructions() {
    let machine = FakeMachine::new(Place::linux().without_engine());
    let (state, result) = setup_run(&machine, &tables(true), &installing());
    assert_eq!(result, Ok(Err(StepId::Dependencies)));
    assert!(format!("{:?}", state.steps).contains("docs.docker.com/engine/install"));
    assert!(
        !machine
            .effects()
            .iter()
            .any(|e| e.starts_with("package_install"))
    );
}

#[test]
fn r27_a_restart_in_the_middle_resumes_at_sign_in_and_finishes() {
    let place = Place::windows().without_engine();
    assert!(!place.os_feature && place.feature_needs_restart);
    let machine = FakeMachine::new(place);
    let tables = tables(true);

    let (state, result) = setup_run(&machine, &tables, &installing());
    assert_eq!(result, Ok(Err(StepId::Dependencies)));
    assert!(state.resume_pending);
    let during = machine.dump();
    assert_eq!(text(&during, "system:os-feature"), "true");
    assert!(during.contains_key("registry:RunOnce/mandalia-setup-resume"));
    let manifest = Manifest::load(&machine.host()).unwrap();
    assert!(
        manifest
            .entries
            .iter()
            .any(|e| matches!(e, Entry::ResumeAtLogin { .. }))
    );

    // The computer restarts and the person signs in: the command runs once.
    machine.revive();
    let command = machine.sign_in_again().unwrap();
    assert!(command.contains("setup"), "{command}");
    assert!(machine.resume_command().is_none());

    let (state, result) = setup_run(&machine, &tables, &installing());
    finished(result);
    assert!(!state.resume_pending);
    let done = machine.dump();
    assert!(!done.contains_key("registry:RunOnce/mandalia-setup-resume"));
    assert!(text(&done, "engine:state").starts_with("running"));
    assert_eq!(engine_check(&state), Verdict::Pass);
}

#[test]
fn r27_being_killed_around_the_restart_still_resumes_to_the_same_result() {
    let tables = tables(true);
    let place = Place::windows().without_engine();
    // The uninterrupted run, with the restart in the middle.
    let reference = FakeMachine::new(place.clone());
    let _ = setup_run(&reference, &tables, &installing());
    reference.revive();
    reference.sign_in_again();
    finished(setup_run(&reference, &tables, &installing()).1);
    let expected = reference.dump();

    for n in 1..=40 {
        let machine = FakeMachine::new(place.clone());
        machine.fail_at(n);
        let _ = setup_run(&machine, &tables, &installing());
        machine.revive();
        let _ = setup_run(&machine, &tables, &installing());
        machine.sign_in_again();
        finished(setup_run(&machine, &tables, &installing()).1);
        same(
            &machine.dump(),
            &expected,
            &format!("killed before effect {n}"),
        );
    }
}

// ---------------------------------------------------------------- terms and the record

#[test]
fn r26_terms_are_kept_once_for_each_item_wording_and_person() {
    for (name, mut place) in [
        ("windows", Place::windows().without_engine()),
        ("macos", Place::macos().without_engine()),
    ] {
        place.os_feature = true;
        let machine = FakeMachine::new(place);
        let tables = tables(true);
        finished(setup_run(&machine, &tables, &installing()).1);
        let host = machine.host();
        let first = Record::load(&host).unwrap();
        assert_eq!(first.terms.len(), 1, "{name}");

        // The engine goes away and setup installs it a second time.
        machine.set_engine(EngineSeed::Absent);
        machine.set_now(machine.place().now + 3600);
        finished(setup_run(&machine, &tables, &installing()).1);
        let second = Record::load(&host).unwrap();
        assert_eq!(second.terms, first.terms, "{name}: the terms grew");
    }
}

#[test]
fn r25_dates_and_names_live_only_in_the_record() {
    for (name, mut place) in [
        ("windows", Place::windows().without_engine()),
        ("macos", Place::macos().without_engine()),
    ] {
        place.os_feature = true;
        let machine = FakeMachine::new(place.clone());
        finished(setup_run(&machine, &tables(true), &installing()).1);
        let a = machine.dump();
        // Another day and another person give the same files except the record.
        let mut other = place;
        other.now += 1_000_000;
        other.user = "Sam".to_string();
        let machine = FakeMachine::new(other);
        finished(setup_run(&machine, &tables(true), &installing()).1);
        let b = machine.dump();
        let changed: Vec<&String> = a.keys().filter(|k| a.get(*k) != b.get(*k)).collect();
        assert!(
            changed
                .iter()
                .all(|k| k.ends_with("record.json") || k.ends_with("report.md")),
            "{name}: {changed:?}"
        );
    }
}

// ---------------------------------------------------------------- the four kinds and schema numbers

#[test]
fn r25_a_file_from_a_newer_release_is_refused_in_plain_words() {
    let machine = FakeMachine::new(Place::linux());
    let host = machine.host();
    for path in [host.manifest_path(), host.record_path(), host.state_path()] {
        machine.put_file(&path, br#"{"schema": 99}"#);
    }
    let manifest = Manifest::load(&host).unwrap_err();
    let record = Record::load(&host).unwrap_err();
    let state = State::load(&host).unwrap_err();
    for message in [manifest, record, state] {
        assert!(message.contains("newer version"), "{message}");
    }
    assert!(
        Answers::from_toml("schema = 99", &Tables::load().unwrap().catalogue)
            .unwrap_err()
            .contains("newer version")
    );
    // Setup then does not touch what it cannot read.
    machine.revive();
    machine.put_file(&host.state_path(), b"");
    let manifest_before = machine.file(&host.manifest_path()).unwrap();
    let record_before = machine.file(&host.record_path()).unwrap();
    let (_, result) = setup_run(&machine, &tables(true), &Answers::default());
    assert_ne!(result, Ok(Ok(())));
    assert_eq!(
        machine.file(&host.manifest_path()).unwrap(),
        manifest_before
    );
    assert_eq!(machine.file(&host.record_path()).unwrap(), record_before);
}

#[test]
fn r25_a_missing_field_takes_its_default() {
    let machine = FakeMachine::new(Place::linux());
    let host = machine.host();
    machine.put_file(&host.manifest_path(), br#"{"schema": 1}"#);
    machine.put_file(&host.record_path(), br#"{"schema": 1}"#);
    assert!(Manifest::load(&host).unwrap().entries.is_empty());
    assert!(Record::load(&host).unwrap().terms.is_empty());
}

// ---------------------------------------------------------------- 11.5, L31 and L32

#[test]
fn r25_an_existing_empty_application_folder_is_usable_and_stays_empty_until_install() {
    // A Windows fake has drive paths, which a Linux build host does not take
    // for whole folders, so a chosen folder is tried on the other two.
    for (name, mut place) in places().into_iter().filter(|(name, _)| *name != "windows") {
        let chosen = place.home.join("my-app").join("mandalia");
        place.existing_folders.push(chosen.clone());
        let machine = FakeMachine::new(place);
        let mut answers = Answers::default();
        answers.folders.install = chosen.display().to_string();
        let tables = tables(true);
        let host = machine.host().placed(&answers);
        assert_eq!(host.install_dir, chosen, "{name}");

        // The folders step runs first and saves progress. Progress goes
        // outside the application folder, so the folder is still empty.
        let mut state = State::new(answers.clone());
        let log = Log::default();
        let mut ctx = Ctx {
            host: &host,
            tables: &tables,
            state: &mut state,
            log: &log,
        };
        assert_ne!(
            steps::run_step(&mut ctx, StepId::Folders),
            setup::model::StepStatus::Failed,
            "{name}"
        );
        assert!(
            host.is_empty_dir(&chosen),
            "{name}: {:?}",
            machine.dump().keys().collect::<Vec<_>>()
        );
        assert!(
            machine
                .dump()
                .keys()
                .any(|k| k.ends_with("setup/progress.json")),
            "{name}"
        );

        // The whole run then installs into it.
        let (_, result) = setup_run(&machine, &tables, &answers);
        finished(result);
        assert!(
            machine
                .dump()
                .keys()
                .any(|k| k.ends_with("my-app/mandalia/manifest.json")),
            "{name}"
        );
    }
}

#[test]
fn l31_whatever_setup_made_before_being_stopped_is_listed_and_removed_again() {
    for (name, place) in places() {
        let tables = tables(true);
        let before = fresh_dump(&place);
        let baseline = FakeMachine::new(place.clone());
        finished(setup_run(&baseline, &tables, &Answers::default()).1);
        for n in 1..=baseline.effect_count() {
            let machine = FakeMachine::new(place.clone());
            machine.fail_at(n);
            let _ = setup_run(&machine, &tables, &Answers::default());
            machine.revive();
            let host = machine.host();
            if host.is_file(&host.manifest_path()) {
                let outcome = uninstall::run(&host, Some("home"), &Log::default()).unwrap();
                assert!(
                    outcome.leftovers.is_empty(),
                    "{name} {n}: {:?}",
                    outcome.leftovers
                );
                // The engine test's scratch volume, if the stop came in the middle
                // of it, is removed by the next run (checked above), not by uninstall.
                let mut left = machine.dump();
                left.remove("volume:mandalia-setup-probe");
                same(
                    &left,
                    &before,
                    &format!("{name}: stopped before effect {n}"),
                );
            } else {
                // Before the manifest existed, only setup's own progress, a half-written
                // temporary file (removed by the next run) and
                // the folders around it can be there.
                let extra: Vec<String> = machine
                    .dump()
                    .keys()
                    .filter(|k| !before.contains_key(*k))
                    .filter(|k| *k != "volume:mandalia-setup-probe" && !k.contains(TEMP_MARK))
                    .filter(|k| !k.contains("/setup") && !k.starts_with("dir:"))
                    .cloned()
                    .collect();
                assert!(extra.is_empty(), "{name} {n}: {extra:?}");
            }
        }
    }
}

#[test]
fn l32_a_credential_value_is_only_in_its_own_file_and_its_metadata_has_no_date() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let (_, result) = setup_run(&machine, &tables(true), &Answers::default());
        finished(result);
        let host = machine.host();
        let value = setup::model::SecretValue::new("sk-canary-0123456789".to_string());
        let store = SecretStore::at(&host, &host.instance_dir("home"));
        let meta = SecretMeta {
            name: "runtime.main.api_key".to_string(),
            kind: setup::model::OptionKind::Runtime,
            account: "main".to_string(),
            option: "test.api_key".to_string(),
            fingerprint: value.fingerprint(),
            revoke_hint: "The provider's key page.".to_string(),
            expiry: String::new(),
        };
        store.set(meta, &value).unwrap();
        // Run setup again: it rewrites the report, the record and the progress.
        let (state, result) = setup_run(&machine, &tables(true), &Answers::default());
        finished(result);
        let holders: Vec<String> = machine
            .dump()
            .into_iter()
            .filter(|(_, bytes)| String::from_utf8_lossy(bytes).contains("sk-canary-0123456789"))
            .map(|(key, _)| key)
            .collect();
        assert_eq!(
            holders,
            vec!["volume:mandalia-home-data/secrets/runtime.main.api_key"],
            "{name}"
        );
        assert!(
            setup::steps::leaked_into(&host, &state.answers).is_empty(),
            "{name}"
        );
        let index = text(
            &machine.dump(),
            "volume:mandalia-home-data/secrets/index.json",
        );
        assert!(
            index.contains("revoke_hint") && index.contains("fingerprint"),
            "{name}"
        );
        assert!(!index.contains("_at"), "{name}: {index}");
    }
}

#[test]
fn the_fake_systems_are_what_they_say_they_are() {
    for (system, place) in [
        (System::Windows, Place::windows()),
        (System::Macos, Place::macos()),
        (System::Linux, Place::linux()),
    ] {
        let machine = FakeMachine::new(place);
        let host: Host = machine.host();
        assert_eq!(host.machine().system(), system);
    }
}
