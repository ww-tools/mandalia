//! Property tests of the step logic (`10-installer.md` section 9, "Step
//! logic", with 11.1 and 11.4): generated machines and generated answers, on
//! the recording fake. Nothing here touches the real machine; the only socket
//! is a stand-in provider on the loopback address.
//!
//! `PROPTEST_CASES` scales the number of cases: 256, proptest's own default,
//! is one time the counts written here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::result_large_err
)]

use proptest::prelude::*;
use proptest::sample::Index;
use setup::catalogue::Probe;
use setup::fake::{EngineSeed, FakeMachine, Place, STEP_IMAGE};
use setup::host::{System, sha256_hex};
use setup::model::{AccountAnswers, Answers, Log, OptionKind, State, StepId, StepStatus, Verdict};
use setup::steps::{self, Ctx, Tables};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

mod support;

const GOOD: &str = "sk-canary-good-5b1d9e7a2c4f";
const WRONG: &str = "sk-canary-wrong-0a8c6e4f2b19";
const PASTED: &str = "sk-canary-pasted-7d3f1b9e5a20";
/// The name a person gives to be greeted by (A28): it is in personal.toml only.
const NAME: &str = "Wren-canary-41c7";
/// No run comes near this many effects; one that does is going round.
const MOST_EFFECTS: usize = 400;

type Dump = BTreeMap<String, Vec<u8>>;

// ---------------------------------------------------------------- machines

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    Ready,
    Stopped,
    Missing,
    TooOld,
    StoppedTooOld,
}

/// A machine, said as what differs from a healthy one. Everything shrinks
/// toward the healthy Linux machine.
#[derive(Clone, Debug)]
struct World {
    system: System,
    engine: Engine,
    no_package_manager: bool,
    vendor_download: bool,
    wrong_signer: bool,
    installs_too_old: bool,
    feature_off: bool,
    feature_needs_restart: bool,
    declines: bool,
    offline: bool,
    port_taken: bool,
    small_disk: bool,
    little_memory: bool,
    disk_fills_after: Option<usize>,
    app_folder_occupied: bool,
    projects_folder_is_a_file: bool,
    other_program_of_the_name: bool,
    other_person: bool,
    engine_will_not_start: bool,
}

fn rarely() -> impl Strategy<Value = bool> {
    prop::bool::weighted(0.03)
}

fn worlds() -> impl Strategy<Value = World> {
    // The combination that needs a restart is too rare to be left to chance.
    let restart = prop::bool::weighted(0.12);
    let broken = rarely();
    let machine = (
        prop_oneof![
            Just(System::Linux),
            Just(System::Windows),
            Just(System::Macos)
        ],
        prop_oneof![
            8 => Just(Engine::Ready),
            1 => Just(Engine::Stopped),
            2 => Just(Engine::Missing),
            1 => Just(Engine::TooOld),
            1 => Just(Engine::StoppedTooOld),
        ],
    );
    let engine = (
        prop::bool::weighted(0.3),
        prop::bool::weighted(0.3),
        rarely(),
        rarely(),
        prop::bool::weighted(0.3),
        any::<bool>(),
        rarely(),
    );
    let trouble = (
        rarely(),
        rarely(),
        rarely(),
        rarely(),
        prop::option::weighted(0.1, 0usize..90),
        rarely(),
        rarely(),
        rarely(),
        any::<bool>(),
    );
    let base = (machine, engine, trouble).prop_map(|((system, engine), e, t)| World {
        system,
        engine,
        no_package_manager: e.0,
        vendor_download: e.1,
        wrong_signer: e.2,
        installs_too_old: e.3,
        feature_off: e.4,
        feature_needs_restart: e.5,
        declines: e.6,
        offline: t.0,
        port_taken: t.1,
        small_disk: t.2,
        little_memory: t.3,
        disk_fills_after: t.4,
        app_folder_occupied: t.5,
        projects_folder_is_a_file: t.6,
        other_program_of_the_name: t.7,
        other_person: t.8,
        engine_will_not_start: false,
    });
    (base, restart, broken).prop_map(|(mut world, restart, broken)| {
        if restart {
            world.system = System::Windows;
            world.engine = Engine::Missing;
            world.feature_off = true;
            world.feature_needs_restart = true;
        }
        world.engine_will_not_start = broken;
        world
    })
}

impl World {
    fn healthy() -> World {
        World {
            system: System::Linux,
            engine: Engine::Ready,
            no_package_manager: false,
            vendor_download: false,
            wrong_signer: false,
            installs_too_old: false,
            feature_off: false,
            feature_needs_restart: false,
            declines: false,
            offline: false,
            port_taken: false,
            small_disk: false,
            little_memory: false,
            disk_fills_after: None,
            app_folder_occupied: false,
            projects_folder_is_a_file: false,
            other_program_of_the_name: false,
            other_person: false,
            engine_will_not_start: false,
        }
    }

    fn machine(&self) -> FakeMachine {
        let mut place = Place::new(self.system);
        let version = |old: bool| if old { "20.10.0" } else { "29.10.2" }.to_string();
        place.engine = match self.engine {
            Engine::Ready => EngineSeed::Running {
                version: version(false),
            },
            Engine::TooOld => EngineSeed::Running {
                version: version(true),
            },
            Engine::Stopped => EngineSeed::Stopped {
                version: version(false),
            },
            Engine::StoppedTooOld => EngineSeed::Stopped {
                version: version(true),
            },
            Engine::Missing => EngineSeed::Absent,
        };
        place.installable_engine = version(self.installs_too_old);
        place.package_manager = !self.no_package_manager;
        place.os_feature = !self.feature_off;
        place.feature_needs_restart = self.feature_needs_restart;
        place.decline_elevation = self.declines;
        place.engine_will_not_start = self.engine_will_not_start;
        place.online = !self.offline;
        if self.wrong_signer {
            place.installer_signer = "CN=Somebody Else".to_string();
        }
        if self.port_taken {
            place.ports_taken = vec![7700];
        }
        if self.small_disk {
            place.free_disk_mb = 500;
        }
        if self.little_memory {
            place.memory_mb = 1000;
        }
        place.disk_room = self.disk_fills_after;
        if self.other_person {
            place.locale = "nl_NL".to_string();
            place.time_zone = "Asia/Tokyo".to_string();
            place.now = 1_900_000_000;
        }
        for folder in ["/work/apple", "/work/banana"] {
            place.existing_folders.push(PathBuf::from(folder));
        }
        if self.other_program_of_the_name {
            place.existing_folders.push(PathBuf::from("/other/bin"));
            place.path_dirs = vec![PathBuf::from("/other/bin")];
        }
        let machine = FakeMachine::new(place);
        let host = machine.host();
        if self.other_program_of_the_name {
            machine.put_file(&PathBuf::from("/other/bin/mandalia"), b"another");
        }
        if self.app_folder_occupied {
            let theirs = host.default_install.join("theirs.txt");
            machine.put_file(&theirs, b"theirs");
        }
        if self.projects_folder_is_a_file {
            machine.put_file(&host.default_projects, b"a file");
        }
        machine.put_file(&PathBuf::from("/tmp/keys/good"), GOOD.as_bytes());
        machine.put_file(&PathBuf::from("/tmp/keys/wrong"), WRONG.as_bytes());
        machine
    }

    /// The tables of the release, with the provider's address pointed at the
    /// stand-in, and an image to prove the engine with.
    fn tables(&self) -> Tables {
        static STUB: OnceLock<String> = OnceLock::new();
        let stub = STUB.get_or_init(|| support::provider(GOOD));
        let mut tables = Tables::load().unwrap();
        tables.step_image = Some(STEP_IMAGE.to_string());
        for option in &mut tables.catalogue.option {
            if let Probe::Http { url, .. } = &mut option.probe {
                // Nothing listens on port 9.
                *url = if self.offline {
                    "http://127.0.0.1:9/none".to_string()
                } else {
                    stub.clone()
                };
            }
        }
        if self.vendor_download {
            for row in &mut tables.deps.engine {
                row.installer_url = "https://example.test/installer".to_string();
                row.installer_file = "installer".to_string();
                row.installer_sha256 = sha256_hex(&Place::new(self.system).installer);
                row.installer_signer = "CN=Docker Inc".to_string();
            }
        }
        tables
    }
}

// ---------------------------------------------------------------- answers

#[derive(Clone, Copy, Debug)]
enum Key {
    Good,
    Wrong,
    UnsetVariable,
    MissingFile,
    Pasted,
    Missing,
    /// The name of a stored credential that setup did not put there.
    InStore,
}

#[derive(Clone, Debug)]
struct Account {
    id: &'static str,
    /// Which catalogue row of the kind; past the end is a row there is not.
    row: Index,
    unknown_row: bool,
    key: Key,
    accepts_terms: bool,
}

fn accounts(most: usize) -> impl Strategy<Value = Vec<Account>> {
    let account = (
        prop_oneof![
            30 => Just("main"),
            15 => Just("other"),
            1 => Just("scripted"),
            1 => Just(""),
        ],
        any::<Index>(),
        rarely(),
        prop_oneof![
            25 => Just(Key::Good),
            4 => Just(Key::Wrong),
            1 => Just(Key::UnsetVariable),
            1 => Just(Key::MissingFile),
            1 => Just(Key::Pasted),
            1 => Just(Key::Missing),
            1 => Just(Key::InStore),
        ],
        prop::bool::weighted(0.95),
    )
        .prop_map(|(id, row, unknown_row, key, accepts_terms)| Account {
            id,
            row,
            unknown_row,
            key,
            accepts_terms,
        });
    prop::collection::vec(account, 0..=most)
}

fn answers() -> impl Strategy<Value = Answers> {
    let basics = (
        prop_oneof![60 => Just("home"), 30 => Just("work"), 1 => Just("Not A Name")],
        prop_oneof![
            90 => Just("127.0.0.1:7700"),
            18 => Just("127.0.0.1:7811"),
            1 => Just("0.0.0.0:7700"),
            1 => Just(""),
        ],
        prop::bool::weighted(0.85),
        prop::bool::weighted(0.9),
        prop_oneof![60 => Just(8u8), 12 => Just(2u8), 1 => Just(0u8)],
        rarely(),
        rarely(),
    );
    let folders = (
        prop_oneof![30 => Just(""), 8 => Just("/opt/apps"), 1 => Just("apps")],
        prop_oneof![30 => Just(""), 8 => Just("/work/new"), 1 => Just("/work/apple")],
        prop::sample::subsequence(vec!["/work/apple", "/work/banana"], 0..=2),
        // One more project than there should be: missing, relative or twice.
        prop::option::weighted(
            0.1,
            prop_oneof![
                Just("/work/missing"),
                Just("work/relative"),
                Just("/work/apple")
            ],
        ),
    );
    let rest = (
        prop_oneof![
            10 => Just(""),
            5 => Just(NAME),
        ],
        prop_oneof![
            20 => Just(""),
            5 => Just("https://example.test/me/app.git"),
            1 => Just("https://me:sk-canary-pasted-7d3f1b9e5a20@example.test/me/app.git"),
        ],
        prop_oneof![5 => Just("pink-and-cream"), 1 => Just("linen-and-ink")],
        any::<bool>(),
        prop_oneof![5 => Just(4u8), 1 => Just(2u8)],
    );
    (basics, folders, accounts(2), accounts(1), rest).prop_map(|(b, f, runtimes, forges, r)| {
        let mut answers = Answers::default();
        answers.instance.name = b.0.to_string();
        answers.instance.listen = b.1.to_string();
        answers.dependencies.install_missing = b.2;
        answers.dependencies.accept_terms = b.3;
        answers.runner.capacity = b.4;
        if b.5 {
            answers.profiles.small = Some("a-small-model".to_string());
        }
        answers.look.name = if b.6 { "x".repeat(41) } else { r.0.to_string() };
        answers.project.url = r.1.to_string();
        answers.look.colours = r.2.to_string();
        answers.instance.start_at_login = r.3;
        answers.instance.parallel_steps = r.4;
        answers.folders.install = f.0.to_string();
        answers.folders.projects = f.1.to_string();
        answers.folders.repositories = f.2.into_iter().chain(f.3).map(str::to_string).collect();
        answers.runtime_account = built(&runtimes, OptionKind::Runtime);
        answers.forge = built(&forges, OptionKind::Forge);
        answers
    })
}

fn built(list: &[Account], kind: OptionKind) -> Vec<AccountAnswers> {
    let catalogue = Tables::load().unwrap().catalogue;
    let rows: Vec<&str> = catalogue
        .option
        .iter()
        .filter(|option| option.kind == kind)
        .map(|option| option.id.as_str())
        .collect();
    list.iter()
        .map(|account| AccountAnswers {
            id: account.id.to_string(),
            option: if account.unknown_row {
                "nothing.like-this".to_string()
            } else {
                account.row.get(&rows).to_string()
            },
            accept_terms: account.accepts_terms,
            secret: match account.key {
                Key::Good => "file:/tmp/keys/good",
                Key::Wrong => "file:/tmp/keys/wrong",
                Key::UnsetVariable => "env:MANDALIA_TEST_NEVER_SET",
                Key::MissingFile => "file:/tmp/keys/none",
                Key::Pasted => PASTED,
                Key::Missing => "",
                Key::InStore => "secret:kept.by-hand",
            }
            .to_string(),
        })
        .collect()
}

// ---------------------------------------------------------------- running

/// What one run came to, with everything it said.
struct Ran {
    result: Result<Result<(), StepId>, String>,
    state: State,
    log: Log,
}

/// What `mandalia setup --answers` does: take from the saved progress what the
/// command takes, then run every step with the lock held.
fn run(world: &World, machine: &FakeMachine, answers: &Answers) -> Ran {
    let tables = world.tables();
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
    Ran { result, state, log }
}

/// Runs setup, and does what it asks when what it asks is a restart.
fn drive(world: &World, machine: &FakeMachine, answers: &Answers) -> Result<Ran, TestCaseError> {
    for _ in 0..4 {
        let ran = run(world, machine, answers);
        let stopped = !matches!(ran.result, Ok(Ok(())));
        let asked = machine.resume_command().is_some() || machine.place().restart_pending;
        if machine.is_dead() || !(stopped && asked) {
            return Ok(ran);
        }
        machine.sign_in_again();
    }
    Err(TestCaseError::fail(
        "setup asked for one restart after another",
    ))
}

/// A sentence that says what to do: it ends, and it is not a program's own
/// way of printing a value.
fn plain(text: &str) -> bool {
    text.ends_with('.')
        && !text.contains("Err(")
        && !text.contains("Some(")
        && !text.contains(" { ")
}

/// Setup finished, or stopped at a named step and said what to do; and what it
/// says is true of the machine.
fn ended_well(world: &World, machine: &FakeMachine, ran: &Ran) -> Result<(), TestCaseError> {
    let dump = machine.dump();
    let resumes = machine.resume_command().is_some();
    let finished = matches!(ran.result, Ok(Ok(())));
    // A restart the machine still owes always brings setup back afterwards.
    if !machine.is_dead() && machine.place().restart_pending {
        prop_assert!(resumes, "a restart is owed and nothing starts after it");
    }
    for name in dump.keys() {
        // A finished run leaves nothing it was in the middle of. (Another
        // instance's folder is not looked at by a run for this one.)
        let instance = &ran.state.answers.instance.name;
        let other_instance =
            name.contains("-data/") && !name.contains(&format!("-{instance}-data/"));
        prop_assert!(
            !finished || other_instance || !setup::host::is_leftover(name),
            "left behind: {}",
            name
        );
        prop_assert!(!name.starts_with("engine:container/"), "{}", name);
        prop_assert!(
            !finished || !name.contains("probe"),
            "left behind: {}",
            name
        );
        prop_assert!(
            !finished || !name.contains("/tmp/mandalia-setup"),
            "left behind: {}",
            name
        );
        if let Some((_, file)) = name.split_once("-data/secrets/")
            && name.starts_with("volume:")
            && file != "index.json"
            && !setup::host::is_leftover(file)
        {
            let path = format!("owner-only:/volume/{}", &name["volume:".len()..]);
            prop_assert!(dump.contains_key(&path), "open to others: {}", name);
        }
    }
    match &ran.result {
        Ok(Ok(())) => {
            prop_assert!(!resumes, "finished, and still starts at the next sign-in");
            // What is saved says what was found, unless the disk is full.
            if world.disk_fills_after.is_none() {
                let saved = State::load(&machine.host().placed(&ran.state.answers));
                let saved = saved.map_err(TestCaseError::fail)?;
                for record in saved.iter().flat_map(|state| &state.steps) {
                    prop_assert_eq!(record.status, StepStatus::Done, "saved {:?}", record.id);
                }
                prop_assert!(saved.is_some());
            }
            for record in &ran.state.steps {
                prop_assert_eq!(record.status, StepStatus::Done, "{:?}", record.id);
            }
        }
        Ok(Err(step)) => {
            prop_assert_eq!(ran.state.status(*step), StepStatus::Failed);
            let record = ran.state.steps.iter().find(|r| r.id == *step).unwrap();
            let failed: Vec<_> = record
                .checks
                .iter()
                .filter(|check| check.verdict == Verdict::Fail)
                .collect();
            prop_assert!(!failed.is_empty(), "{:?} failed and says nothing", step);
            for check in failed {
                if check.fix.contains("Setup opens again") {
                    prop_assert!(resumes, "a start at sign-in is promised: {:?}", check);
                }
                prop_assert!(!check.detail.is_empty(), "{:?}", check);
                prop_assert!(plain(&check.fix), "no plain way out: {:?}", check);
            }
        }
        Err(sentence) => prop_assert!(plain(sentence), "{}", sentence),
    }
    Ok(())
}

/// No canary is anywhere but in a value file of the secret store (and in the
/// files the person keeps their own keys in).
fn no_secret_outside(machine: &FakeMachine, ran: &Ran) -> Result<(), TestCaseError> {
    let holds = |text: &str| [GOOD, WRONG, PASTED].iter().any(|c| text.contains(c));
    for (name, bytes) in machine.dump() {
        let persons_own = name.starts_with("file:/tmp/keys/");
        let stored = name.contains("-data/secrets/") && !name.ends_with("index.json");
        if persons_own {
            continue;
        }
        prop_assert!(!holds(&name), "a secret in the name {}", name);
        let text = String::from_utf8_lossy(&bytes);
        if stored {
            // A credential nothing can test is kept as it is given.
            prop_assert!(
                !text.contains(PASTED) && (!text.contains(WRONG) || cannot_be_tested(&name)),
                "a refused secret was stored in {}",
                name
            );
        } else {
            prop_assert!(!holds(&text), "a secret in {}", name);
        }
    }
    for (name, bytes) in machine.dump() {
        let text = String::from_utf8_lossy(&bytes);
        let found = name.contains(NAME) || text.contains(NAME);
        prop_assert!(
            !found || name.contains("/personal.toml"),
            "the person's name is in {}",
            name
        );
    }
    let mut said = ran.log.snapshot();
    said.extend(ran.log.changes());
    said.extend(machine.effects());
    said.push(serde_json::to_string(&ran.state.steps).unwrap());
    if let Err(sentence) = &ran.result {
        said.push(sentence.clone());
    }
    for line in said {
        prop_assert!(!holds(&line), "a secret was said: {}", line);
        prop_assert!(!line.contains(NAME), "the person's name was said: {}", line);
    }
    Ok(())
}

/// True for the file of a credential this version has no way to test.
fn cannot_be_tested(file: &str) -> bool {
    Tables::load()
        .unwrap()
        .catalogue
        .option
        .iter()
        .any(|option| {
            matches!(option.probe, Probe::Unproven { .. })
                && file.contains(&format!(".{}", option.secret_name))
        })
}

/// The one thing a finished install does again: the check that the engine can
/// run a container, which leaves nothing behind.
fn is_the_engine_check(effect: &str) -> bool {
    effect.starts_with("volume_create ")
        || effect.starts_with("container_run ")
        || effect.starts_with("volume_remove ")
}

// ---------------------------------------------------------------- the properties

/// (1) and (5): from a machine that a stopped run may already have been over.
fn finishes_or_stops(
    world: &World,
    answers: &Answers,
    earlier: Option<Index>,
) -> Result<(), TestCaseError> {
    let machine = world.machine();
    if let Some(at) = earlier {
        let most = uninterrupted(world, answers)?.1.max(1);
        machine.fail_at(at.index(most) + 1);
        let ran = drive(world, &machine, answers)?;
        no_secret_outside(&machine, &ran)?;
        machine.revive();
    }
    let first = drive(world, &machine, answers)?;
    prop_assert!(machine.effect_count() < MOST_EFFECTS);
    ended_well(world, &machine, &first)?;
    no_secret_outside(&machine, &first)?;
    if world.disk_fills_after.is_some() && earlier.is_none() && matches!(first.result, Ok(Ok(()))) {
        let roomy = World {
            disk_fills_after: None,
            ..world.clone()
        };
        same(&uninterrupted(&roomy, answers)?.2, &machine.dump())?;
    }
    // Asked again with nothing changed, it says the same. (A disk that was
    // filling up is fuller by then.)
    if world.disk_fills_after.is_none() {
        let second = drive(world, &machine, answers)?;
        ended_well(world, &machine, &second)?;
        let third = drive(world, &machine, answers)?;
        prop_assert_eq!(&second.result, &third.result);
    }
    Ok(())
}

/// (2): a finished install is left alone.
fn again_does_nothing(world: &World, answers: &Answers) -> Result<(), TestCaseError> {
    let machine = world.machine();
    if !matches!(drive(world, &machine, answers)?.result, Ok(Ok(()))) {
        return Ok(());
    }
    again_from(world, &machine, answers)
}

/// The machine holds a finished install: running it once more changes nothing.
fn again_from(
    world: &World,
    machine: &FakeMachine,
    answers: &Answers,
) -> Result<(), TestCaseError> {
    let before = machine.dump();
    machine.set_now(machine.place().now + 2_600_000);
    machine.revive();
    let ran = run(world, machine, answers);
    prop_assert_eq!(&ran.result, &Ok(Ok(())));
    let effects: Vec<String> = machine
        .effects()
        .into_iter()
        .filter(|effect| !is_the_engine_check(effect))
        .collect();
    prop_assert_eq!(effects, Vec::<String>::new());
    prop_assert_eq!(ran.log.changes(), Vec::<String>::new());
    same(&before, &machine.dump())
}

fn same(a: &Dump, b: &Dump) -> Result<(), TestCaseError> {
    for key in a.keys().chain(b.keys()) {
        let show = |d: &Dump| d.get(key).map(|v| String::from_utf8_lossy(v).to_string());
        prop_assert_eq!(show(a), show(b), "{} differs", key);
    }
    Ok(())
}

/// (3): stopped once or twice, then run again.
fn stopped_and_run_again(
    world: &World,
    answers: &Answers,
    stops: &[Index],
) -> Result<(), TestCaseError> {
    let effects = uninterrupted(world, answers)?.1;
    if effects == 0 {
        return Ok(());
    }
    let at: Vec<usize> = stops.iter().map(|at| at.index(effects) + 1).collect();
    stopped_at(world, answers, &at)
}

/// A run nothing stops, and how many effects it took.
fn uninterrupted(world: &World, answers: &Answers) -> Result<(Ran, usize, Dump), TestCaseError> {
    let machine = world.machine();
    let ran = drive(world, &machine, answers)?;
    Ok((ran, machine.effect_count(), machine.dump()))
}

/// Stops one run after another before the effect of that number, then lets
/// the last one end, and compares it with a run nothing stopped.
fn stopped_at(world: &World, answers: &Answers, stops: &[usize]) -> Result<(), TestCaseError> {
    let (expected, _, dump) = uninterrupted(world, answers)?;
    let machine = world.machine();
    for at in stops {
        machine.fail_at(*at);
        let ran = drive(world, &machine, answers)?;
        no_secret_outside(&machine, &ran)?;
        machine.revive();
    }
    let ran = drive(world, &machine, answers)?;
    prop_assert_eq!(&ran.result, &expected.result, "stopped before {:?}", stops);
    same(&dump, &machine.dump())
}

/// The settings file, byte for byte, without the one line it takes from the
/// computer.
fn settings_of(machine: &FakeMachine, answers: &Answers) -> Option<String> {
    let path = format!(
        "/volume/mandalia-{}-data/config.toml",
        answers.instance.name
    );
    let bytes = machine.file(&PathBuf::from(path))?;
    let text = String::from_utf8(bytes).unwrap();
    let home = machine.host().placed(answers).default_projects;
    let home = home.display().to_string();
    Some(match answers.folders.projects.is_empty() {
        true => text
            .lines()
            .filter(|line| !line.contains(&home))
            .map(|line| format!("{line}\n"))
            .collect(),
        false => text,
    })
}

/// (4): two machines, one set of answers.
fn settings_follow_the_answers(
    one: &World,
    other: &World,
    answers: &Answers,
) -> Result<(), TestCaseError> {
    let (a, b) = (one.machine(), other.machine());
    drive(one, &a, answers)?;
    drive(other, &b, answers)?;
    if let (Some(x), Some(y)) = (settings_of(&a, answers), settings_of(&b, answers)) {
        prop_assert_eq!(x, y);
    }
    Ok(())
}

/// (6): setup was run, or stopped, with other answers before. It still ends
/// well, and if it finishes, what the engine reads is what these answers ask.
fn after_other_answers(
    world: &World,
    before: &Answers,
    answers: &Answers,
    stop: Option<Index>,
) -> Result<(), TestCaseError> {
    let machine = world.machine();
    if let Some(at) = stop {
        let most = uninterrupted(world, before)?.1.max(1);
        machine.fail_at(at.index(most) + 1);
    }
    let ran = drive(world, &machine, before)?;
    no_secret_outside(&machine, &ran)?;
    machine.revive();
    let ran = drive(world, &machine, answers)?;
    ended_well(world, &machine, &ran)?;
    no_secret_outside(&machine, &ran)?;
    if !matches!(ran.result, Ok(Ok(()))) || world.disk_fills_after.is_some() {
        return Ok(());
    }
    let fresh = world.machine();
    if matches!(drive(world, &fresh, answers)?.result, Ok(Ok(()))) {
        for file in ["config.toml", "personal.toml"] {
            let path = PathBuf::from(format!(
                "/volume/mandalia-{}-data/{file}",
                answers.instance.name
            ));
            let read = |m: &FakeMachine| -> toml::Table {
                let bytes = m.file(&path).unwrap_or_default();
                String::from_utf8(bytes).unwrap().parse().unwrap()
            };
            let (mut was, mut is) = (read(&fresh), read(&machine));
            // No name given means "leave the name that is there".
            if file == "personal.toml" && answers.look.name.is_empty() {
                for table in [&mut was, &mut is] {
                    let you = table.get_mut("you").and_then(|v| v.as_table_mut());
                    prop_assert!(you.is_some_and(|you| you.remove("name").is_some()));
                }
            }
            sort_blocks(&mut was);
            sort_blocks(&mut is);
            prop_assert_eq!(was, is, "{}", file);
        }
    }
    again_from(world, &machine, answers)
}

/// A block added later stands after the ones that were there.
fn sort_blocks(table: &mut toml::Table) {
    for (_, value) in table.iter_mut() {
        if let Some(list) = value.as_array_mut() {
            list.sort_by_key(|item| item.to_string());
        }
    }
}

/// What a person can do in the setup window, or to the computer.
#[derive(Clone, Debug)]
enum Op {
    Run,
    Step(Index),
    Skip(Index),
    Add(Account, bool),
    Remove(bool, bool),
    Answer(Box<Answers>),
    Install,
    SignIn,
    StopAt(Index),
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    let account = accounts(1).prop_filter_map("an account", |mut list| list.pop());
    let op = prop_oneof![
        2 => Just(Op::Run),
        4 => any::<Index>().prop_map(Op::Step),
        1 => any::<Index>().prop_map(Op::Skip),
        3 => (account, any::<bool>()).prop_map(|(a, forge)| Op::Add(a, forge)),
        1 => (any::<bool>(), any::<bool>()).prop_map(|(a, b)| Op::Remove(a, b)),
        2 => answers().prop_map(|a| Op::Answer(Box::new(a))),
        1 => Just(Op::Install),
        1 => Just(Op::SignIn),
        2 => any::<Index>().prop_map(Op::StopAt),
    ];
    prop::collection::vec(op, 1..8)
}

/// One thing done through the calls the window makes. The window starts from
/// what was saved, with every result forgotten.
fn perform(world: &World, machine: &FakeMachine, state: &mut State, op: &Op) {
    let tables = world.tables();
    let host = machine.host().placed(&state.answers);
    let log = Log::default();
    let Ok(_held) = steps::lock(&host) else {
        return;
    };
    let mut ctx = Ctx {
        host: &host,
        tables: &tables,
        state,
        log: &log,
    };
    match op {
        Op::Run => {
            let _ = steps::run_all(&mut ctx);
        }
        Op::Step(at) => {
            steps::run_step(&mut ctx, *at.get(&StepId::ALL));
        }
        Op::Skip(at) => {
            let id = *at.get(&StepId::ALL);
            if id.optional() {
                ctx.state.skip_step(id);
                steps::save_state(ctx.host, ctx.state, ctx.log);
            }
        }
        Op::Add(account, forge) => {
            let kind = match forge {
                true => OptionKind::Forge,
                false => OptionKind::Runtime,
            };
            let made = built(std::slice::from_ref(account), kind);
            let value = match account.key {
                Key::Wrong => WRONG,
                Key::Good
                | Key::UnsetVariable
                | Key::MissingFile
                | Key::Pasted
                | Key::Missing
                | Key::InStore => GOOD,
            };
            for made in made {
                let request = steps::CredentialRequest {
                    kind,
                    account: made.id,
                    option: made.option,
                    accept_terms: made.accept_terms,
                };
                let _ = steps::add_credential(
                    &mut ctx,
                    &request,
                    &setup::model::SecretValue::new(value.to_string()),
                );
            }
        }
        Op::Remove(forge, other) => {
            let kind = match forge {
                true => OptionKind::Forge,
                false => OptionKind::Runtime,
            };
            let id = if *other { "other" } else { "main" };
            let _ = steps::remove_credential(&mut ctx, kind, id);
        }
        Op::Answer(new) => {
            // As the window does: the accounts stay, the rest is replaced.
            let mut answers = (**new).clone();
            answers.runtime_account = ctx.state.answers.runtime_account.clone();
            answers.forge = ctx.state.answers.forge.clone();
            if answers.problems().is_empty() {
                ctx.state.answers = answers;
                steps::save_state(ctx.host, ctx.state, ctx.log);
            }
        }
        Op::Install => {
            let _ = steps::install_dependency(&mut ctx, true);
        }
        Op::SignIn | Op::StopAt(_) => {}
    }
}

/// (7): whatever was done in the window first, a whole run ends well, and a
/// finished one is then left alone.
fn after_the_window(world: &World, ops: &[Op]) -> Result<(), TestCaseError> {
    let machine = world.machine();
    let start = |machine: &FakeMachine| {
        let mut state = State::load(&machine.host())
            .ok()
            .flatten()
            .unwrap_or_default();
        state.reset_results();
        state
    };
    let mut state = start(&machine);
    for op in ops {
        match op {
            Op::SignIn => {
                machine.sign_in_again();
            }
            Op::StopAt(at) => machine.fail_at(at.index(60) + 1),
            Op::Run
            | Op::Step(_)
            | Op::Skip(_)
            | Op::Add(..)
            | Op::Remove(..)
            | Op::Answer(_)
            | Op::Install => perform(world, &machine, &mut state, op),
        }
        if machine.is_dead() {
            machine.revive();
            state = start(&machine);
        }
    }
    machine.revive();
    // What the window saved is what a later run goes on from.
    let answers = start(&machine).answers;
    let ran = drive(world, &machine, &answers)?;
    ended_well(world, &machine, &ran)?;
    no_secret_outside(&machine, &ran)?;
    if matches!(ran.result, Ok(Ok(()))) && world.disk_fills_after.is_none() {
        again_from(world, &machine, &answers)?;
    }
    Ok(())
}

/// `base` cases, scaled by `PROPTEST_CASES` (256 is once).
fn cases(base: u32) -> ProptestConfig {
    let scale = ProptestConfig::default().cases;
    ProptestConfig {
        cases: base.saturating_mul(scale) / 256,
        failure_persistence: None,
        max_shrink_iters: 4000,
        ..ProptestConfig::default()
    }
}

proptest! {
    #![proptest_config(cases(400))]

    #[test]
    fn r28_setup_finishes_or_stops_at_a_named_step_and_says_what_to_do(
        world in worlds(),
        answers in answers(),
        earlier in prop::option::weighted(0.3, any::<Index>()),
    ) {
        finishes_or_stops(&world, &answers, earlier)?;
    }

    #[test]
    fn r28_a_finished_install_run_again_makes_no_effect(
        world in worlds(),
        answers in answers(),
    ) {
        again_does_nothing(&world, &answers)?;
    }

    #[test]
    fn r25_stopped_once_or_twice_and_run_again_ends_the_same(
        mut world in worlds(),
        answers in answers(),
        stops in prop::collection::vec(any::<Index>(), 1..=2),
    ) {
        // A disk that fills up is not the same disk the second time.
        world.disk_fills_after = None;
        stopped_and_run_again(&world, &answers, &stops)?;
    }

    #[test]
    fn r28_the_settings_depend_on_the_answers_and_not_on_the_machine(
        one in worlds(),
        other in worlds(),
        answers in answers(),
    ) {
        settings_follow_the_answers(&one, &other, &answers)?;
    }

    #[test]
    fn r28_after_other_answers_setup_ends_as_a_first_one_would(
        world in worlds(),
        before in answers(),
        answers in answers(),
        stop in prop::option::weighted(0.3, any::<Index>()),
    ) {
        after_other_answers(&world, &before, &answers, stop)?;
    }

    #[test]
    fn r28_after_anything_done_in_the_window_setup_finishes_or_stops(
        world in worlds(),
        ops in ops(),
    ) {
        after_the_window(&world, &ops)?;
    }
}

// ---------------------------------------------------------------- what they found

/// Answers with one account of each kind, its key in a file the person keeps.
fn with_accounts() -> Answers {
    let account = |id: &str, option: &str| AccountAnswers {
        id: id.to_string(),
        option: option.to_string(),
        accept_terms: true,
        secret: "file:/tmp/keys/good".to_string(),
    };
    Answers {
        runtime_account: vec![
            account("main", "claude-code.api_key"),
            account("other", "claude-code.api_key"),
        ],
        forge: vec![account("main", "github.token")],
        ..Answers::default()
    }
}

/// Found: every run again rewrote the saved progress, step by step.
#[test]
fn r28_kept_a_second_run_with_the_defaults_writes_nothing() -> Result<(), TestCaseError> {
    let world = World {
        system: System::Windows,
        ..World::healthy()
    };
    again_does_nothing(&world, &Answers::default())
}

/// Found: a second run with keys named by a file put the file's name back in
/// config.toml for a moment, stored each key again and said it had changed.
#[test]
fn r28_kept_a_second_run_with_keys_in_files_writes_nothing() -> Result<(), TestCaseError> {
    again_does_nothing(&World::healthy(), &with_accounts())
}

/// Found: with no network config.toml named the person's file, and with one it
/// named the store, so the settings depended on the machine.
#[test]
fn r28_kept_the_settings_are_the_same_with_and_without_a_network() -> Result<(), TestCaseError> {
    let offline = World {
        offline: true,
        ..World::healthy()
    };
    settings_follow_the_answers(&World::healthy(), &offline, &with_accounts())
}

/// Found: a key pasted where a reference belongs was written to the saved
/// progress before the answers were refused.
#[test]
fn r28_kept_a_key_pasted_as_a_reference_is_not_saved() -> Result<(), TestCaseError> {
    let mut answers = with_accounts();
    answers.forge[0].secret = PASTED.to_string();
    finishes_or_stops(&World::healthy(), &answers, None)
}

/// Found: an engine that is too old, a disk with no room and a lock that
/// cannot be made each stopped setup without saying what to do.
#[test]
fn r28_kept_every_stop_says_what_to_do() -> Result<(), TestCaseError> {
    let too_old = World {
        engine: Engine::TooOld,
        ..World::healthy()
    };
    finishes_or_stops(&too_old, &Answers::default(), None)?;
    // The disk fills at every write in turn, until there is room for all.
    for room in 0.. {
        let full = World {
            disk_fills_after: Some(room),
            ..World::healthy()
        };
        finishes_or_stops(&full, &with_accounts(), None)?;
        if run(&full, &full.machine(), &with_accounts()).result == Ok(Ok(())) {
            prop_assert!(room > 30, "finished with room for only {} files", room);
            break;
        }
    }
    Ok(())
}

/// Every effect in turn, on the machine with the most to do. Found: stopped
/// between turning on the system's feature and registering the start at the
/// next sign-in, no later run registered it; and the secret store's folder
/// stayed open to others when setup was stopped between making and
/// restricting it.
#[test]
fn r27_kept_a_stop_at_any_effect_of_an_install_with_a_restart() -> Result<(), TestCaseError> {
    let world = World {
        system: System::Windows,
        engine: Engine::Missing,
        feature_off: true,
        feature_needs_restart: true,
        ..World::healthy()
    };
    let mut answers = with_accounts();
    answers.dependencies.install_missing = true;
    answers.dependencies.accept_terms = true;
    // The second machine's package manager brings an engine that is too old.
    // Found: stopped just after that install, setup asked for a restart every
    // time from then on.
    let outdated = World {
        installs_too_old: true,
        ..world.clone()
    };
    // Stopped after the system's feature is on, the run that follows by hand
    // still owes the restart and must come back after it.
    for at in 1..=uninterrupted(&world, &answers)?.1 {
        let machine = world.machine();
        machine.fail_at(at);
        run(&world, &machine, &answers);
        machine.revive();
        if machine.place().restart_pending {
            let next = run(&world, &machine, &answers);
            ended_well(&world, &machine, &next)?;
        }
    }
    for (world, end) in [
        (world, Ok(Ok(()))),
        (outdated, Ok(Err(StepId::Dependencies))),
    ] {
        let (ran, effects, _) = uninterrupted(&world, &answers)?;
        prop_assert_eq!(ran.result, end);
        for at in 1..=effects {
            stopped_at(&world, &answers, &[at])?;
        }
    }
    Ok(())
}

/// A Windows machine that has to restart before an engine can be installed.
fn needs_restart() -> World {
    World {
        system: System::Windows,
        engine: Engine::Missing,
        feature_off: true,
        feature_needs_restart: true,
        ..World::healthy()
    }
}

fn says_restart(ran: &Ran) -> bool {
    ran.state.resume_pending
        || ran
            .state
            .steps
            .iter()
            .flat_map(|record| &record.checks)
            .any(|check| check.fix.contains("Restart the computer"))
}

/// Found: after the restart, with nothing that could install the engine by
/// itself, or with an engine that would not start, setup asked for another
/// restart, and another, with no start at sign-in registered any more.
/// enforces: R27
#[test]
fn r27_kept_after_the_restart_setup_does_not_ask_for_another_one() -> Result<(), TestCaseError> {
    let mut answers = Answers::default();
    answers.dependencies.install_missing = true;
    answers.dependencies.accept_terms = true;
    let no_way_to_install = World {
        no_package_manager: true,
        ..needs_restart()
    };
    let will_not_start = World {
        engine_will_not_start: true,
        ..needs_restart()
    };
    for world in [no_way_to_install, will_not_start] {
        let machine = world.machine();
        let first = run(&world, &machine, &answers);
        prop_assert!(says_restart(&first));
        prop_assert!(machine.resume_command().is_some());
        // Run again before the restart: it is still owed.
        prop_assert!(says_restart(&run(&world, &machine, &answers)));
        machine.sign_in_again();
        let after = run(&world, &machine, &answers);
        prop_assert!(!says_restart(&after), "{:?}", after.log.snapshot());
        ended_well(&world, &machine, &after)?;
    }
    Ok(())
}

/// Found by the same: the window does not set `install_missing`, so after the
/// restart its page kept asking for a restart and never offered to install.
/// enforces: R27
#[test]
fn r27_kept_the_window_offers_to_install_after_the_restart() -> Result<(), TestCaseError> {
    let world = needs_restart();
    let machine = world.machine();
    let mut state = State::new(Answers::default());
    perform(&world, &machine, &mut state, &Op::Install);
    prop_assert!(machine.resume_command().is_some());
    machine.sign_in_again();
    let mut state = State::load(&machine.host()).unwrap().unwrap();
    let tables = world.tables();
    let host = machine.host();
    let log = Log::default();
    let mut ctx = Ctx {
        host: &host,
        tables: &tables,
        state: &mut state,
        log: &log,
    };
    steps::run_step(&mut ctx, StepId::Dependencies);
    let report = state.dependency.unwrap();
    prop_assert_eq!(report.state, setup::model::EngineState::Missing);
    prop_assert!(report.needs_terms, "nothing to install is offered");
    Ok(())
}

/// Found: an address of a first project with a token in it was written to the
/// saved progress and the report.
/// enforces: R25
#[test]
fn r25_kept_a_token_in_a_project_address_is_refused_and_not_saved() -> Result<(), TestCaseError> {
    for address in [
        format!("https://me:{PASTED}@example.test/me/app.git"),
        format!("https://{PASTED}@example.test/me/app.git"),
        format!("ssh://me:{PASTED}@example.test/me/app.git"),
    ] {
        let mut answers = Answers::default();
        answers.project.url = address;
        prop_assert_eq!(answers.problems().len(), 1);
        finishes_or_stops(&World::healthy(), &answers, None)?;
    }
    for address in [
        "",
        "https://example.test/me/app.git",
        "ssh://git@example.test/me/app.git",
        "git@example.test:me/app.git",
        "https://example.test/me/a@b.git",
    ] {
        let mut answers = Answers::default();
        answers.project.url = address.to_string();
        prop_assert_eq!(answers.problems(), Vec::<String>::new(), "{}", address);
    }
    Ok(())
}

/// Found: what was last applied was kept once for all instances, so going back
/// to an instance after setting up another left a changed answer unapplied.
/// enforces: R28
#[test]
fn r28_kept_a_changed_answer_reaches_an_instance_gone_back_to() {
    let machine = World::healthy().machine();
    let of = |name: &str, capacity: u8, light: &str| {
        let mut answers = Answers::default();
        answers.instance.name = name.to_string();
        answers.runner.capacity = capacity;
        answers.look.light = light.to_string();
        answers
    };
    for answers in [
        of("home", 8, "system"),
        of("work", 2, "day"),
        of("home", 2, "day"),
    ] {
        let ran = run(&World::healthy(), &machine, &answers);
        assert_eq!(ran.result, Ok(Ok(())), "{:?}", ran.log.snapshot());
    }
    let read = |file: &str| {
        let path = PathBuf::from(format!("/volume/mandalia-home-data/{file}"));
        String::from_utf8(machine.file(&path).unwrap()).unwrap()
    };
    assert!(
        read("config.toml").contains("capacity = 2"),
        "{}",
        read("config.toml")
    );
    assert!(
        read("personal.toml").contains("light = \"day\""),
        "{}",
        read("personal.toml")
    );
}

/// Found: once a key had been stored, the saved progress put the stored name in
/// place of any new file or variable, so a run resumed from it (after a
/// restart) went on with the old key, or looked for a key another instance
/// holds.
/// enforces: R27
#[test]
fn r27_kept_a_resumed_run_tests_the_key_the_answers_now_name() {
    let world = World::healthy();
    for (instance, file) in [("home", "wrong"), ("work", "good")] {
        let machine = world.machine();
        let first = run(&world, &machine, &with_accounts());
        assert_eq!(first.result, Ok(Ok(())));
        let mut answers = with_accounts();
        answers.instance.name = instance.to_string();
        let named = format!("file:/tmp/keys/{file}");
        answers.runtime_account[0].secret.clone_from(&named);
        // What a run stopped before its credentials leaves as progress.
        State::new(answers).save(&machine.host()).unwrap();
        let saved = State::load(&machine.host()).unwrap().unwrap();
        assert_eq!(saved.answers.runtime_account[0].secret, named, "{instance}");
    }
}

/// Found: two accounts naming one stored credential each noted their own test
/// result under its name, so every run rewrote the record twice.
/// enforces: R28
#[test]
fn r28_kept_two_accounts_naming_one_stored_key_write_nothing_again() -> Result<(), TestCaseError> {
    let mut answers = with_accounts();
    answers.runtime_account[1].option = "claude-code.subscription".to_string();
    answers.runtime_account[1].secret = "secret:runtime.main.api_key".to_string();
    let world = World::healthy();
    let machine = world.machine();
    prop_assert_eq!(run(&world, &machine, &answers).result, Ok(Ok(())));
    again_from(&world, &machine, &answers)
}

/// Found: Install pressed again before the restart installed the engine and
/// left the start at the next sign-in registered for good.
/// enforces: R27
#[test]
fn r27_kept_an_engine_that_answers_leaves_no_start_at_sign_in() -> Result<(), TestCaseError> {
    let world = World {
        feature_needs_restart: false,
        ..needs_restart()
    };
    after_the_window(&world, &[Op::Install, Op::Install])
}

/// Found: stopped while installing into a chosen folder, then run with another,
/// setup installed a second time and nothing could find the first; and stopped
/// inside the first write of the manifest, the half-written file stayed.
/// enforces: R27
#[test]
fn r27_kept_a_run_stopped_in_a_chosen_folder_leaves_one_install() -> Result<(), TestCaseError> {
    let world = World::healthy();
    let mut chosen = Answers::default();
    chosen.folders.install = "/opt/apps".to_string();
    for at in 1..=60 {
        let machine = world.machine();
        machine.fail_at(at);
        run(&world, &machine, &chosen);
        machine.revive();
        let after = drive(&world, &machine, &Answers::default())?;
        ended_well(&world, &machine, &after)?;
        let installs: Vec<String> = machine
            .dump()
            .into_keys()
            .filter(|name| name.contains("manifest.json"))
            .collect();
        prop_assert!(installs.len() <= 1, "stopped before {}: {:?}", at, installs);
    }
    Ok(())
}
