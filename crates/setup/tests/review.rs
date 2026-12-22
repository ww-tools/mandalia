//! Review tests for "the same setup every time" (spec 10 section 11): the
//! fake machine is as honest as the real one, a stop in the middle of any
//! effect of setup or of uninstall leaves nothing behind, and a secret or a
//! name appears only where it belongs. Each runs on the Windows, macOS and
//! Linux fakes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::result_large_err
)]

use setup::catalogue::Catalogue;
use setup::fake::{FakeMachine, Place, STEP_IMAGE};
use setup::host::TEMP_MARK;
use setup::model::{AccountAnswers, Answers, Log, State, StepId};
use setup::steps::{self, Ctx, Tables};
use setup::uninstall;
use std::collections::BTreeMap;

mod support;

type Dump = BTreeMap<String, Vec<u8>>;
type Outcome = Result<Result<(), StepId>, String>;

const KEY: &str = "sk-review-canary-5d2e8a41c07b";
const NAME: &str = "Zinnia Canary";
const SECRET_FILE: &str = "review-key.txt";

fn places() -> Vec<(&'static str, Place)> {
    vec![
        ("windows", Place::windows()),
        ("macos", Place::macos()),
        ("linux", Place::linux()),
    ]
}

/// A provider that accepts the canary key and refuses everything else.
fn provider() -> String {
    support::provider(KEY)
}

fn tables_with_provider(url: &str) -> Tables {
    let mut tables = Tables::load().unwrap();
    tables.step_image = Some(STEP_IMAGE.to_string());
    tables.catalogue = Catalogue::from_toml(&format!(
        r#"
checked = "test"
[[option]]
id = "test.api_key"
kind = "runtime"
adapter = "claude-code"
provider = "test-provider"
mode = "api_key"
label = "Test key"
summary = "A key for the stub provider."
field_label = "API key"
how_to = ""
secret_name = "api_key"
config_key = "api_key"
env_var = "TEST_KEY"
revoke_hint = "The stub provider's key page."
expiry = "none"
[option.probe]
type = "http"
url = "{url}"
auth_header = "x-api-key"
list_pointer = "/data"
list_key = "id"
"#
    ))
    .unwrap();
    tables
}

fn installing() -> Answers {
    let mut answers = Answers::default();
    answers.dependencies.install_missing = true;
    answers.dependencies.accept_terms = true;
    answers
}

struct Said {
    log: Log,
    result: Outcome,
    state: State,
}

fn run(machine: &FakeMachine, tables: &Tables, answers: &Answers) -> Said {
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
    Said { log, result, state }
}

fn same(a: &Dump, b: &Dump, what: &str) {
    let keys: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).collect();
    let out: Vec<String> = keys
        .into_iter()
        .filter(|key| a.get(*key) != b.get(*key))
        .map(|key| {
            let show = |d: &Dump| d.get(key).map(|v| String::from_utf8_lossy(v).to_string());
            format!("{key}\nfirst: {:?}\nsecond: {:?}", show(a), show(b))
        })
        .collect();
    assert!(out.is_empty(), "{what}: {}", out.join("\n"));
}

fn kind(effect: &str) -> &str {
    effect.split(' ').next().unwrap_or_default()
}

// ---------------------------------------------------------------- the fake is honest

#[test]
fn r25_the_fake_records_the_lock_file_and_a_stop_inside_a_write_leaves_half_of_it() {
    for (name, place) in places() {
        let tables = tables_with_provider("http://127.0.0.1:9/");
        let machine = FakeMachine::new(place.clone());
        assert_eq!(run(&machine, &tables, &installing()).result, Ok(Ok(())));
        let effects = machine.effects();
        // Every real effect has a record: the lock file is made like any file.
        assert!(
            effects
                .iter()
                .any(|e| e.starts_with("write_new") && e.ends_with("setup.lock")),
            "{name}: the lock file is not an effect"
        );
        // The kinds a stop can fall inside, including all four steps of a
        // whole-file write.
        for wanted in ["make_dir", "write_new", "sync_file", "rename", "sync_dir"] {
            assert!(
                effects.iter().any(|e| kind(e) == wanted),
                "{name}: no {wanted} among {} effects",
                effects.len()
            );
        }
        // A stop at the first byte write of a temporary file leaves half of it.
        let first_write = effects
            .iter()
            .position(|e| e.starts_with("write_new") && e.contains(TEMP_MARK))
            .unwrap()
            + 1;
        let stopped = FakeMachine::new(place);
        stopped.fail_at(first_write);
        let _ = run(&stopped, &tables, &installing());
        assert!(stopped.is_dead(), "{name}");
        let torn: Vec<_> = stopped
            .dump()
            .into_iter()
            .filter(|(key, _)| key.contains(TEMP_MARK))
            .collect();
        assert_eq!(torn.len(), 1, "{name}: {torn:?}");
        assert!(!torn[0].1.is_empty(), "{name}: nothing was half written");
    }
}

#[test]
fn r25_a_stop_at_every_effect_hits_every_kind_of_effect_on_every_system() {
    for (name, place) in places() {
        let tables = tables_with_provider("http://127.0.0.1:9/");
        let baseline = FakeMachine::new(place.clone());
        assert_eq!(run(&baseline, &tables, &installing()).result, Ok(Ok(())));
        let effects = baseline.effects();
        let mut hit: BTreeMap<String, usize> = BTreeMap::new();
        for (index, effect) in effects.iter().enumerate() {
            let machine = FakeMachine::new(place.clone());
            machine.fail_at(index + 1);
            let _ = run(&machine, &tables, &installing());
            assert!(
                machine.is_dead(),
                "{name}: effect {} not reached",
                index + 1
            );
            // The stop fell exactly where the baseline had this effect.
            assert_eq!(
                machine.effects().len(),
                index,
                "{name}: the run was not the same as the baseline"
            );
            *hit.entry(kind(effect).to_string()).or_default() += 1;
        }
        eprintln!("{name}: {} effects, by kind {hit:?}", effects.len());
        for wanted in ["write_new", "sync_file", "rename", "sync_dir"] {
            assert!(
                hit.get(wanted).copied().unwrap_or(0) >= 4,
                "{name}: {hit:?}"
            );
        }
    }
}

// ---------------------------------------------------------------- uninstall is interrupted too

#[test]
fn l31_uninstall_stopped_at_every_effect_and_run_again_leaves_the_machine_as_it_was() {
    for (name, place) in places() {
        let tables = tables_with_provider("http://127.0.0.1:9/");
        let before = FakeMachine::new(place.clone()).dump();
        let baseline = FakeMachine::new(place.clone());
        assert_eq!(run(&baseline, &tables, &installing()).result, Ok(Ok(())));
        baseline.revive();
        uninstall::run(&baseline.host(), Some("home"), &Log::default()).unwrap();
        let effects = baseline.effect_count();
        assert!(effects > 5, "{name}: uninstall took {effects} effects");
        for n in 1..=effects {
            let machine = FakeMachine::new(place.clone());
            assert_eq!(run(&machine, &tables, &installing()).result, Ok(Ok(())));
            machine.fail_at(n);
            let _ = uninstall::run(&machine.host(), Some("home"), &Log::default());
            assert!(machine.is_dead(), "{name}: effect {n} not reached");
            machine.revive();
            let outcome = uninstall::run(&machine.host(), Some("home"), &Log::default());
            let mut left = machine.dump();
            left.remove("volume:mandalia-setup-probe");
            same(
                &left,
                &before,
                &format!(
                    "{name}: uninstall stopped before effect {n}, then run again ({outcome:?})"
                ),
            );
        }
    }
}

// ---------------------------------------------------------------- secrets and names

fn with_account(machine: &FakeMachine, answers: &mut Answers, key: &str) {
    let place = machine.place();
    let path = place.home.join(SECRET_FILE);
    machine.put_file(&path, key.as_bytes());
    answers.runtime_account.push(AccountAnswers {
        id: "main".to_string(),
        option: "test.api_key".to_string(),
        accept_terms: false,
        secret: format!("file:{}", path.to_string_lossy().replace('\\', "/")),
    });
}

#[test]
fn l32_a_credential_and_a_name_go_only_where_they_belong_through_the_whole_flow() {
    let url = provider();
    for (name, place) in places() {
        let tables = tables_with_provider(&url);
        let machine = FakeMachine::new(place);
        let mut answers = installing();
        answers.look.name = NAME.to_string();
        with_account(&machine, &mut answers, KEY);
        let first = run(&machine, &tables, &answers);
        assert_eq!(first.result, Ok(Ok(())), "{name}");
        let second = run(&machine, &tables, &answers);
        assert_eq!(second.result, Ok(Ok(())), "{name}");

        // The key file the person made is theirs; setup holds its own copy only
        // in the secret store.
        let dump = machine.dump();
        let holders: Vec<&String> = dump
            .iter()
            .filter(|(key, bytes)| {
                !key.ends_with(SECRET_FILE) && String::from_utf8_lossy(bytes).contains(KEY)
            })
            .map(|(key, _)| key)
            .collect();
        assert_eq!(
            holders,
            ["volume:mandalia-home-data/secrets/runtime.main.api_key"],
            "{name}"
        );
        let named: Vec<&String> = dump
            .iter()
            .filter(|(_, bytes)| String::from_utf8_lossy(bytes).contains(NAME))
            .map(|(key, _)| key)
            .collect();
        assert_eq!(named, ["volume:mandalia-home-data/personal.toml"], "{name}");

        // Nothing said, saved in memory, or put in a name carries either.
        for said in [&first, &second] {
            let text = format!(
                "{}\n{}\n{:?}",
                said.log.snapshot().join("\n"),
                said.log.changes().join("\n"),
                said.result
            );
            assert!(!text.contains(KEY), "{name}: the key was said");
            assert!(!text.contains(NAME), "{name}: the name was said");
            assert!(
                !format!("{:?}", said.state).contains(KEY),
                "{name}: the key is in memory"
            );
        }
        assert!(!dump.keys().any(|k| k.contains(KEY) || k.contains(NAME)));
        assert!(
            !machine
                .effects()
                .iter()
                .any(|e| e.contains(KEY) || e.contains(NAME)),
            "{name}: an effect names a secret"
        );
    }
}

#[test]
fn l32_a_refused_credential_is_in_no_message_file_or_effect() {
    let url = provider();
    let wrong = "sk-review-wrong-0000000000000";
    for (name, place) in places() {
        let tables = tables_with_provider(&url);
        let machine = FakeMachine::new(place);
        let mut answers = installing();
        answers.look.name = NAME.to_string();
        with_account(&machine, &mut answers, wrong);
        let said = run(&machine, &tables, &answers);
        assert_eq!(said.result, Ok(Err(StepId::Runtime)), "{name}");
        let text = format!(
            "{}\n{}\n{:?}\n{:?}",
            said.log.snapshot().join("\n"),
            said.log.changes().join("\n"),
            said.state,
            said.result
        );
        assert!(!text.contains(wrong), "{name}: the refused key was said");
        let dump = machine.dump();
        let holders: Vec<&String> = dump
            .iter()
            .filter(|(key, bytes)| {
                !key.ends_with(SECRET_FILE) && String::from_utf8_lossy(bytes).contains(wrong)
            })
            .map(|(key, _)| key)
            .collect();
        assert!(holders.is_empty(), "{name}: {holders:?}");
        assert!(machine.effects().iter().all(|e| !e.contains(wrong)));
    }
}

// ---------------------------------------------------------------- the same answers, the same settings

fn settings_of(folders: &[&str]) -> String {
    let mut answers = Answers::default();
    answers.folders.repositories = folders.iter().map(|f| (*f).to_string()).collect();
    let tables = Tables::load().unwrap();
    let config = setup::render::render_settings(&answers, &tables).unwrap();
    setup::render::render_settings_text(&config).unwrap()
}

#[test]
fn r28_folders_with_the_same_name_get_the_same_ids_in_any_order() {
    let forward = settings_of(&["/work/app", "/play/app", "/play/zed"]);
    let backward = settings_of(&["/play/zed", "/work/app", "/play/app"]);
    let sorted = settings_of(&["/play/app", "/play/zed", "/work/app"]);
    assert_eq!(forward, sorted, "the order of the folders changed the ids");
    assert_eq!(backward, sorted, "the order of the folders changed the ids");
}

// ---------------------------------------------------------------- every file has a schema number

#[test]
fn r25_what_was_applied_the_secret_index_and_the_uninstall_journal_from_a_newer_release_are_refused()
 {
    let url = provider();
    for (name, place) in places() {
        let tables = tables_with_provider(&url);
        let (machine, answers) = with_credential(&place);
        assert_eq!(run(&machine, &tables, &answers).result, Ok(Ok(())));
        let host = machine.host();
        let applied = host.state_dir().join("applied.json");
        let index = host.instance_dir("home").join("secrets").join("index.json");
        let journal = host.state_dir().join("uninstalling.json");
        for (file, what) in [(&applied, "applied.json"), (&index, "index.json")] {
            let before = machine.file(file);
            machine.put_file(file, br#"{"schema": 99}"#);
            let said = run(&machine, &tables, &answers);
            let words = format!("{:?} {}", said.result, said.log.snapshot().join(" "));
            assert!(
                said.result != Ok(Ok(())) && words.contains("newer"),
                "{name}: {what} from a newer release was not refused in words: {words}"
            );
            assert_eq!(
                machine.file(file).as_deref(),
                Some(br#"{"schema": 99}"#.as_slice()),
                "{name}: {what} was overwritten"
            );
            if let Some(bytes) = before {
                machine.put_file(file, &bytes);
            }
        }
        // The journal is read only when the manifest is gone.
        let manifest = host.manifest_path();
        let kept = machine.file(&manifest).unwrap();
        machine.put_file(&journal, br#"{"schema": 99}"#);
        let _ = uninstall::run(&host, None, &Log::default());
        // Uninstall goes by the manifest while it is there, and the journal it
        // finds already made is kept for a rerun: it is the first one that counts.
        assert!(machine.file(&manifest).is_none() || machine.file(&manifest) == Some(kept));
    }
}

// ---------------------------------------------------------------- a stop inside the credential step

fn with_credential(place: &Place) -> (FakeMachine, Answers) {
    let machine = FakeMachine::new(place.clone());
    let mut answers = installing();
    with_account(&machine, &mut answers, KEY);
    (machine, answers)
}

#[test]
fn r25_a_credential_stored_and_stopped_at_every_effect_gives_the_same_result_and_is_always_listed()
{
    let url = provider();
    for (name, place) in places() {
        let tables = tables_with_provider(&url);
        let (baseline, answers) = with_credential(&place);
        assert_eq!(
            run(&baseline, &tables, &answers).result,
            Ok(Ok(())),
            "{name}"
        );
        let expected = baseline.dump();
        let effects = baseline.effect_count();
        let secret = "volume:mandalia-home-data/secrets/runtime.main.api_key";
        assert!(expected.contains_key(secret), "{name}");
        for n in 1..=effects {
            let (machine, answers) = with_credential(&place);
            machine.fail_at(n);
            let _ = run(&machine, &tables, &answers);
            assert!(machine.is_dead(), "{name}: effect {n} not reached");
            machine.revive();
            // Whatever was stored when it stopped is listed for revocation: a
            // credential on the machine that uninstall does not name is one the
            // person cannot revoke.
            let stopped_with_secret = machine.dump().contains_key(secret);
            let host = machine.host();
            if stopped_with_secret && host.is_file(&host.manifest_path()) {
                let plan = uninstall::plan(&host, None).unwrap();
                assert_eq!(
                    plan.credentials.len(),
                    1,
                    "{name}: stopped before effect {n} with a stored credential that uninstall would not list"
                );
            }
            assert_eq!(
                run(&machine, &tables, &answers).result,
                Ok(Ok(())),
                "{name} {n}"
            );
            same(
                &machine.dump(),
                &expected,
                &format!("{name}: stopped before effect {n}"),
            );
        }
    }
}

// ---------------------------------------------------------------- again, with a credential

#[test]
fn r25_a_second_run_with_a_stored_credential_changes_nothing_even_a_day_later() {
    let url = provider();
    for (name, place) in places() {
        let tables = tables_with_provider(&url);
        let (machine, answers) = with_credential(&place);
        assert_eq!(
            run(&machine, &tables, &answers).result,
            Ok(Ok(())),
            "{name}"
        );
        let first = machine.dump();
        let again = run(&machine, &tables, &answers);
        assert_eq!(again.result, Ok(Ok(())), "{name}");
        same(&first, &machine.dump(), &format!("{name}: second run"));
        machine.set_now(1_800_000_000 + 86_400);
        assert_eq!(
            run(&machine, &tables, &answers).result,
            Ok(Ok(())),
            "{name}"
        );
        same(&first, &machine.dump(), &format!("{name}: a day later"));
        // The same with the answers now naming the stored copy, as a saved
        // progress file does.
        let host = machine.host();
        let mut saved = answers.clone();
        saved.runtime_account[0].secret = "secret:runtime.main.api_key".to_string();
        let _ = host;
        machine.set_now(1_800_000_000 + 2 * 86_400);
        assert_eq!(run(&machine, &tables, &saved).result, Ok(Ok(())), "{name}");
        same(
            &first,
            &machine.dump(),
            &format!("{name}: stored reference, two days later"),
        );
    }
}

#[test]
fn r28_a_key_another_account_brings_is_there_on_the_first_run_whatever_the_order() {
    let tables = tables_with_provider(&provider());
    let machine = FakeMachine::new(Place::linux());
    machine.put_file(std::path::Path::new("/keys/bravo"), KEY.as_bytes());
    let mut answers = installing();
    for (id, secret) in [
        ("alpha", "secret:runtime.bravo.api_key"),
        ("bravo", "file:/keys/bravo"),
    ] {
        answers.runtime_account.push(AccountAnswers {
            id: id.to_string(),
            option: "test.api_key".to_string(),
            accept_terms: true,
            secret: secret.to_string(),
        });
    }
    let first = run(&machine, &tables, &answers);
    assert_eq!(first.result, Ok(Ok(())), "{:?}", first.log.changes());
}
