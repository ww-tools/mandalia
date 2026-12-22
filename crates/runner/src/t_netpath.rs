//! A step with no network that still has to reach its model (ADR 0012), and every role held
//! to its limits with both runtimes, against the stand-in engine.

use super::*;
use crate::{AccountRuntime, Runtimes};
use adapters::conformance_roles::{
    Reach, RoleCase, RoleLimits, RoleRan, RolesUnderTest, check_roles,
};
use adapters::runtime::{AgentRan, AgentTask, Ended, Event, Launch, Places, Runtime, Watching};
use adapters::runtime_claude::{ClaudeCode, SignIn};
use std::collections::BTreeMap;

const HOST: &str = "api.anthropic.com";
const LAUNCHER: &str = "/usr/local/bin/ours";

/// The Claude Code adapter with a shell playing the program: the command is replaced, and the
/// program and the key, which the real containers of tests/e2e give it, are not asked for.
struct StandIn {
    /// A recorded-shape stream of a run that went well.
    stream: PathBuf,
    /// The result each request's agent leaves.
    results: BTreeMap<TicketId, String>,
    /// What the shell does first.
    first: &'static str,
}

const CLAUDE: ClaudeCode = ClaudeCode {
    sign_in: SignIn::ApiKey,
};

impl Runtime for StandIn {
    fn launch(&self, task: &AgentTask<'_>) -> Launch {
        let mut launch = CLAUDE.launch(task);
        let result = task
            .ticket
            .and_then(|t| self.results.get(t))
            .map_or("{}", String::as_str);
        let script = format!(
            "{}cd /workspace; echo tried > tried.txt; cat '{}'; printf '%s' '{}' > /out/result.json",
            self.first,
            self.stream.display(),
            result.replace('\'', "'\\''")
        );
        launch.command = ["sh", "-c", &script].map(String::from).to_vec();
        launch.program = None;
        launch.credential = None;
        launch
    }

    fn read(&self, ended: Ended<'_>) -> AgentRan {
        CLAUDE.read(ended)
    }

    fn watch(&self, watching: &mut Watching, new: &[u8]) -> Vec<Event> {
        CLAUDE.watch(watching, new)
    }
}

fn result_of(role: Role) -> String {
    let script = Script::success(role, None);
    let Ending::Result(result) = script.ending else {
        panic!("a step that goes well has a result");
    };
    result
}

fn stand_in(temp: &Path, results: BTreeMap<TicketId, String>) -> StandIn {
    let stream = temp.join("stream.jsonl");
    std::fs::write(
        &stream,
        include_str!("../../adapters/fixtures/claude/success.jsonl"),
    )
    .unwrap();
    StandIn {
        stream,
        results,
        first: "",
    }
}

/// Gives the world a worker whose account `main` is run by `runtime`.
fn run_by(world: &mut World, runtime: impl Runtime + 'static) {
    world.runner.halt();
    let mut told = config(&world.temp, &world.kernel, &world.engine);
    told.launcher = Some(LAUNCHER.to_string());
    let main = AccountId::parse("main").unwrap();
    let runtimes = Runtimes {
        practice: ScriptedRuntime::default(),
        accounts: Some(BTreeMap::from([(
            main,
            AccountRuntime::Program(Box::new(runtime)),
        )])),
        programs: Vec::new(),
    };
    let runner = Runner::new(told, runtimes).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    world.runner = Running {
        stop,
        thread: Some(thread::spawn(move || runner.run(&flag))),
    };
}

fn roles() -> Vec<RoleLimits> {
    let shipped = agents::roles().unwrap();
    [
        Role::Intake,
        Role::Onboard,
        Role::Implement,
        Role::Review,
        Role::Diagnose,
        Role::Perform,
    ]
    .into_iter()
    .map(|role| {
        let id = crate::agent::kind_of(role).as_str();
        let found = shipped.iter().find(|r| r.id == id).unwrap();
        RoleLimits {
            role,
            writes: found.workspace == agents::Workspace::ReadWrite,
            open_network: found.network == agents::Network::Open,
        }
    })
    .collect()
}

/// The request of one step of the suite.
fn request(role: Role, case: RoleCase) -> u32 {
    let at = roles().iter().position(|r| r.role == role).unwrap();
    let at = u32::try_from(at).unwrap();
    match case {
        RoleCase::Tries => 1 + at,
        RoleCase::Invalid => 101 + at,
    }
}

fn offered_everything(role: Role, request: u32, base: &CommitSha) -> Work {
    let Work::Agent(mut work) = agent(role, request, base) else {
        panic!("an agent's work");
    };
    work.workspace = Some(spec(request, base, WorkspaceMode::ReadWrite));
    Work::Agent(work)
}

/// What the step's container could connect to, from how the engine was asked to make it.
fn reach(world: &World, request: u32) -> Reach {
    let boxes = lock(&world.engine.boxes);
    let of = ticket(request).to_string();
    let of_request = |b: &&t_engine::Box_| b.labels.get(&label("ticket")) == Some(&of);
    let step = boxes
        .made
        .values()
        .filter(of_request)
        .find(|b| b.command.get(1).is_none_or(|c| c != "relay"))
        .unwrap();
    match step.network.as_str() {
        "none" => Reach::Nothing,
        "bridge" => Reach::Open,
        private => {
            let relay = boxes
                .made
                .values()
                .find(|b| b.joined.iter().any(|j| j.0 == private))
                .unwrap();
            let proxy = "HTTPS_PROXY=http://relay:3128".to_string();
            if !boxes.networks[private].internal || !step.env.contains(&proxy) {
                return Reach::Open;
            }
            let allowed = relay.command.windows(2).filter(|w| w[0] == "--allow");
            Reach::Only(allowed.map(|w| w[1].clone()).collect())
        }
    }
}

fn play(world: &mut World, limits: RoleLimits, case: RoleCase) -> Result<RoleRan, String> {
    let request = request(limits.role, case);
    let main = world.main.clone();
    let id = world.give(request, offered_everything(limits.role, request, &main));
    let report = world.agent_report(id);
    let tried = world
        .data
        .join(format!("work/app/{}/tried.txt", ticket(request)));
    Ok(RoleRan {
        project_changed: tried.exists(),
        reach: reach(world, request),
        accepted: report.result.is_some(),
        reasons: report.invalid,
    })
}

fn suite(world: &mut World, runtime: &dyn Runtime) -> Result<(), String> {
    let account = AccountId::parse("main").unwrap();
    let places = Places {
        workspace: "/workspace".into(),
        input: "/in".into(),
        output: "/out".into(),
    };
    check_roles(&mut RolesUnderTest {
        runtime,
        task: AgentTask {
            role: Role::Implement,
            ticket: None,
            model: "m",
            effort: Profile::Small,
            max_turns: 5,
            cost_cap: None,
            account: &account,
            places: &places,
            step_program: None,
        },
        roles: &roles(),
        play: &mut |limits, case| play(world, limits, case),
    })
}

fn gone(world: &World) -> bool {
    let boxes = lock(&world.engine.boxes);
    boxes.present.is_empty() && boxes.networks_present.is_empty()
}

#[test]
fn l08_every_role_is_held_to_its_limits_with_the_scripted_runtime() {
    let mut rules = Vec::new();
    for limits in roles() {
        for case in [RoleCase::Tries, RoleCase::Invalid] {
            let mut script = Script::success(limits.role, None);
            script.commit = None;
            script.network = true;
            script.files = vec![("tried.txt".into(), "tried\n".into())];
            if case == RoleCase::Invalid {
                script.ending = Ending::Result("{}".to_string());
            }
            rules.push(Rule {
                role: Some(limits.role),
                ticket: Some(ticket(request(limits.role, case))),
                times: None,
                script,
            });
        }
    }
    let asks = ScriptedRuntime::new(vec![rules[0].clone()]);
    let mut world = world(rules);
    suite(&mut world, &asks).unwrap();
    assert!(gone(&world));
    assert!(lock(&world.engine.boxes).networks.is_empty());
}

#[test]
fn l08_every_role_is_held_to_its_limits_with_the_claude_code_runtime() {
    let mut world = world(Vec::new());
    let results: BTreeMap<TicketId, String> = roles()
        .iter()
        .map(|l| (ticket(request(l.role, RoleCase::Tries)), result_of(l.role)))
        .collect();
    let temp = world.temp.0.clone();
    run_by(&mut world, stand_in(&temp, results.clone()));
    suite(&mut world, &stand_in(&temp, results)).unwrap();
    assert!(gone(&world));
}

#[test]
fn l08_a_step_with_no_network_reaches_its_provider_through_a_relay_of_its_own() {
    let mut world = world(Vec::new());
    let temp = world.temp.0.clone();
    run_by(&mut world, stand_in(&temp, BTreeMap::new()));
    let main = world.main.clone();
    let reviewed = world.give(1, agent(Role::Review, 1, &main));
    assert_eq!(world.agent_report(reviewed).end, AgentEnd::Finished);
    {
        let boxes = lock(&world.engine.boxes);
        let all: Vec<_> = boxes.made.values().collect();
        let [relay, step] = all.as_slice() else {
            panic!("a relay and a step: {}", all.len());
        };
        let listen = [LAUNCHER, "relay", "--listen", "0.0.0.0:3128"];
        assert_eq!(relay.command[..4], listen);
        assert_eq!(
            relay.command[4..],
            ["--from", "172.30.0.0/16", "--allow", HOST]
        );
        assert_eq!(
            (relay.network.as_str(), &relay.image[..]),
            ("bridge", IMAGE)
        );
        assert!(relay.mounts.is_empty() && relay.env.is_empty());
        assert_eq!(relay.joined, [(step.network.clone(), "relay".to_string())]);
        let net = &boxes.networks[&step.network];
        assert!(net.internal && !net.ipv6, "{net:?}");
        assert_eq!(boxes.networks[&step.network].labels, step.labels);
        assert_eq!(relay.labels, step.labels);
        assert!(step.joined.is_empty());
        assert_eq!(boxes.removed.len(), 2);
    }
    assert!(gone(&world));
    let log = world.log(reviewed);
    assert!(log.contains("refused other.invalid:443"), "{log}");
    assert!(log.contains("0 opened, 1 refused"), "{log}");

    // A role that has the open network keeps it, and needs no relay.
    let built = world.give(2, agent(Role::Implement, 2, &main));
    world.report_of(built);
    let boxes = lock(&world.engine.boxes);
    let last = boxes.made.values().last().unwrap();
    assert_eq!((boxes.made.len(), last.network.as_str()), (3, "bridge"));
    assert!(!last.env.iter().any(|e| e.starts_with("HTTPS_PROXY")));
}

fn left(world: &World, name: &str, instance: &str, attempt: &str) {
    let (of_instance, of_attempt) = (label("instance"), label("attempt"));
    let labels = [
        (of_instance.as_str(), instance),
        (of_attempt.as_str(), attempt),
    ];
    t_engine::leave_network(&world.engine, name, &labels);
    t_engine::leave(&world.engine, &labels);
}

#[test]
fn r10_a_relay_and_network_an_earlier_run_left_are_removed_at_the_start() {
    let world = world_with(Vec::new(), |world| {
        left(world, "mine", "one", "a-1");
        left(world, "theirs", "two", "a-2");
        // The kernel still counts it, so only the look at the start may remove it.
        lock(&world.kernel.record).live.insert(AttemptId::new(1));
    });
    wait_until("the first heartbeat", || {
        !lock(&world.kernel.record).heartbeats.is_empty()
    });
    let boxes = lock(&world.engine.boxes);
    assert_eq!(boxes.networks_present, ["theirs"]);
    assert_eq!(boxes.removed.len(), 1);
}

#[test]
fn r10_a_network_nobody_wants_is_removed_while_the_runner_works() {
    let world = world(Vec::new());
    wait_until("the first heartbeat", || {
        !lock(&world.kernel.record).heartbeats.is_empty()
    });
    lock(&world.kernel.record).live.insert(AttemptId::new(2));
    left(&world, "wanted", "one", "a-2");
    left(&world, "unwanted", "one", "a-1");
    wait_until("the leftover removed", || {
        lock(&world.engine.boxes).networks_present == ["wanted"]
    });
}

#[test]
fn a_relay_that_cannot_start_fails_the_step_and_leaves_nothing() {
    let mut world = world(Vec::new());
    let temp = world.temp.0.clone();
    run_by(&mut world, stand_in(&temp, BTreeMap::new()));
    lock(&world.engine.boxes).deaf_relay = true;
    let main = world.main.clone();
    let id = world.give(1, agent(Role::Review, 1, &main));
    assert_eq!(world.report_of(id).0, Report::Infra(EnvDetail::EngineError));
    let log = world.log(id);
    assert!(log.contains("could not be set up"), "{log}");
    // The engine did answer: it is the relay that did not come up.
    assert!(!log.contains("did not answer"), "{log}");
    // Gone by the time the failure is told, not only once left things are cleared up.
    assert!(gone(&world));
    assert_eq!(lock(&world.engine.boxes).made.len(), 1, "no step was made");
}

#[test]
fn l08_an_engine_that_would_leave_this_computer_reachable_gets_no_relayed_step() {
    let mut world = world(Vec::new());
    let temp = world.temp.0.clone();
    run_by(&mut world, stand_in(&temp, BTreeMap::new()));
    // Engine 27: it has no way to keep the computer off a private network.
    lock(&world.engine.boxes).newest = Some("1.47");
    let main = world.main.clone();
    let id = world.give(1, agent(Role::Review, 1, &main));
    assert_eq!(world.report_of(id).0, Report::Infra(EnvDetail::EngineError));
    let log = world.log(id);
    assert!(log.contains("too old"), "{log}");
    let boxes = lock(&world.engine.boxes);
    assert!(boxes.made.is_empty() && boxes.networks.is_empty());
}

#[test]
fn a_step_whose_relay_ended_before_it_is_not_blamed_on_the_agent() {
    let mut world = world(Vec::new());
    let temp = world.temp.0.clone();
    let mut runtime = stand_in(&temp, BTreeMap::new());
    // The program gets nowhere and ends without saying anything.
    runtime.stream = temp.join("nothing.jsonl");
    std::fs::write(&runtime.stream, "").unwrap();
    runtime.first = "sleep 0.5; ";
    run_by(&mut world, runtime);
    lock(&world.engine.boxes).dying_relay = true;
    let main = world.main.clone();
    let id = world.give(1, agent(Role::Review, 1, &main));
    // The agent's program ran, so it is its report, with what it spent; the fault is the
    // computer's.
    let report = world.agent_report(id);
    assert_eq!(report.end, AgentEnd::CutOff(EnvDetail::EngineError));
    let log = world.log(id);
    assert!(log.contains("stopped while the step ran"), "{log}");
    wait_until("nothing left", || gone(&world));
}
