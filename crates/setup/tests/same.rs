//! "The same setup every time" (`10-installer.md` section 11): the three
//! promises, on the Windows, macOS and Linux fake hosts. Nothing here touches
//! the real machine, the network or the clock.
//!
//! Again: the same answers change nothing. Anywhere: the same answers give the
//! same settings on any computer. Interrupted: stopped at any host effect and
//! run again, the result is the one of a run never stopped.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::result_large_err
)]

use proptest::prelude::*;
use setup::doctor;
use setup::fake::{FakeMachine, Place, STEP_IMAGE};
use setup::model::{AccountAnswers, Answers, Log, State, StepId, Verdict};
use setup::render::{render_settings, render_settings_text};
use setup::steps::{self, Ctx, Tables};
use std::collections::BTreeMap;
use std::path::Path;

type Dump = BTreeMap<String, Vec<u8>>;

const CONFIG: &str = "volume:mandalia-work-data/config.toml";
const PERSONAL: &str = "volume:mandalia-work-data/personal.toml";
const CONFIG_PATH: &str = "/volume/mandalia-work-data/config.toml";
const PERSONAL_PATH: &str = "/volume/mandalia-work-data/personal.toml";

fn places() -> Vec<(&'static str, Place)> {
    vec![
        ("windows", Place::windows()),
        ("macos", Place::macos()),
        ("linux", Place::linux()),
    ]
}

fn tables() -> Tables {
    let mut tables = Tables::load().unwrap();
    tables.step_image = Some(STEP_IMAGE.to_string());
    tables
}

/// Answers that differ from the defaults in every kind of key.
fn chosen() -> Answers {
    let mut answers = Answers::default();
    answers.dependencies.install_missing = true;
    answers.dependencies.accept_terms = true;
    answers.instance.name = "work".to_string();
    answers.instance.listen = "127.0.0.1:7811".to_string();
    answers.instance.parallel_steps = 2;
    answers.runner.capacity = 5;
    answers.look.name = "Zinnia Canary".to_string();
    answers.look.colours = "plum-and-blush".to_string();
    answers.look.light = "lamplight".to_string();
    answers.look.typefaces = "round".to_string();
    answers.look.text_size = "large".to_string();
    answers
}

/// What `mandalia setup --answers` does: load what was saved, then run every
/// step with the lock held.
fn run(machine: &FakeMachine, answers: &Answers) -> (Log, Result<Result<(), StepId>, String>) {
    let tables = tables();
    let host = machine.host().placed(answers);
    let mut state = State::new(answers.clone());
    if let Ok(Some(saved)) = State::load(&host) {
        state.resume_pending = saved.resume_pending;
        state.folders_to_record = saved.folders_to_record;
    }
    let log = Log::default();
    let result = steps::run_locked(&mut Ctx {
        host: &host,
        tables: &tables,
        state: &mut state,
        log: &log,
    });
    (log, result)
}

fn finished(machine: &FakeMachine, answers: &Answers) -> Log {
    let (log, result) = run(machine, answers);
    assert_eq!(result, Ok(Ok(())));
    log
}

fn text(dump: &Dump, key: &str) -> String {
    String::from_utf8(dump.get(key).cloned().unwrap_or_default()).unwrap()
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
            out.push(format!(
                "{key}\nfirst: {:?}\nsecond: {:?}",
                show(a),
                show(b)
            ));
        }
    }
    assert!(out.is_empty(), "{what}: {}", out.join("\n"));
}

// ---------------------------------------------------------------- again

#[test]
fn r28_again_a_second_run_with_the_same_answers_changes_nothing() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let answers = chosen();
        finished(&machine, &answers);
        let first = machine.dump();
        assert!(first.contains_key(CONFIG), "{name}: no config.toml");
        assert!(first.contains_key(PERSONAL), "{name}: no personal.toml");
        let log = finished(&machine, &answers);
        same(&first, &machine.dump(), &format!("{name}: second run"));
        assert_eq!(
            log.changes(),
            Vec::<String>::new(),
            "{name}: said it changed something"
        );
        // A day later, with the clock moved: still nothing.
        machine.set_now(1_800_000_000 + 86_400);
        finished(&machine, &answers);
        same(&first, &machine.dump(), &format!("{name}: a day later"));
    }
}

// ---------------------------------------------------------------- anywhere

/// The same kind of machine under another account, with another clock,
/// language, time zone, other folders already there and no package manager.
fn another(place: &Place) -> Place {
    let mut other = place.clone();
    let swap = |path: &Path| {
        std::path::PathBuf::from(
            path.display()
                .to_string()
                .replace("Example", "Sam")
                .replace("example", "sam"),
        )
    };
    other.user = "Sam".to_string();
    other.home = swap(&place.home);
    other.local_data = swap(&place.local_data);
    other.existing_folders = place.existing_folders.iter().map(|p| swap(p)).collect();
    other.existing_folders.push(other.home.join("Documents"));
    other.existing_folders.push(other.home.join("Projects"));
    other.locale = "nl_NL".to_string();
    other.time_zone = "Asia/Tokyo".to_string();
    other.now = 1_900_000_000;
    other.package_manager = !place.package_manager;
    other
}

/// The table of one config file, without the keys that belong to the place.
fn without_place(text: &str) -> toml::Table {
    let mut table: toml::Table = text.parse().unwrap();
    for path in config::place_keys() {
        let parts: Vec<&str> = path.split('.').collect();
        remove_at(&mut table, &parts);
    }
    table
}

fn remove_at(table: &mut toml::Table, parts: &[&str]) {
    match parts {
        [] => {}
        [key] => {
            table.remove(*key);
        }
        [first, rest @ ..] => {
            if let Some(inner) = table.get_mut(*first).and_then(toml::Value::as_table_mut) {
                remove_at(inner, rest);
            }
        }
    }
}

#[test]
fn r28_anywhere_the_same_answers_give_the_same_settings_on_another_computer() {
    let answers = chosen();
    let mut settings = Vec::new();
    for (name, place) in places() {
        let one = FakeMachine::new(place.clone());
        let two = FakeMachine::new(another(&place));
        finished(&one, &answers);
        finished(&two, &answers);
        let (a, b) = (one.dump(), two.dump());
        let (ta, tb) = (text(&a, CONFIG), text(&b, CONFIG));
        let (ca, cb) = (config::parse(&ta), config::parse(&tb));
        assert_eq!(ca.problems, vec![], "{name}");
        assert_eq!(
            config::canonical_settings(&ca.config),
            config::canonical_settings(&cb.config),
            "{name}"
        );
        assert_eq!(
            config::fingerprint(&ca.config),
            config::fingerprint(&cb.config),
            "{name}"
        );
        // Every key that differs between the two files is a Place key.
        assert_eq!(without_place(&ta), without_place(&tb), "{name}");
        // The projects folder is the one place key that differs, and it does.
        assert_ne!(
            ta, tb,
            "{name}: the projects folder should follow the account"
        );
        // What else lives in the data root is the same too: nothing there is
        // read from the computer or the account.
        let rest = |dump: &Dump| -> Dump {
            dump.iter()
                .filter(|(k, _)| k.starts_with("volume:") && k.as_str() != CONFIG)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        same(&rest(&a), &rest(&b), &format!("{name}: data root"));
        settings.push((name, config::fingerprint(&ca.config), without_place(&ta)));
    }
    // And the same on every system.
    for pair in settings.windows(2) {
        assert_eq!(pair[0].1, pair[1].1, "{} and {}", pair[0].0, pair[1].0);
        assert_eq!(pair[0].2, pair[1].2, "{} and {}", pair[0].0, pair[1].0);
    }
}

// ---------------------------------------------------------------- interrupted

#[test]
fn r28_interrupted_at_every_effect_and_run_again_gives_the_same_result() {
    for (name, place) in places() {
        let answers = chosen();
        let baseline = FakeMachine::new(place.clone());
        finished(&baseline, &answers);
        let expected = baseline.dump();
        let effects = baseline.effect_count();
        assert!(effects > 20, "{name}: only {effects} effects");
        for n in 1..=effects {
            let machine = FakeMachine::new(place.clone());
            machine.fail_at(n);
            let _ = run(&machine, &answers);
            assert!(machine.is_dead(), "{name}: effect {n} was never reached");
            machine.revive();
            finished(&machine, &answers);
            same(
                &machine.dump(),
                &expected,
                &format!("{name}: stopped before effect {n}"),
            );
        }
    }
}

#[test]
fn r25_a_changed_answer_stopped_at_every_effect_and_run_again_gives_the_same_result() {
    for (name, place) in places() {
        let first = chosen();
        let mut second = chosen();
        second.runner.capacity = 9;
        second.look.light = "day".to_string();
        let baseline = FakeMachine::new(place.clone());
        finished(&baseline, &first);
        baseline.revive();
        let before = baseline.effect_count();
        finished(&baseline, &second);
        let expected = baseline.dump();
        let effects = baseline.effect_count() - before;
        assert!(effects >= 2, "{name}: the change took {effects} effects");
        for n in 1..=effects {
            let machine = FakeMachine::new(place.clone());
            finished(&machine, &first);
            machine.fail_at(n);
            let _ = run(&machine, &second);
            assert!(machine.is_dead(), "{name}: effect {n} was never reached");
            machine.revive();
            finished(&machine, &second);
            same(
                &machine.dump(),
                &expected,
                &format!("{name}: stopped before effect {n}"),
            );
        }
    }
}

// ---------------------------------------------------------------- any order

fn account(id: &str, option: &str, secret: &str) -> AccountAnswers {
    AccountAnswers {
        id: id.to_string(),
        option: option.to_string(),
        accept_terms: true,
        secret: secret.to_string(),
    }
}

fn settings_text(answers: &Answers) -> String {
    render_settings_text(&render_settings(answers, &Tables::load().unwrap()).unwrap()).unwrap()
}

proptest! {
    #[test]
    fn r28_any_order_of_accounts_code_hosts_and_folders_gives_the_same_settings(
        runtimes in Just(vec!["alpha", "bravo", "charlie", "delta"]).prop_shuffle(),
        forges in Just(vec!["gh-one", "gh-two", "gh-three"]).prop_shuffle(),
        folders in Just(vec!["/work/apple", "/work/banana", "/work/cherry"]).prop_shuffle(),
        keep_runtimes in 0usize..=4,
        keep_forges in 0usize..=3,
    ) {
        let build = |runtimes: &[&str], forges: &[&str], folders: &[&str]| {
            let mut answers = Answers::default();
            for id in runtimes {
                answers.runtime_account.push(account(id, "claude-code.api_key", &format!("env:KEY_{}", id.to_uppercase().replace('-', "_"))));
            }
            for id in forges {
                answers.forge.push(account(id, "github.token", &format!("env:T_{}", id.to_uppercase().replace('-', "_"))));
            }
            answers.folders.repositories = folders.iter().map(|f| (*f).to_string()).collect();
            answers
        };
        let (r, f) = (&runtimes[..keep_runtimes], &forges[..keep_forges]);
        let mut sorted_r = r.to_vec();
        sorted_r.sort_unstable();
        let mut sorted_f = f.to_vec();
        sorted_f.sort_unstable();
        let mut sorted_folders = folders.clone();
        sorted_folders.sort_unstable();
        let shuffled = settings_text(&build(r, f, &folders));
        let plain = settings_text(&build(&sorted_r, &sorted_f, &sorted_folders));
        prop_assert_eq!(shuffled, plain);
    }

    #[test]
    fn r28_any_order_of_the_sections_of_the_answers_file_gives_the_same_settings(
        order in Just((0..6).collect::<Vec<usize>>()).prop_shuffle(),
        flip in any::<bool>(),
    ) {
        let sections = [
            "[instance]\nname = \"work\"\nlisten = \"127.0.0.1:7811\"\n",
            "[runner]\ncapacity = 5\n",
            "[look]\ncolours = \"sage-and-cream\"\nlight = \"day\"\n",
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"anthropic-api\"\nauth = \"api_key\"\naccept_terms = true\napi_key = \"env:K\"\n",
            "[[forge]]\nid = \"gh\"\nkind = \"github\"\nauth = \"token\"\ntoken = \"env:T\"\n",
            "[profiles]\nsmall = \"m1\"\nlarge = \"m2\"\n",
        ];
        let catalogue = Tables::load().unwrap().catalogue;
        let in_order: String = sections.concat();
        let mut shuffled: String = order.iter().map(|i| sections[*i]).collect();
        if flip {
            shuffled = format!("schema = 1\n{shuffled}");
        }
        let a = Answers::from_toml(&in_order, &catalogue).unwrap();
        let b = Answers::from_toml(&shuffled, &catalogue).unwrap();
        prop_assert_eq!(&a, &b);
        prop_assert_eq!(settings_text(&a), settings_text(&b));
    }
}

// ---------------------------------------------------------------- golden

const GOLDEN: &str = include_str!("../../config/golden/defaults.fingerprint");

#[test]
fn r28_golden_fingerprint_of_the_defaults_is_what_setup_defaults_writes() {
    let golden = GOLDEN.trim();
    let rendered = render_settings(&Answers::default(), &Tables::load().unwrap()).unwrap();
    assert_eq!(config::fingerprint(&rendered), golden);
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        finished(&machine, &Answers::default());
        let written = text(&machine.dump(), "volume:mandalia-home-data/config.toml");
        let parsed = config::parse(&written);
        assert_eq!(parsed.problems, vec![], "{name}");
        assert_eq!(parsed.warnings, vec![], "{name}");
        assert_eq!(config::fingerprint(&parsed.config), golden, "{name}");
    }
}

// ---------------------------------------------------------------- the name

#[test]
fn r29_the_name_is_in_personal_toml_and_nowhere_else() {
    let canary = "Zinnia Canary";
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let answers = chosen();
        let log = finished(&machine, &answers);
        finished(&machine, &answers);
        let dump = machine.dump();
        let hits: Vec<&String> = dump
            .iter()
            .filter(|(_, bytes)| String::from_utf8_lossy(bytes).contains(canary))
            .map(|(key, _)| key)
            .collect();
        assert_eq!(hits, [PERSONAL], "{name}: the name is in {hits:?}");
        let personal = config::Personal::parse(&text(&dump, PERSONAL));
        assert_eq!(personal.problems, vec![], "{name}");
        assert_eq!(personal.personal.you.name, canary);
        // Not in anything setup said, saved or printed.
        let said = [log.snapshot().join("\n"), log.changes().join("\n")].join("\n");
        assert!(!said.contains(canary), "{name}: said in the log");
        // Nor in the way of a name in the names of things.
        assert!(!dump.keys().any(|key| key.contains(canary)), "{name}");
        // The progress file knows the other answers of the Look step.
        let progress = dump
            .iter()
            .find(|(key, _)| key.ends_with("progress.json"))
            .map(|(_, v)| String::from_utf8_lossy(v).to_string())
            .unwrap();
        assert!(progress.contains("plum-and-blush"), "{name}");
    }
}

// ---------------------------------------------------------------- source of truth

fn put(machine: &FakeMachine, path: &str, text: &str) {
    machine.put_file(Path::new(path), text.as_bytes());
}

fn file(machine: &FakeMachine, path: &str) -> String {
    String::from_utf8(machine.file(Path::new(path)).unwrap()).unwrap()
}

#[test]
fn r28_a_hand_edit_is_never_lost_and_a_changed_answer_changes_only_its_key() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let answers = chosen();
        finished(&machine, &answers);
        let original = file(&machine, CONFIG_PATH);
        // A comment, and an unrelated key set by hand.
        let edited =
            format!("# my own note\n{original}").replace("tick_seconds = 5", "tick_seconds = 9");
        assert_ne!(edited, original, "{name}");
        put(&machine, CONFIG_PATH, &edited);

        let log = finished(&machine, &answers);
        assert_eq!(file(&machine, CONFIG_PATH), edited, "{name}: same answers");
        assert_eq!(log.changes(), Vec::<String>::new(), "{name}");

        let mut changed = answers.clone();
        changed.runner.capacity = 12;
        let log = finished(&machine, &changed);
        let after = file(&machine, CONFIG_PATH);
        assert_eq!(
            after,
            edited.replace("capacity = 5", "capacity = 12"),
            "{name}: one answer"
        );
        assert!(
            log.changes()
                .iter()
                .any(|c| c.contains("runner.builtin.capacity") && c.contains("was 5")),
            "{name}: {:?}",
            log.changes()
        );
    }
}

#[test]
fn r28_a_hand_edit_of_the_key_that_an_answer_changes_is_shown_as_the_old_value() {
    let machine = FakeMachine::new(Place::linux());
    let answers = chosen();
    finished(&machine, &answers);
    put(
        &machine,
        CONFIG_PATH,
        &file(&machine, CONFIG_PATH).replace("capacity = 5", "capacity = 20"),
    );
    // Same answers: the hand edit stays.
    finished(&machine, &answers);
    assert!(file(&machine, CONFIG_PATH).contains("capacity = 20"));
    // A changed answer for that very key: it wins, and the log says what was there.
    let mut changed = answers.clone();
    changed.runner.capacity = 4;
    let log = finished(&machine, &changed);
    assert!(file(&machine, CONFIG_PATH).contains("capacity = 4"));
    assert!(
        log.changes().iter().any(|c| c.contains("was 20")),
        "{:?}",
        log.changes()
    );
}

#[test]
fn r28_personal_toml_keeps_what_the_person_set_in_settings() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let answers = chosen();
        finished(&machine, &answers);
        let original = file(&machine, PERSONAL_PATH);
        // In Settings the person turns on compact rows, and renames themself.
        let edited = original
            .replace("rows = \"roomy\"", "rows = \"compact\"")
            .replace("Zinnia Canary", "Sam");
        assert_ne!(edited, original, "{name}");
        put(&machine, PERSONAL_PATH, &edited);
        finished(&machine, &answers);
        assert_eq!(
            file(&machine, PERSONAL_PATH),
            edited,
            "{name}: same answers"
        );
        let mut changed = answers.clone();
        changed.look.light = "day".to_string();
        finished(&machine, &changed);
        assert_eq!(
            file(&machine, PERSONAL_PATH),
            edited.replace("light = \"lamplight\"", "light = \"day\""),
            "{name}: one answer"
        );
    }
}

// ---------------------------------------------------------------- doctor

fn doctor_checks(
    machine: &FakeMachine,
    answers: &Answers,
    fix: bool,
) -> (Vec<setup::model::Check>, Log) {
    let host = machine.host().placed(answers);
    let log = Log::default();
    let checks = doctor::doctor(&host, &tables(), fix, &log);
    (checks, log)
}

fn settings_check(checks: &[setup::model::Check]) -> &setup::model::Check {
    checks.iter().find(|c| c.id == "settings").unwrap()
}

#[test]
fn r28_a_name_answered_differently_is_written_and_one_left_out_is_not() {
    for (name, place) in places() {
        let machine = FakeMachine::new(place);
        let answers = chosen();
        finished(&machine, &answers);
        let original = file(&machine, PERSONAL_PATH);
        let mut other = answers.clone();
        other.look.name = "Aster Canary".to_string();
        finished(&machine, &other);
        let renamed = file(&machine, PERSONAL_PATH);
        assert_eq!(
            renamed,
            original.replace("Zinnia Canary", "Aster Canary"),
            "{name}"
        );
        // The window does not keep the name from run to run: none given changes none.
        other.look.name = String::new();
        finished(&machine, &other);
        assert_eq!(file(&machine, PERSONAL_PATH), renamed, "{name}: none given");
        // With no record of the last run (stopped before it was noted), the file is the last run.
        let record = machine.host().state_dir().join("applied.json");
        machine.put_file(&record, br#"{"schema":1,"instances":{}}"#);
        finished(&machine, &answers);
        assert_eq!(file(&machine, PERSONAL_PATH), original, "{name}: no record");
    }
}

#[test]
fn doctor_says_when_the_settings_name_a_key_that_is_not_stored() {
    let machine = FakeMachine::new(Place::linux());
    let answers = chosen();
    finished(&machine, &answers);
    let path = PERSONAL_PATH.replace("personal.toml", "config.toml");
    let config = file(&machine, &path)
        + "\n[[forge]]\nid = \"hub\"\nkind = \"github\"\ntoken = \"secret:forge.hub.token\"\n";
    put(&machine, &path, &config);
    let (checks, _) = doctor_checks(&machine, &answers, false);
    let missing = checks
        .iter()
        .find(|c| c.id == "credential-forge.hub.token")
        .unwrap();
    assert_eq!(missing.verdict, setup::model::Verdict::Fail);
}

#[test]
fn doctor_names_the_fingerprint_and_every_key_that_differs() {
    let machine = FakeMachine::new(Place::linux());
    let answers = chosen();
    finished(&machine, &answers);
    let (checks, _) = doctor_checks(&machine, &answers, false);
    let ok = settings_check(&checks);
    assert_eq!(ok.verdict, Verdict::Pass, "{}", ok.detail);
    let fingerprint = config::fingerprint(&config::parse(&file(&machine, CONFIG_PATH)).config);
    assert!(ok.detail.contains(&fingerprint), "{}", ok.detail);

    // A key changed by hand is named, and --fix leaves it alone.
    let original = file(&machine, CONFIG_PATH);
    put(
        &machine,
        CONFIG_PATH,
        &original.replace("tick_seconds = 5", "tick_seconds = 9"),
    );
    let (checks, _) = doctor_checks(&machine, &answers, true);
    let check = settings_check(&checks);
    assert_eq!(check.verdict, Verdict::Warn);
    assert!(
        check
            .detail
            .contains("Changed by hand: limits.tick_seconds"),
        "{}",
        check.detail
    );
    assert!(file(&machine, CONFIG_PATH).contains("tick_seconds = 9"));
}

#[test]
fn doctor_fix_applies_what_the_answers_changed_and_nothing_else() {
    let machine = FakeMachine::new(Place::macos());
    let answers = chosen();
    finished(&machine, &answers);
    // The answers changed in the saved progress but setup has not run on them.
    let host = machine.host().placed(&answers);
    let mut state = State::load(&host).unwrap().unwrap();
    state.answers.runner.capacity = 3;
    state.save(&host).unwrap();
    let original = file(&machine, CONFIG_PATH);
    let edited = format!("# mine\n{original}");
    put(&machine, CONFIG_PATH, &edited);

    let (checks, _) = doctor_checks(&machine, &answers, false);
    let check = settings_check(&checks);
    assert_eq!(check.verdict, Verdict::Warn);
    assert!(
        check
            .detail
            .contains("Not yet applied: runner.builtin.capacity"),
        "{}",
        check.detail
    );
    assert_eq!(file(&machine, CONFIG_PATH), edited, "no --fix, no change");

    let (checks, log) = doctor_checks(&machine, &answers, true);
    assert_eq!(
        settings_check(&checks).verdict,
        Verdict::Pass,
        "{}",
        settings_check(&checks).detail
    );
    assert_eq!(
        file(&machine, CONFIG_PATH),
        edited.replace("capacity = 5", "capacity = 3")
    );
    assert!(!log.changes().is_empty());
}

#[test]
fn doctor_fix_writes_a_missing_settings_file_and_puts_back_the_path_entry() {
    let machine = FakeMachine::new(Place::linux());
    let answers = chosen();
    finished(&machine, &answers);
    let expected = machine.dump();
    let host = machine.host().placed(&answers);
    host.machine().remove_file(Path::new(CONFIG_PATH)).unwrap();
    host.path_remove(&host.install_dir).unwrap();
    assert!(!host.path_contains(&host.install_dir).unwrap());

    let (checks, _) = doctor_checks(&machine, &answers, false);
    assert_eq!(settings_check(&checks).verdict, Verdict::Fail);
    assert!(
        checks
            .iter()
            .any(|c| c.id == "manifest" && c.verdict == Verdict::Fail)
    );

    let (checks, _) = doctor_checks(&machine, &answers, true);
    assert_eq!(settings_check(&checks).verdict, Verdict::Pass);
    assert!(host.path_contains(&host.install_dir).unwrap());
    same(&machine.dump(), &expected, "after doctor --fix");
}

#[test]
fn doctor_does_not_overwrite_a_settings_file_that_cannot_be_read() {
    let machine = FakeMachine::new(Place::linux());
    let answers = chosen();
    finished(&machine, &answers);
    put(&machine, CONFIG_PATH, "limits = 5\n[[[ not toml");
    let (checks, _) = doctor_checks(&machine, &answers, true);
    assert_eq!(settings_check(&checks).verdict, Verdict::Fail);
    assert_eq!(file(&machine, CONFIG_PATH), "limits = 5\n[[[ not toml");
    // Setup says the same, in words, and leaves the file alone.
    let (_, result) = run(&machine, &answers);
    assert!(
        result.is_err() || result == Ok(Err(StepId::Instance)),
        "{result:?}"
    );
    assert_eq!(file(&machine, CONFIG_PATH), "limits = 5\n[[[ not toml");
}
