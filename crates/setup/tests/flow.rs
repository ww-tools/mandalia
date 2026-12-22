//! Whole-install tests in a test root: every host effect lands in one folder,
//! the container engine is a recording stand-in, and the provider is a local
//! stub. Nothing here touches the real machine or the network.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::result_large_err
)]

use setup::folders;
use setup::host::Host;
use setup::manifest::Manifest;
use setup::model::{AccountAnswers, Answers, Log, State, StepId, StepStatus, Verdict};
use setup::secrets::SecretStore;
use setup::steps::{self, Ctx, Tables};
use setup::{uninstall, wizard};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::thread;
use std::time::Duration;

mod support;

const CANARY: &str = "sk-canary-7f3a9c1e5b2d4860";
// Below the range the system hands out by itself, so a stub server started
// on any free port can never take a port a test is about to check.
static NEXT_PORT: AtomicU16 = AtomicU16::new(0);

struct Fixture {
    /// Holds the stand-in engine. Outside the test root, like a real engine.
    tools: PathBuf,
    root: PathBuf,
    host: Host,
    tables: Tables,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.tools);
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A provider that accepts the canary and refuses everything else.
fn provider() -> String {
    support::provider(CANARY)
}

fn fixture(name: &str) -> Fixture {
    let base = std::env::temp_dir().join(format!("mandalia-flow-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let tools = base.join("tools");
    let root = base.join("root");
    fs::create_dir_all(&tools).unwrap();
    fs::create_dir_all(&root).unwrap();

    let engine = tools.join("engine");
    fs::write(
        &engine,
        "#!/bin/sh\n\
         echo \"$@\" >> \"$(dirname \"$0\")/calls.log\"\n\
         case \"$1\" in\n\
           --version) echo 'engine 1.0' ;;\n\
           version) echo '29.0.0-standin' ;;\n\
           image) exit 1 ;;\n\
           run) echo ok; echo net-ok ;;\n\
           *) exit 0 ;;\n\
         esac\n",
    )
    .unwrap();
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();

    let url = provider();
    let mut tables = Tables::load().unwrap();
    let mut row = tables.deps.row("linux").cloned().unwrap();
    row.platform = std::env::consts::OS.to_string();
    row.client = engine.display().to_string();
    row.client_paths.clear();
    row.app_paths.clear();
    tables.deps.engine = vec![row];
    tables.deps.network_url = url.clone();
    // The id of the stand-in engine's step image. It is never pulled.
    tables.step_image = Some("sha256:stand-in-step-image".to_string());
    tables.catalogue = support::catalogue(&url);

    Fixture {
        tools: base.clone(),
        host: Host::sandbox(&root),
        root,
        tables,
    }
}

fn answers() -> Answers {
    let mut answers = Answers::default();
    // Each test process (a test that runs itself again is another one) gets its own block of ports.
    let block = (std::process::id() % 600) as u16 * 16;
    let port = 21700 + block + NEXT_PORT.fetch_add(1, Ordering::SeqCst) % 16;
    answers.instance.listen = format!("127.0.0.1:{port}");
    answers
}

/// The environment of a running test process cannot be changed without unsafe
/// code, so a test that needs a variable runs itself again in a child process
/// that starts with it. True when this already is that child.
fn in_child_with(test: &str, vars: &[(&str, &str)]) -> bool {
    if std::env::var_os("MANDALIA_TEST_CHILD").is_some() {
        return true;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--test-threads=1", "--nocapture"])
        .env("MANDALIA_TEST_CHILD", "1")
        .envs(vars.iter().copied())
        .status()
        .unwrap();
    assert!(status.success(), "{test} failed in its own process");
    false
}

fn with_account(mut answers: Answers, env_name: &str) -> Answers {
    answers.runtime_account.push(AccountAnswers {
        id: "main".to_string(),
        option: "claude-code.test_key".to_string(),
        accept_terms: false,
        secret: format!("env:{env_name}"),
    });
    answers
}

fn run(fx: &Fixture, state: &mut State, log: &Log) -> Result<(), StepId> {
    steps::run_all(&mut Ctx {
        host: &fx.host,
        tables: &fx.tables,
        state,
        log,
    })
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    // A folder that cannot be read fails the test: what it holds was not looked at.
    let unread = |e: std::io::Error| -> ! { panic!("{}: {e}", dir.display()) };
    for entry in fs::read_dir(dir).unwrap_or_else(|e| unread(e)) {
        let path = entry.unwrap_or_else(|e| unread(e)).path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// Files in the test root other than setup's own progress and lock, which
/// live in the state folder from the first moment (rule 8).
fn outside_setup_folder(fx: &Fixture) -> Vec<PathBuf> {
    let state = fx.host.state_dir();
    files_under(&fx.root)
        .into_iter()
        .filter(|path| !path.starts_with(&state))
        .collect()
}

/// What this release declares, on the stand-in computer of `fx`.
fn release_tables(fx: &Fixture) -> Tables {
    Tables {
        catalogue: Tables::load().unwrap().catalogue,
        deps: fx.tables.deps.clone(),
        step_image: fx.tables.step_image.clone(),
    }
}

fn config(fx: &Fixture, state: &State) -> String {
    let dir = fx.host.instance_dir(&state.answers.instance.name);
    fs::read_to_string(dir.join("config.toml")).unwrap()
}

/// The program's own sign-in is noted and nothing of it is taken: no value is
/// asked for, stored or referred to. Every option of the release can be drawn.
#[test]
fn a_sign_in_with_the_program_is_added_without_any_value() {
    let fx = fixture("signin");
    let mut state = State::new(answers());
    let log = Log::default();
    run(&fx, &mut state, &log).unwrap();
    let release = release_tables(&fx);
    let page = include_str!("../src/wizard.js");
    for option in release.catalogue.options() {
        if let Some(field) = option.secret_field() {
            assert!(!field.label.is_empty() && page.contains("secret.label"));
        } else if !option.always_on() {
            assert!(page.contains("secretOf(option)"), "{}", option.id);
        }
    }
    let mut ctx = Ctx {
        host: &fx.host,
        tables: &release,
        state: &mut state,
        log: &log,
    };
    let mut request = steps::CredentialRequest {
        kind: setup::model::OptionKind::Runtime,
        account: "main".to_string(),
        option: "claude-code.subscription".to_string(),
        accept_terms: false,
    };
    let nothing = setup::model::SecretValue::new(String::new());
    let refused = steps::add_credential(&mut ctx, &request, &nothing).unwrap_err();
    assert!(refused.contains("accept"), "{refused}");
    request.accept_terms = true;
    let outcome = steps::add_credential(&mut ctx, &request, &nothing).unwrap();
    assert!(outcome.sentence().contains("sign in after setup"));
    assert_eq!(state.answers.runtime_account[0].secret, "");
    let written = config(&fx, &state);
    assert!(written.contains("auth = \"subscription\""), "{written}");
    assert!(!written.contains("api_key = \""), "{written}");
    assert!(
        SecretStore::at(&fx.host, &fx.host.instance_dir("home"))
            .list()
            .is_empty()
    );
}

#[test]
fn a_sign_in_under_a_second_name_is_written_by_its_own_step() {
    let fx = fixture("signin-again");
    let mut state = State::new(answers());
    let log = Log::default();
    run(&fx, &mut state, &log).unwrap();
    let release = release_tables(&fx);
    let mut ctx = Ctx {
        host: &fx.host,
        tables: &release,
        state: &mut state,
        log: &log,
    };
    let mut account = AccountAnswers {
        id: "first".to_string(),
        option: "claude-code.subscription".to_string(),
        accept_terms: true,
        secret: String::new(),
    };
    ctx.state.answers.runtime_account = vec![account.clone()];
    steps::run_step(&mut ctx, StepId::Runtime);
    account.id = "second".to_string();
    ctx.state.answers.runtime_account = vec![account];
    steps::run_step(&mut ctx, StepId::Runtime);
    let written = config(&fx, &state);
    assert!(written.contains("id = \"second\""), "{written}");
}

#[test]
fn a_sign_in_in_place_of_a_key_leaves_no_key_behind() {
    let fx = fixture("signin-replaces");
    let mut state = State::new(answers());
    let log = Log::default();
    run(&fx, &mut state, &log).unwrap();
    let mut request = steps::CredentialRequest {
        kind: setup::model::OptionKind::Runtime,
        account: "main".to_string(),
        option: "claude-code.test_key".to_string(),
        accept_terms: true,
    };
    let key = setup::model::SecretValue::new(CANARY.to_string());
    let mut ctx = Ctx {
        host: &fx.host,
        tables: &fx.tables,
        state: &mut state,
        log: &log,
    };
    steps::add_credential(&mut ctx, &request, &key).unwrap();
    let store = SecretStore::at(&fx.host, &fx.host.instance_dir("home"));
    assert_eq!(store.list().len(), 1);
    let release = release_tables(&fx);
    ctx.tables = &release;
    request.option = "claude-code.subscription".to_string();
    let nothing = setup::model::SecretValue::new(String::new());
    steps::add_credential(&mut ctx, &request, &nothing).unwrap();
    assert!(store.list().is_empty(), "{:?}", store.list());
    assert!(store.read("runtime.main.api_key").is_err());
    let written = config(&fx, &state);
    assert!(!written.contains("runtime.main.api_key"), "{written}");
}

#[test]
fn defaults_install_and_a_second_run_changes_nothing() {
    let fx = fixture("defaults");
    let mut state = State::new(answers());
    let log = Log::default();
    run(&fx, &mut state, &log).unwrap();

    assert!(fx.host.binary_path().is_file());
    assert!(fx.host.report_path().is_file());
    assert!(fx.host.path_contains(&fx.host.install_dir).unwrap());
    let first_config = config(&fx, &state);
    assert!(first_config.parse::<toml::Table>().is_ok());
    assert!(first_config.contains("runtime = \"scripted\""));
    let first_manifest = fs::read_to_string(fx.host.manifest_path()).unwrap();

    // What this version cannot do is never reported as passed.
    for id in ["kernel", "smoke"] {
        let check = state
            .steps
            .iter()
            .flat_map(|s| &s.checks)
            .find(|c| c.id == id)
            .unwrap();
        assert_eq!(check.verdict, Verdict::NotAvailable);
    }

    let mut again = State::new(state.answers.clone());
    run(&fx, &mut again, &log).unwrap();
    assert_eq!(config(&fx, &again), first_config);
    assert_eq!(
        fs::read_to_string(fx.host.manifest_path()).unwrap(),
        first_manifest
    );

    let doctor = setup::doctor::doctor(&fx.host, &fx.tables, false, &Log::default());
    assert!(
        doctor.iter().all(|c| c.verdict != Verdict::Fail),
        "{doctor:?}"
    );
}

#[test]
fn install_then_uninstall_leaves_nothing_behind() {
    let fx = fixture("clean");
    let mut state = State::new(answers());
    run(&fx, &mut state, &Log::default()).unwrap();
    assert!(!files_under(&fx.root).is_empty());

    let outcome = uninstall::run(&fx.host, Some("home"), &Log::default()).unwrap();
    assert!(outcome.leftovers.is_empty(), "{:?}", outcome.leftovers);
    assert!(outcome.kept.is_empty(), "{:?}", outcome.kept);
    assert_eq!(outside_setup_folder(&fx), Vec::<PathBuf>::new());
    assert_eq!(
        fs::read_dir(&fx.root).unwrap().count(),
        0,
        "empty folders were left"
    );
    assert!(uninstall::run(&fx.host, None, &Log::default()).is_err());
}

#[test]
fn uninstall_keeps_data_unless_the_instance_is_named() {
    let fx = fixture("keep");
    let mut state = State::new(answers());
    run(&fx, &mut state, &Log::default()).unwrap();
    let before = config(&fx, &state);

    let plan = uninstall::plan(&fx.host, None).unwrap();
    assert!(
        plan.keep
            .iter()
            .any(|line| line.contains("--delete-data home"))
    );
    let outcome = uninstall::run(&fx.host, None, &Log::default()).unwrap();
    assert!(outcome.leftovers.is_empty(), "{:?}", outcome.leftovers);
    assert_eq!(outcome.kept.len(), 1);
    assert!(!fx.host.binary_path().exists());
    assert!(!fx.host.install_dir.exists());
    assert!(!fx.host.path_contains(&fx.host.install_dir).unwrap());
    assert_eq!(config(&fx, &state), before);
}

#[test]
fn a_credential_is_proven_stored_once_and_appears_nowhere_else() {
    if !in_child_with(
        "a_credential_is_proven_stored_once_and_appears_nowhere_else",
        &[("MANDALIA_FLOW_GOOD_KEY", CANARY)],
    ) {
        return;
    }
    let fx = fixture("canary");
    let mut state = State::new(with_account(answers(), "MANDALIA_FLOW_GOOD_KEY"));
    let log = Log::default();
    run(&fx, &mut state, &log).unwrap();

    let dir = fx.host.instance_dir("home");
    let store = SecretStore::at(&fx.host, &dir);
    let listed = store.list();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "runtime.main.api_key");
    assert_eq!(store.read("runtime.main.api_key").unwrap().expose(), CANARY);
    assert_eq!(
        fs::metadata(dir.join("secrets"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );

    // The answers now hold a reference into the store, and so does the config.
    assert_eq!(
        state.answers.runtime_account[0].secret,
        "secret:runtime.main.api_key"
    );
    assert!(config(&fx, &state).contains("api_key = \"secret:runtime.main.api_key\""));

    let holders: Vec<PathBuf> = files_under(&fx.root)
        .into_iter()
        .filter(|path| {
            fs::read(path)
                .is_ok_and(|bytes| bytes.windows(CANARY.len()).any(|w| w == CANARY.as_bytes()))
        })
        .filter(|path| path != &fx.host.binary_path())
        .collect();
    assert_eq!(
        holders,
        vec![dir.join("secrets").join("runtime.main.api_key")]
    );
    assert!(!log.snapshot().join("\n").contains(CANARY));
    assert!(!format!("{state:?}").contains(CANARY));

    let outcome = uninstall::run(&fx.host, Some("home"), &Log::default()).unwrap();
    assert_eq!(outcome.credentials.len(), 1);
    assert!(!outcome.credentials[0].revoke_hint.is_empty());
    assert_eq!(outside_setup_folder(&fx), Vec::<PathBuf>::new());
}

#[test]
fn a_refused_credential_is_not_stored_and_stops_setup_there() {
    let wrong = "sk-wrong-0000000000000000";
    if !in_child_with(
        "a_refused_credential_is_not_stored_and_stops_setup_there",
        &[("MANDALIA_FLOW_BAD_KEY", wrong)],
    ) {
        return;
    }
    let fx = fixture("refused");
    let mut state = State::new(with_account(answers(), "MANDALIA_FLOW_BAD_KEY"));
    let log = Log::default();
    assert_eq!(run(&fx, &mut state, &log), Err(StepId::Runtime));

    assert!(
        SecretStore::at(&fx.host, &fx.host.instance_dir("home"))
            .list()
            .is_empty()
    );
    assert_eq!(state.status(StepId::Runtime), StepStatus::Failed);
    assert_eq!(state.status(StepId::Forge), StepStatus::Pending);
    let mut files = files_under(&fx.root);
    files.retain(|path| path != &fx.host.binary_path());
    assert!(!files.is_empty(), "no file was looked at");
    for path in files {
        // Bytes, so a file that is not text is looked at too.
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(
            !bytes.windows(wrong.len()).any(|w| w == wrong.as_bytes()),
            "{} holds the refused key",
            path.display()
        );
    }
    assert!(!log.snapshot().join("\n").contains(wrong));
}

#[test]
fn an_interrupted_setup_continues_to_the_same_result() {
    let whole = fixture("whole");
    let mut state = State::new(answers());
    run(&whole, &mut state, &Log::default()).unwrap();
    // The port and the test folder differ from one run to the next.
    let expected = config(&whole, &state)
        .replace(&port_line(&state.answers.instance.listen), "port = PORT")
        .replace(&whole.root.display().to_string(), "ROOT");

    for stop_after in 0..StepId::ALL.len() {
        let fx = fixture(&format!("cut{stop_after}"));
        let log = Log::default();
        let mut first = State::new(answers());
        for id in StepId::ALL.into_iter().take(stop_after + 1) {
            let mut ctx = Ctx {
                host: &fx.host,
                tables: &fx.tables,
                state: &mut first,
                log: &log,
            };
            assert_ne!(steps::run_step(&mut ctx, id), StepStatus::Failed, "{id:?}");
        }
        let listen = first.answers.instance.listen.clone();
        drop(first);

        // The program starts again with only what it saved, if it saved anything.
        let mut resumed = State::load(&fx.host).unwrap().unwrap_or_else(|| {
            let mut answers = Answers::default();
            answers.instance.listen = listen.clone();
            State::new(answers)
        });
        run(&fx, &mut resumed, &log).unwrap();
        assert_eq!(
            config(&fx, &resumed)
                .replace(&port_line(&listen), "port = PORT")
                .replace(&fx.root.display().to_string(), "ROOT"),
            expected
        );
        let manifest = Manifest::load(&fx.host).unwrap();
        let mut unique = manifest.entries.clone();
        unique.dedup();
        assert_eq!(
            unique.len(),
            manifest.entries.len(),
            "an entry was recorded twice"
        );
    }
}

#[test]
fn a_missing_engine_stops_at_dependencies_with_a_plan_and_installs_nothing() {
    let mut fx = fixture("noengine");
    fx.tables.deps.engine[0].client = "mandalia-no-such-engine".to_string();
    fx.tables.deps.engine[0].os_feature_check.clear();
    fx.tables.deps.engine[0].package_check.clear();
    // A verified installer and a licence, as on a platform that has both.
    fx.tables.deps.engine[0].installer_url = "https://example.test/engine.exe".to_string();
    fx.tables.deps.engine[0].installer_sha256 = "ab".repeat(32);
    fx.tables.deps.engine[0].installer_file = "engine.exe".to_string();
    fx.tables.deps.engine[0].installer_signer = "O=Test".to_string();
    fx.tables.deps.engine[0].licence_must_accept = true;
    let mut state = State::new(answers());
    assert_eq!(
        run(&fx, &mut state, &Log::default()),
        Err(StepId::Dependencies)
    );
    let report = state.dependency.clone().unwrap();
    assert!(report.needs_terms);
    assert!(
        report
            .plan_text
            .iter()
            .any(|line| line.contains("publisher signature"))
    );
    // Nothing was installed: setup stopped before the step that installs mandalia.
    assert_eq!(outside_setup_folder(&fx), Vec::<PathBuf>::new());

    // Asking for an unattended install without accepting the licence is refused.
    state.answers.dependencies.install_missing = true;
    assert_eq!(
        run(&fx, &mut state, &Log::default()),
        Err(StepId::Dependencies)
    );
    let text = format!("{:?}", state.steps);
    assert!(text.contains("never accepts a licence"), "{text}");
}

#[test]
fn chosen_folders_are_used_found_again_and_removed_cleanly() {
    let fx = fixture("folders");
    let apps = fx.root.join("apps");
    let work = fx.root.join("work").join("projects");
    // A project the person already has, outside everything setup owns.
    let existing = fx.tools.join("existing").join("My Site");
    fs::create_dir_all(existing.join(".git")).unwrap();
    fs::write(existing.join("index.html"), "<p>mine</p>").unwrap();
    let before = files_under(&existing);

    let mut answers = answers();
    answers.folders.install = apps.display().to_string();
    answers.folders.projects = work.display().to_string();
    answers.folders.repositories = vec![existing.display().to_string()];
    let host = fx.host.placed(&answers);
    assert_eq!(host.install_dir, apps.join("mandalia"));
    let mut state = State::new(answers);
    steps::run_all(&mut Ctx {
        host: &host,
        tables: &fx.tables,
        state: &mut state,
        log: &Log::default(),
    })
    .unwrap();

    assert!(host.binary_path().is_file());
    assert!(!fx.host.default_install.exists());
    assert!(work.is_dir());
    let table: toml::Table = config(&fx, &state).parse().unwrap();
    assert_eq!(
        table["projects"]["home"].as_str().unwrap(),
        work.display().to_string()
    );
    assert_eq!(table["project"][0]["id"].as_str().unwrap(), "my-site");
    assert_eq!(
        table["project"][0]["path"].as_str().unwrap(),
        existing.display().to_string()
    );

    // A later run finds the application without being told where it is,
    // and will not move it.
    let found = Host::sandbox(&fx.root).located();
    assert_eq!(found.install_dir, apps.join("mandalia"));
    let mut moved = state.answers.clone();
    moved.folders.install = fx.root.join("elsewhere").display().to_string();
    let refused = folders::problems(&fx.host, &moved);
    assert!(
        refused.iter().any(|p| p.contains("already installed")),
        "{refused:?}"
    );
    assert_eq!(fx.host.placed(&moved).install_dir, apps.join("mandalia"));

    // A second run changes nothing.
    let manifest = fs::read_to_string(found.manifest_path()).unwrap();
    let mut again = State::new(state.answers.clone());
    steps::run_all(&mut Ctx {
        host: &found,
        tables: &fx.tables,
        state: &mut again,
        log: &Log::default(),
    })
    .unwrap();
    assert_eq!(fs::read_to_string(found.manifest_path()).unwrap(), manifest);

    let doctor = setup::doctor::doctor(&found, &fx.tables, false, &Log::default());
    assert!(
        doctor.iter().all(|c| c.verdict != Verdict::Fail),
        "{doctor:?}"
    );
    assert!(
        doctor
            .iter()
            .any(|c| c.id == "project-my-site" && c.verdict == Verdict::Pass)
    );

    // Uninstall removes the application and keeps the person's projects.
    fs::create_dir_all(work.join("new-app")).unwrap();
    fs::write(work.join("new-app").join("README.md"), "hello").unwrap();
    let plan = uninstall::plan(&found, Some("home")).unwrap();
    assert!(
        plan.keep
            .iter()
            .any(|line| line.contains("your projects are in it"))
    );
    let outcome = uninstall::run(&found, Some("home"), &Log::default()).unwrap();
    assert!(outcome.leftovers.is_empty(), "{:?}", outcome.leftovers);
    assert_eq!(outcome.kept.len(), 1, "{:?}", outcome.kept);
    assert!(work.join("new-app").join("README.md").is_file());
    assert!(!apps.exists());
    assert!(!fx.root.join("data").exists());
    assert_eq!(files_under(&existing), before);
    assert_eq!(
        fs::read_to_string(existing.join("index.html")).unwrap(),
        "<p>mine</p>"
    );
}

#[test]
fn a_folder_that_cannot_be_used_stops_setup_before_anything_is_made() {
    let fx = fixture("badfolder");
    let mut answers = answers();
    answers.folders.repositories = vec![fx.root.join("no-such-project").display().to_string()];
    let mut state = State::new(answers.clone());
    assert_eq!(run(&fx, &mut state, &Log::default()), Err(StepId::Folders));
    assert_eq!(outside_setup_folder(&fx), Vec::<PathBuf>::new());
    let plan = steps::plan_text(&fx.host, &fx.tables, &answers);
    assert!(plan.len() == 1 && plan[0].starts_with("Stop:"), "{plan:?}");
}

// ---------------------------------------------------------------- the wizard

/// A small client for the wizard tests, shaped like the one they used before:
/// an answer of 400 or more comes back as `Err(status)`, nothing is followed.
#[derive(Clone)]
struct Agent {
    client: wire::Client,
}

impl Agent {
    fn new() -> Self {
        Agent {
            client: wire::Client::new(wire::ClientLimits::default()).unwrap(),
        }
    }

    fn get(&self, url: &str) -> Request {
        self.request(wire::Method::Get, url)
    }

    fn post(&self, url: &str) -> Request {
        self.request(wire::Method::Post, url)
    }

    fn request(&self, method: wire::Method, url: &str) -> Request {
        Request {
            client: self.client.clone(),
            method,
            url: url.to_string(),
            headers: wire::Headers::new(),
        }
    }
}

struct Request {
    client: wire::Client,
    method: wire::Method,
    url: String,
    headers: wire::Headers,
}

impl Request {
    fn set(mut self, name: &str, value: &str) -> Self {
        self.headers.set(name, value);
        self
    }

    fn call(self) -> Result<wire::Reply, u16> {
        self.send(Vec::new())
    }

    fn send_string(self, body: &str) -> Result<wire::Reply, u16> {
        self.send(body.as_bytes().to_vec())
    }

    fn send(self, body: Vec<u8>) -> Result<wire::Reply, u16> {
        let place = setup::fetch::parse_url(&self.url).unwrap();
        let reply = self
            .client
            .send(
                &place.target,
                wire::Outgoing {
                    method: self.method,
                    path: place.path,
                    headers: self.headers,
                    body,
                },
            )
            .unwrap();
        if reply.status >= 400 {
            Err(reply.status)
        } else {
            Ok(reply)
        }
    }
}

/// The few things the tests ask of an answer.
trait Answer {
    fn status(&self) -> u16;
    fn header(&self, name: &str) -> Option<&str>;
    fn into_string(self) -> Result<String, std::string::FromUtf8Error>;
}

impl Answer for wire::Reply {
    fn status(&self) -> u16 {
        self.status
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)
    }

    fn into_string(self) -> Result<String, std::string::FromUtf8Error> {
        String::from_utf8(self.body)
    }
}

struct Browser {
    base: String,
    cookie: String,
    agent: Agent,
}

impl Browser {
    fn get(&self, path: &str) -> Result<wire::Reply, u16> {
        self.agent
            .get(&format!("{}{path}", self.base))
            .set("Cookie", &self.cookie)
            .call()
    }

    fn post(&self, path: &str, body: serde_json::Value) -> Result<wire::Reply, u16> {
        self.agent
            .post(&format!("{}{path}", self.base))
            .set("Cookie", &self.cookie)
            .set("Origin", &self.base)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
    }

    fn state(&self) -> serde_json::Value {
        serde_json::from_str(&self.get("/api/state").unwrap().into_string().unwrap()).unwrap()
    }

    fn run_step(&self, step: &str) -> serde_json::Value {
        self.post("/api/run", serde_json::json!({ "step": step }))
            .unwrap();
        loop {
            let state = self.state();
            if state["job"]["running"] == false {
                return state;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

fn status_of(result: Result<wire::Reply, u16>) -> u16 {
    match result {
        Ok(response) => response.status(),
        Err(code) => code,
    }
}

#[test]
fn the_wizard_guards_its_door_and_never_returns_a_secret() {
    let fx = fixture("wizard");
    let host = fx.host.clone();
    let tables = Tables {
        deps: fx.tables.deps.clone(),
        catalogue: fx.tables.catalogue.clone(),
        step_image: None,
    };
    let (server, port) = wizard::bind().unwrap();
    let wizard = wizard::Wizard::new(host, tables, State::new(answers())).unwrap();
    let url = wizard.fresh_url(port).unwrap();
    let serving = {
        let wizard = wizard.clone();
        thread::spawn(move || wizard.serve(&server, port))
    };

    let base = format!("http://127.0.0.1:{port}");
    let agent = Agent::new();
    let stranger = Browser {
        base: base.clone(),
        cookie: "setup=guess".to_string(),
        agent: agent.clone(),
    };
    assert_eq!(status_of(stranger.get("/api/state")), 403);
    assert_eq!(status_of(stranger.get("/")), 403);
    assert_eq!(
        status_of(agent.get(&format!("{base}/?t=wrong")).call()),
        403
    );

    // The token works once.
    let first = agent.get(&url).call().unwrap();
    assert_eq!(first.status(), 303);
    let cookie = first.header("set-cookie").unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let cookie = cookie.split(';').next().unwrap().to_string();
    assert_eq!(status_of(agent.get(&url).call()), 403);

    let browser = Browser {
        base: base.clone(),
        cookie,
        agent: agent.clone(),
    };
    assert_eq!(browser.get("/").unwrap().status(), 200);
    assert!(
        browser
            .get("/")
            .unwrap()
            .header("content-security-policy")
            .is_some()
    );
    assert_eq!(browser.state()["sandbox"], true);

    // A request from another site is refused even with the cookie.
    let cross_site = agent
        .post(&format!("{base}/api/finish"))
        .set("Cookie", &browser.cookie)
        .set("Origin", "http://evil.example")
        .send_string("{}");
    assert_eq!(status_of(cross_site), 403);
    let wrong_host = agent
        .get(&format!("{base}/api/state"))
        .set("Cookie", &browser.cookie)
        .set("Host", "evil.example")
        .call();
    assert_eq!(status_of(wrong_host), 403);

    // The page is given every declared option, and draws each from what it declares.
    let listed: Vec<String> = browser.state()["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_string())
        .collect();
    let declared: Vec<&str> = fx
        .tables
        .catalogue
        .options()
        .map(|o| o.id.as_str())
        .collect();
    assert_eq!(listed, declared);

    // A credential cannot be stored before there is an instance to hold it.
    let credential = serde_json::json!({
        "kind": "runtime", "account": "main", "option": "claude-code.test_key", "value": CANARY,
    });
    assert_eq!(
        status_of(browser.post("/api/credential", credential.clone())),
        422
    );

    // The folder chooser shows folder names and nothing else.
    let picked = fx.root.join("picked");
    fs::create_dir_all(&picked).unwrap();
    fs::write(fx.root.join("a-file.txt"), "x").unwrap();
    let listing: serde_json::Value = serde_json::from_str(
        &browser
            .post("/api/folders", serde_json::json!({ "path": "" }))
            .unwrap()
            .into_string()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(listing["path"], fx.root.display().to_string());
    // "data" is setup's own folder for the lock and the saved progress.
    assert_eq!(listing["folders"], serde_json::json!(["data", "picked"]));
    assert_eq!(
        status_of(stranger.post("/api/folders", serde_json::json!({ "path": "" }))),
        403
    );

    // A folder outside the test folder is refused; one inside it is taken.
    let mut outside = browser.state()["state"]["answers"].clone();
    outside["folders"]["install"] = fx.tools.join("elsewhere").display().to_string().into();
    assert_eq!(status_of(browser.post("/api/answers", outside)), 422);
    let mut chosen = browser.state()["state"]["answers"].clone();
    chosen["folders"]["install"] = picked.display().to_string().into();
    browser.post("/api/answers", chosen).unwrap();
    let state = browser.run_step("folders");
    assert_eq!(state["state"]["steps"][0]["status"], "done");
    assert_eq!(state["installed"], false);

    // Bad answers are refused; good ones are saved and the step runs.
    let mut bad = browser.state()["state"]["answers"].clone();
    bad["instance"]["name"] = "Not Valid".into();
    assert_eq!(status_of(browser.post("/api/answers", bad)), 422);
    let state = browser.run_step("instance");
    assert_eq!(state["state"]["steps"][3]["id"], "instance");
    assert_eq!(state["state"]["steps"][3]["status"], "done");
    assert_eq!(
        state["install_dir"],
        picked.join("mandalia").display().to_string()
    );
    assert!(picked.join("mandalia").join("manifest.json").is_file());
    assert!(!fx.host.default_install.exists());

    // Once installed, the application stays where it is.
    let mut moved = state["state"]["answers"].clone();
    moved["folders"]["install"] = fx.root.join("other").display().to_string().into();
    assert_eq!(status_of(browser.post("/api/answers", moved)), 422);
    assert_eq!(browser.state()["installed"], true);
    assert!(!state["changes"].as_array().unwrap().is_empty());

    // A wrong key is refused and not stored; the right one is stored.
    let mut wrong = credential.clone();
    wrong["value"] = "sk-wrong-1111111111111111".into();
    let refused: serde_json::Value = serde_json::from_str(
        &browser
            .post("/api/credential", wrong)
            .unwrap()
            .into_string()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(refused["stored"], false);
    assert!(
        browser.state()["credentials"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let reply = browser
        .post("/api/credential", credential)
        .unwrap()
        .into_string()
        .unwrap();
    assert!(reply.contains("\"stored\":true"), "{reply}");
    assert!(!reply.contains(CANARY));
    let page = browser.get("/api/state").unwrap().into_string().unwrap();
    assert!(!page.contains(CANARY));
    assert!(page.contains("runtime.main.api_key"));

    // Accounts cannot be rewritten through the answers call.
    let mut sneaky = browser.state()["state"]["answers"].clone();
    sneaky["runtime_account"] = serde_json::json!([]);
    browser.post("/api/answers", sneaky).unwrap();
    assert_eq!(
        browser.state()["state"]["answers"]["runtime_account"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    browser
        .post(
            "/api/credential/remove",
            serde_json::json!({ "kind": "runtime", "account": "main" }),
        )
        .unwrap();
    assert!(
        browser.state()["credentials"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    assert_eq!(
        status_of(browser.post("/api/skip", serde_json::json!({ "step": "instance" }))),
        400
    );
    browser
        .post("/api/skip", serde_json::json!({ "step": "project" }))
        .unwrap();

    browser.post("/api/finish", serde_json::json!({})).unwrap();
    serving.join().unwrap();
    assert!(wizard.finished());
}

/// The line of config.toml that holds the port a listen address names.
fn port_line(listen: &str) -> String {
    format!("port = {}", listen.rsplit(':').next().unwrap_or_default())
}
