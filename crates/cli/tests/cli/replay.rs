use crate::support::Kit;
use domain::command::{Command, NewProject, NewRunner, NewTicket, Reply};
use domain::model::account::Reading;
use domain::model::infra::ExecMode;
use domain::output::Criterion;
use domain::time::Time;
use domain::types::{
    AccountId, CommitSha, ForgeId, ProjectId, ProjectKey, RunnerId, ServiceId, TicketId,
};
use engine::{AdapterError, Adapters, AgentRuntime, Clock, Engine, EngineConfig, Host};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use store::{Options, Store};

struct Steps(AtomicI64);

impl Clock for Steps {
    fn now(&self) -> Time {
        Time::from_millis(self.0.fetch_add(1_000, Ordering::SeqCst))
    }
}

struct Nothing;

impl Host for Nothing {
    fn remove_workspace(&self, _: &ProjectId, _: &TicketId, _: bool) -> Result<(), AdapterError> {
        Ok(())
    }
    fn start_service(
        &self,
        _: &ServiceId,
        _: Option<&ProjectId>,
        _: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
    fn stop_service(&self, _: &ServiceId, _: Option<&CommitSha>) -> Result<(), AdapterError> {
        Ok(())
    }
    fn module_event(&self, _: &str, _: &str, _: &Value) -> Result<(), AdapterError> {
        Ok(())
    }
}

impl AgentRuntime for Nothing {
    fn usage(&self, _: &AccountId) -> Result<Reading, AdapterError> {
        Ok(Reading::Unknown)
    }
    fn probe(&self, _: &AccountId) -> Result<bool, AdapterError> {
        Ok(true)
    }
}

/// A data folder in which a ticket was held for no reason, so that the engine's own rules
/// decided there is a problem.
fn with_a_stall(kit: &Kit) {
    let store = Store::open(&kit.data, Options::default()).unwrap();
    let adapters = Adapters {
        forges: Default::default(),
        host: Arc::new(Nothing),
        runtime: Arc::new(Nothing),
    };
    let clock = Arc::new(Steps(AtomicI64::new(1_800_000_000_000)));
    let engine = Engine::start(store, clock, adapters, EngineConfig::manual()).unwrap();
    let send = |command| engine.submit(command).unwrap();
    send(Command::RunnerRegister(NewRunner {
        id: RunnerId::parse("r1").unwrap(),
        labels: vec!["linux".to_string()],
        capacity: 4,
        modes: vec![ExecMode::Container],
        holds_credentials: false,
    }));
    let project = ProjectId::parse("app").unwrap();
    send(Command::AddProject(Box::new(NewProject {
        id: project.clone(),
        key: ProjectKey::try_from("APP".to_string()).unwrap(),
        name: "app".to_string(),
        forge: ForgeId::parse("local").unwrap(),
        remote: None,
        default_branch: None,
        kernel_project: false,
        folder: None,
        manifest: None,
    })));
    let new = NewTicket::change(
        project,
        "stuck for ever",
        vec![Criterion::Command {
            run: "true".to_string(),
            says: "it passes".to_string(),
        }],
    );
    let Reply::Created(ticket) = send(Command::CreateTicket(Box::new(new))) else {
        panic!("no ticket");
    };
    send(Command::InjectStuckHold { ticket });
    for _ in 0..4 {
        engine.tick();
    }
    assert!(engine.read(|s| s.incidents().values().any(|i| i.fingerprint == "stall")));
    engine.stop();
}

#[test]
fn replay_shows_where_a_problem_was_decided_and_saves_a_scenario() {
    let kit = Kit::empty();
    with_a_stall(&kit);
    let shown = kit.run(&["replay", "i-1"]).ok();
    assert!(shown.starts_with("Reproduced i-1 (stall): "), "{shown}");
    assert!(shown.contains("check: "), "{shown}");

    let folder = kit.dir.join("scenarios");
    let saved = kit
        .run(&["replay", "0..4", "--save", &folder.display().to_string()])
        .ok();
    assert!(saved.contains("opened i-1 (stall)"), "{saved}");
    let file = std::fs::read_dir(&folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let scenario: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(scenario["incident"], "stall");
    assert_eq!(scenario["digest"].as_str().unwrap().len(), 64);
    assert!(scenario["rows"].as_array().unwrap().len() > 10);
    // For the check by the simulation kit's own test.
    if let Ok(out) = std::env::var("CLI_SCENARIO_OUT") {
        std::fs::copy(
            &file,
            std::path::Path::new(&out).join(file.file_name().unwrap()),
        )
        .unwrap();
    }

    assert_eq!(kit.run(&["replay", "i-9"]).code, 1);
    assert_eq!(kit.run(&["replay", "nonsense"]).code, 2);
    assert_eq!(Kit::empty().run(&["replay", "i-1"]).code, 1);
}

#[test]
fn replay_says_to_stop_the_engine_first() {
    let kit = Kit::serving();
    let ran = kit.run(&["replay", "i-1"]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("mandalia stop"), "{}", ran.err);
}
