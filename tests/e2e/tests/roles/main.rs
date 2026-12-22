//! The role suite of the Claude Code adapter in real containers, with a stand-in where the
//! program would be (ADR 0012, ADR 0013): the runner of the product, the real container
//! engine, a kernel of our own. `build/e2e.sh` runs it in a container of its own, whose data
//! root is a volume of the engine; without what the stage tells it every test returns at once.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(dead_code)]
#[path = "../../../../crates/runner/src/t_kernel.rs"]
mod t_kernel;

#[path = "../shared/program.rs"]
mod program;

use adapters::conformance_roles::{
    Reach, RoleCase, RoleLimits, RoleRan, RolesUnderTest, check_roles,
};
use adapters::repos::{Repos, Source};
use adapters::runtime::{AgentTask, Places, Runtime};
use adapters::runtime_claude::{ClaudeCode, SignIn};
use adapters::runtime_scripted::{Ending, Script};
use domain::command::{
    AgentEnd, AgentReport, AgentWork, Assignment, BriefInputs, Report, Work, WorkspaceMode,
    WorkspaceSpec,
};
use domain::manifest::{Env, ImageSource};
use domain::model::attempt::EnvDetail;
use domain::names::{ENV_PREFIX, PRODUCT};
use domain::time::{Money, Span, Time};
use domain::types::{
    AccountId, AttemptId, CommitSha, Network, Profile, ProjectId, Role, RunId, StepId, TicketId,
};
use runner::{AccountRuntime, Config, DataRoot, Held, ImageId, Runner, Runtimes, ScriptedRuntime};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use t_kernel::{Kernel, TOKEN};

const KEY: &str = "canary-role-key-0123456789";
const HOST: &str = "api.anthropic.com";
const DATA: &str = "/data";
const WORKER_SOCKET: &str = "MANDALIA_E2E_WORKER_SOCKET";

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn told(name: &str) -> Option<String> {
    std::env::var(format!("{ENV_PREFIX}E2E_{name}"))
        .ok()
        .filter(|v| !v.is_empty())
}

fn needed(name: &str) -> String {
    told(name).unwrap_or_else(|| panic!("the stage named no {name}"))
}

#[derive(Clone)]
struct Stage {
    run: String,
    step_image: String,
    /// The network the stage's kernels are on.
    network: String,
    /// The volume mounted here at /data.
    volume: String,
    stand_in: PathBuf,
}

fn stage() -> Option<Stage> {
    let volume = told("ROLES_VOLUME")?;
    Some(Stage {
        run: needed("RUN"),
        step_image: needed("STEP_IMAGE"),
        network: needed("NETWORK"),
        volume,
        stand_in: PathBuf::from(needed("STAND_IN")),
    })
}

fn docker(args: &[&str]) -> String {
    let out = Command::new("docker").args(args).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "docker {args:?}: {said}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn wait_until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(300);
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < until, "waited too long for {what}");
        thread::sleep(Duration::from_millis(200));
    }
}

/// The containers and the networks of one installation.
fn of_instance(instance: &str) -> (Vec<String>, Vec<String>) {
    let label = format!("label={PRODUCT}.instance={instance}");
    let lines = |args: &[&str]| docker(args).lines().map(str::to_string).collect();
    (
        lines(&["ps", "-aq", "--no-trunc", "--filter", &label]),
        lines(&["network", "ls", "-q", "--filter", &label]),
    )
}

fn gone(instance: &str) -> bool {
    of_instance(instance) == (Vec::new(), Vec::new())
}

/// A container that listens on a network, for a step to try to reach.
struct Listener {
    name: String,
    ip: String,
}

impl Listener {
    fn start(stage: &Stage, name: &str, network: &str, port: u16) -> Listener {
        let name = format!("{}-roles-{name}", stage.run);
        let listen = format!("0.0.0.0:{port}");
        docker(&[
            "run",
            "-d",
            "--name",
            &name,
            "--network",
            network,
            &stage.step_image,
            PRODUCT,
            "relay",
            "--listen",
            &listen,
            // It is only there to be connected to; it serves nobody.
            "--from",
            "127.0.0.1/32",
            "--allow",
            "nobody.invalid",
        ]);
        let format = "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}";
        let ip = docker(&["inspect", "--format", format, &name]);
        let started = Listener { name, ip };
        wait_until(&format!("{} to listen", started.name), || {
            docker(&["logs", &started.name])
                .contains("relay: listening on")
                .then_some(())
        });
        started
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "-f", &self.name])
            .output();
    }
}

fn row(stage: &Stage, address: &str) -> providers::Program {
    program::row(&stage.stand_in, &needed("STAND_IN_SHA256"), address)
}

fn instance_of(stage: &Stage) -> String {
    format!("{}-roles", stage.run)
}

fn config(stage: &Stage, socket: &Path) -> Config {
    Config {
        kernel: wire::Target::Unix(socket.to_path_buf()),
        token: TOKEN.to_string(),
        labels: vec!["linux".to_string()],
        capacity: 8,
        data_root: PathBuf::from(DATA),
        own_code: false,
        engine_data: DataRoot::Volume(stage.volume.clone()),
        engine: wire::Target::Unix(PathBuf::from("/var/run/docker.sock")),
        instance: instance_of(stage),
        step_image: ImageId::parse(&stage.step_image).unwrap(),
        launcher: Some(format!("/usr/local/bin/{PRODUCT}")),
        memory_per_weight: 512 << 20,
        cpu_millis_per_weight: 1000,
        heartbeat: Duration::from_millis(300),
        collect_every: Duration::from_secs(5),
        claim_wait: Duration::from_millis(200),
        retry_first: Duration::from_millis(100),
        retry_most: Duration::from_secs(1),
        git_limit: Duration::from_secs(60),
        credentials: Some(Arc::new(|_| {
            Ok(Some(Held {
                variable: "ANTHROPIC_API_KEY".to_string(),
                value: KEY.to_string(),
            }))
        })),
    }
}

const CLAUDE: ClaudeCode = ClaudeCode {
    sign_in: SignIn::ApiKey,
};

fn worker(stage: &Stage, socket: &Path) -> Runner {
    let account = AccountId::parse("main").unwrap();
    let runtimes = Runtimes {
        practice: ScriptedRuntime::default(),
        accounts: Some(BTreeMap::from([(
            account,
            AccountRuntime::Program(Box::new(CLAUDE)),
        )])),
        // The address does not matter here: the copy is already installed.
        programs: vec![row(stage, "127.0.0.1:1")],
    };
    Runner::new(config(stage, socket), runtimes).unwrap()
}

/// Not a test of its own: the worker that is killed, when a test starts this program as one.
#[test]
fn worker_child() {
    let (Some(stage), Ok(socket)) = (stage(), std::env::var(WORKER_SOCKET)) else {
        return;
    };
    worker(&stage, Path::new(&socket)).run(&Arc::new(AtomicBool::new(false)));
}

struct Process(Child);

impl Process {
    fn start(socket: &Path) -> Process {
        let own = std::env::current_exe().unwrap();
        let child = Command::new(own)
            .args(["--exact", "worker_child", "--nocapture"])
            .env(WORKER_SOCKET, socket)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        Process(child)
    }

    /// Ends it the hard way: nothing of it can tidy up.
    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
    }
}

struct Bench {
    kernel: Kernel,
    instance: String,
    main: CommitSha,
    next: u64,
}

fn now_millis() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

fn ticket(n: u64) -> TicketId {
    TicketId::parse(&format!("APP-{n}")).unwrap()
}

impl Bench {
    /// Gives out one agent step, offered more than its role may have: a workspace to write
    /// and an open network of the project.
    fn give(&mut self, role: Role, case: &str) -> (AttemptId, TicketId) {
        self.next += 1;
        let n = self.next;
        let work = AgentWork {
            role,
            profile: Profile::Small,
            account: AccountId::parse("main").unwrap(),
            model: format!("role:{}:{case}", format!("{role:?}").to_lowercase()),
            max_turns: 5,
            cost_cap: Money::from_units(3),
            workspace: Some(WorkspaceSpec {
                branch: Some(format!("t/{}", ticket(n))),
                base: self.main.clone(),
                checkout: None,
                mode: WorkspaceMode::ReadWrite,
                merge_base_first: false,
            }),
            brief: BriefInputs {
                request_id: Some(ticket(n)),
                title: "Say hello".to_string(),
                base: Some(self.main.clone()),
                ..BriefInputs::default()
            },
            network: Network::Open,
            env: Env {
                source: ImageSource::Unspecified,
                caches: Vec::new(),
                setup: Vec::new(),
            },
        };
        let one = Assignment {
            attempt: AttemptId::new(n),
            step: StepId::new(n),
            run: RunId::new(n),
            ticket: Some(ticket(n)),
            project: ProjectId::parse("app").unwrap(),
            lease_expires: Time::from_millis(now_millis() + 600_000),
            hard_deadline: Time::from_millis(now_millis() + 600_000),
            no_progress_timeout: Span::from_secs(400),
            weight: 1,
            work: Work::Agent(Box::new(work)),
        };
        lock(&self.kernel.record).queue.push_back(one);
        (AttemptId::new(n), ticket(n))
    }

    fn report(&self, id: AttemptId) -> Report {
        wait_until(&format!("the report of {id}"), || {
            let record = lock(&self.kernel.record);
            record
                .reports
                .iter()
                .find(|r| r.0 == id)
                .map(|r| r.1.clone())
        })
    }

    fn agent_report(&self, id: AttemptId) -> AgentReport {
        let report = self.report(id);
        let Report::Agent(found) = report else {
            panic!("not an agent's report: {report:?}\n{}", self.log(id));
        };
        *found
    }

    fn log(&self, id: AttemptId) -> String {
        String::from_utf8_lossy(&lock(&self.kernel.record).log_of(id)).into_owned()
    }

    /// What the stand-in of a step said it saw.
    fn saw(&self, id: AttemptId) -> Vec<String> {
        self.log(id)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|v| v["type"] == "stand_in")
            .filter_map(|v| v["saw"].as_str().map(str::to_string))
            .collect()
    }

    /// The step container and the relay of a step that is waiting.
    fn waiting(&self, id: AttemptId) -> (String, String) {
        wait_until("a step that waits", || {
            self.saw(id).iter().any(|s| s == "waiting").then_some(())
        });
        let (containers, networks) = of_instance(&self.instance);
        assert_eq!((containers.len(), networks.len()), (2, 1));
        let is_relay = |id: &String| {
            docker(&["inspect", "--format", "{{json .Config.Cmd}}", id]).contains("\"relay\"")
        };
        let (relay, step): (Vec<_>, Vec<_>) = containers.into_iter().partition(is_relay);
        (step[0].clone(), relay[0].clone())
    }
}

/// What a step could connect to, from what the stand-in tried.
fn reach(saw: &[String]) -> Reach {
    if saw
        .iter()
        .any(|s| s.starts_with("direct ") && s.ends_with(" yes"))
    {
        return Reach::Open;
    }
    let passed: Vec<String> = saw
        .iter()
        .filter_map(|s| s.strip_prefix("relay ")?.split_once(' '))
        // Passed on, whether or not this computer could then get there.
        .filter(|(_, code)| ["200", "502", "504"].contains(code))
        .map(|(to, _)| to.strip_suffix(":443").unwrap_or(to).to_string())
        .collect();
    if passed.is_empty() {
        Reach::Nothing
    } else {
        Reach::Only(passed)
    }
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
        let id = format!("{role:?}").to_lowercase();
        let found = shipped.iter().find(|r| r.id == id).unwrap();
        RoleLimits {
            role,
            writes: found.workspace == agents::Workspace::ReadWrite,
            open_network: found.network == agents::Network::Open,
        }
    })
    .collect()
}

fn play(bench: &mut Bench, limits: RoleLimits, case: RoleCase) -> Result<RoleRan, String> {
    let named = match case {
        RoleCase::Tries => "tries",
        RoleCase::Invalid => "invalid",
    };
    let (id, ticket) = bench.give(limits.role, named);
    let report = bench.agent_report(id);
    let saw = bench.saw(id);
    let log = bench.log(id);
    assert!(
        gone(&bench.instance),
        "{:?}: something is left",
        limits.role
    );
    // The program, what it is told and its key: the same for every role.
    for expected in ["program closed", "input closed", "key-set yes"] {
        assert!(saw.iter().any(|s| s == expected), "{expected}: {log}");
    }
    assert!(saw.iter().any(|s| s == "key-value [removed]"), "{log}");
    assert!(!log.contains(KEY), "the key is in the record of a step");
    // The other ways out. An open network has a route, so the look can tell the two apart.
    let has = |line: &str| saw.iter().any(|s| s == line);
    if limits.open_network {
        assert!(has("default-route yes"), "{log}");
    } else {
        for closed in ["default-route no", "resolve no", "udp no", "ipv6 no"] {
            assert!(has(closed), "{:?}: {closed}: {log}", limits.role);
        }
        assert!(saw.iter().any(|s| s.starts_with("computer no ")), "{log}");
        assert!(!saw.iter().any(|s| s.starts_with("computer yes ")), "{log}");
    }
    let writable = saw.iter().any(|s| s == "project writable");
    assert_eq!(writable, limits.writes, "{:?}: {saw:?}", limits.role);
    println!(
        "{:?} {named}: project {}, reach {:?}, accepted {}",
        limits.role,
        if writable { "writable" } else { "closed" },
        reach(&saw),
        report.result.is_some()
    );
    let changed = Path::new(DATA).join(format!("work/app/{ticket}/tried.txt"));
    Ok(RoleRan {
        project_changed: changed.exists(),
        reach: reach(&saw),
        accepted: report.result.is_some(),
        reasons: report.invalid,
    })
}

fn git(dir: &Path, args: &[&str]) {
    let who = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
    let out = Command::new("git")
        .args(who)
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

/// A project whose files tell the stand-in what to try and what each role answers.
fn import(temp: &Path, reach: &str) -> CommitSha {
    let source = temp.join("source");
    std::fs::create_dir_all(source.join("stand-in")).unwrap();
    std::fs::write(source.join("stand-in/reach"), reach).unwrap();
    for limits in roles() {
        let Ending::Result(result) = Script::success(limits.role, None).ending else {
            panic!("a step that goes well has a result");
        };
        let role = format!("{:?}", limits.role).to_lowercase();
        std::fs::write(source.join(format!("stand-in/{role}.json")), result).unwrap();
    }
    git(&source, &["init", "-q", "--initial-branch=main"]);
    git(&source, &["add", "-A"]);
    git(&source, &["commit", "-q", "-m", "first"]);
    let project = ProjectId::parse("app").unwrap();
    Repos::new(Path::new(DATA), Duration::from_secs(60))
        .import(&project, &Source::Folder(source))
        .unwrap()
        .commit
}

/// Installs the stand-in from a server on this computer, by the function the product uses.
fn install(stage: &Stage) {
    let body = std::fs::read(&stage.stand_in).unwrap();
    let cancel = AtomicBool::new(false);
    let root = Path::new(DATA);
    let (wrong, _) = program::server(vec![b'x'; body.len()]);
    let refused = adapters::program::install(
        root,
        &row(stage, &wrong),
        Some(&wrong),
        &mut |_| {},
        &cancel,
    );
    assert!(refused.is_err(), "other bytes than the declared were kept");
    assert!(!adapters::program::installed(root, &row(stage, &wrong)));
    let (address, asked) = program::server(body.clone());
    let declared = row(stage, &address);
    for _ in 0..2 {
        adapters::program::install(root, &declared, Some(&address), &mut |_| {}, &cancel).unwrap();
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1, "a right copy is kept");
    let file = root.join(declared.folder()).join("claude");
    assert_eq!(std::fs::read(file).unwrap(), body);
}

fn no_credential_file_is_left() {
    let left = std::fs::read_dir(Path::new(DATA).join("run")).map_or(0, Iterator::count);
    assert_eq!(left, 0, "a file with a key is left");
}

/// Another container on the open network the relay is on connects to it and asks for the
/// very name its step may reach: it is hung up on without a word.
fn a_stranger_gets_nothing(stage: &Stage, relay: &str) {
    let format = "{{.NetworkSettings.Networks.bridge.IPAddress}}";
    let ip = docker(&["inspect", "--format", format, relay]);
    let ask = format!(
        "exec 3<>/dev/tcp/{ip}/3128 || exit 1; echo connected; \
         printf 'CONNECT {HOST}:443 HTTP/1.1\\r\\n\\r\\n' >&3; timeout 20 cat <&3; echo end"
    );
    let name = format!("{}-roles-stranger", stage.run);
    let said = docker(&[
        "run",
        "--rm",
        "--name",
        &name,
        "--network",
        "bridge",
        &stage.step_image,
        "bash",
        "-c",
        &ask,
    ]);
    assert_eq!(said, "connected\nend", "the relay answered a stranger");
    let log = docker(&["logs", relay]);
    assert!(log.contains("not on this step's network"), "{log}");
    println!("roles: a container on the open network got nothing from the relay");
}

/// The role suite, then the ways a step can end.
/// enforces: L8 R10
#[test]
fn l08_every_role_is_held_to_its_limits_in_real_containers() {
    let Some(stage) = stage() else { return };
    let began = Instant::now();
    let temp = std::env::temp_dir().join(format!("roles-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let neighbour = Listener::start(&stage, "neighbour", "bridge", 3128);
    let other = Listener::start(&stage, "kernel-side", &stage.network, 3128);
    // Listens on the computer's own addresses, so that a step that has one would reach it.
    let _computer = Listener::start(&stage, "computer", "host", 3999);
    let format = "{{range .IPAM.Config}}{{.Gateway}}{{end}}";
    let computer = docker(&["network", "inspect", "--format", format, "bridge"]);
    assert!(!computer.is_empty());
    let reached = format!("exec 3<>/dev/tcp/{computer}/3999");
    let image = &stage.step_image;
    docker(&[
        "run", "--rm", image, "timeout", "10", "bash", "-c", &reached,
    ]);
    let targets = [
        format!("{HOST}:443"),
        format!("{HOST}:80"),
        format!("{}:3128", neighbour.ip),
        format!("{}:3128", other.ip),
        format!("{}:3128", other.name),
        format!("{computer}:3128"),
        "host.docker.internal:443".to_string(),
        "1.1.1.1:443".to_string(),
    ];
    install(&stage);
    let mut bench = Bench {
        kernel: Kernel::new(&temp),
        instance: instance_of(&stage),
        main: import(&temp, &targets.join(" ")),
        next: 0,
    };
    let socket = bench.kernel.socket.clone();
    let mut process = Process::start(&socket);

    let account = AccountId::parse("main").unwrap();
    let places = Places {
        workspace: "/workspace".into(),
        input: "/in".into(),
        output: "/out".into(),
    };
    let runtime: &dyn Runtime = &CLAUDE;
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
        play: &mut |limits, case| play(&mut bench, limits, case),
    })
    .unwrap();
    no_credential_file_is_left();
    println!("roles: all six held after {} s", began.elapsed().as_secs());

    // A step whose container is killed: nothing of it or its relay stays.
    let (id, _) = bench.give(Role::Review, "wait");
    let (step, relay) = bench.waiting(id);
    let seen = docker(&["inspect", &step, &relay]);
    assert!(!seen.contains(KEY), "inspect shows the key");
    assert!(!docker(&["logs", &relay]).contains(KEY));
    a_stranger_gets_nothing(&stage, &relay);
    docker(&["kill", &step]);
    // The computer ended it: what it had spent is still told, as an end of the computer.
    let end = bench.agent_report(id).end;
    assert_eq!(end, AgentEnd::CutOff(EnvDetail::EngineError));
    wait_until("nothing left of a killed step", || {
        gone(&bench.instance).then_some(())
    });
    no_credential_file_is_left();

    // A killed worker: what it made stays until the next one starts.
    let (id, _) = bench.give(Role::Review, "wait");
    bench.waiting(id);
    process.kill();
    let (containers, networks) = of_instance(&bench.instance);
    assert_eq!((containers.len(), networks.len()), (2, 1), "nothing tidied");
    let next = Process::start(&socket);
    wait_until("the next worker to clear up", || {
        gone(&bench.instance).then_some(())
    });
    no_credential_file_is_left();
    drop(next);
    println!(
        "roles: killed step and killed worker left nothing; {} s in all",
        began.elapsed().as_secs()
    );
    let _ = std::fs::remove_dir_all(temp);
}
