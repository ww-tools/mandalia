//! The whole loop against the two stand-ins and real git in temporary folders.

use crate::t_engine::{self, Engine};
use crate::t_kernel::{Kernel, TOKEN};
use crate::{Config, DataRoot, ImageId, Runner, lock};
use adapters::repos::{Repos, Source};
use adapters::runtime_scripted::{Ending, Rule, Script, ScriptedRuntime};
use domain::command::{
    AgentEnd, AgentReport, AgentWork, Assignment, BriefInputs, CommandWork, MergeReport, MergeWork,
    OutputFile, Report, VerifyWork, Work, WorkspaceMode, WorkspaceSpec,
};
use domain::manifest::{Env, Gate, GateNetwork, ImageSource};
use domain::model::attempt::EnvDetail;
use domain::output::{AgentOutput, Criterion};
use domain::time::{Span, Time};
use domain::types::{
    AccountId, AttemptId, BlobHash, CommitSha, GateId, GateStage, Network, Profile, ProjectId,
    Role, RunId, StepId, TicketId,
};
use domain::verify_plan::{
    GateDef, GateRun, KnownGate, Side, VerifyClass, VerifyFacts, VerifyFlags, VerifyInput, classify,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const IMAGE: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// Runs every test file and writes a report of them.
const CHECKS: &str = r#"#!/bin/sh
fail=0
mkdir -p report
{
  echo '<testsuite>'
  for t in tests/*_test.sh; do
    [ -f "$t" ] || continue
    if sh "$t"; then
      echo "<testcase classname=\"sh\" name=\"$t\" file=\"$t\"/>"
    else
      echo "<testcase classname=\"sh\" name=\"$t\" file=\"$t\"><failure/></testcase>"
      fail=1
    fi
  done
  echo '</testsuite>'
} > report/tests.xml
exit $fail
"#;

fn label(name: &str) -> String {
    format!("{}.{name}", domain::names::PRODUCT)
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("runner-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "safe.directory=*",
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@localhost",
        ])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn project() -> ProjectId {
    ProjectId::parse("app").unwrap()
}

fn ticket(n: u32) -> TicketId {
    TicketId::parse(&format!("APP-{n}")).unwrap()
}

struct Running {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn halt(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

struct World {
    runner: Running,
    kernel: Kernel,
    engine: Engine,
    data: PathBuf,
    main: CommitSha,
    next: u64,
    temp: Temp,
}

impl Drop for World {
    fn drop(&mut self) {
        self.runner.halt();
    }
}

fn config(temp: &Temp, kernel: &Kernel, engine: &Engine) -> Config {
    Config {
        kernel: wire::Target::Unix(kernel.socket.clone()),
        token: TOKEN.to_string(),
        labels: vec!["linux".to_string()],
        capacity: 8,
        data_root: temp.0.join("data"),
        own_code: false,
        engine_data: DataRoot::HostFolder(temp.0.join("data").display().to_string()),
        engine: wire::Target::Unix(engine.socket.clone()),
        instance: "one".to_string(),
        step_image: ImageId::parse(IMAGE).unwrap(),
        launcher: None,
        memory_per_weight: 512 << 20,
        cpu_millis_per_weight: 1000,
        heartbeat: Duration::from_millis(100),
        collect_every: Duration::from_millis(400),
        claim_wait: Duration::from_millis(100),
        retry_first: Duration::from_millis(30),
        retry_most: Duration::from_millis(200),
        git_limit: Duration::from_secs(60),
    }
}

fn start(config: Config, rules: Vec<Rule>) -> Running {
    let runner = Runner::new(config, ScriptedRuntime::new(rules)).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    Running {
        stop,
        thread: Some(thread::spawn(move || runner.run(&flag))),
    }
}

/// A project imported into a fresh data root, with nothing running yet.
fn world_with(rules: Vec<Rule>, before: impl FnOnce(&World)) -> World {
    let temp = Temp::new();
    let source = temp.0.join("source");
    std::fs::create_dir_all(&source).unwrap();
    git(
        &source,
        &["init", "-q", "--initial-branch=main", "--template="],
    );
    std::fs::write(source.join("check.sh"), CHECKS).unwrap();
    std::fs::write(source.join(".gitignore"), "report/\n").unwrap();
    git(&source, &["add", "-A"]);
    git(&source, &["commit", "-q", "-m", "first"]);
    let data = temp.0.join("data");
    let repos = Repos::new(&data, Duration::from_secs(60));
    let main = repos
        .import(&project(), &Source::Folder(source))
        .unwrap()
        .commit;
    let kernel = Kernel::new(&temp.0);
    let engine = t_engine::serve(&temp.0);
    let mut world = World {
        runner: Running {
            stop: Arc::default(),
            thread: None,
        },
        kernel,
        engine,
        data,
        main,
        next: 0,
        temp,
    };
    before(&world);
    world.runner = start(config(&world.temp, &world.kernel, &world.engine), rules);
    world
}

fn world(rules: Vec<Rule>) -> World {
    world_with(rules, |_| {})
}

fn now_millis() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

fn env() -> Env {
    Env {
        source: ImageSource::Unspecified,
        caches: Vec::new(),
        setup: Vec::new(),
    }
}

fn assignment(n: u64, request: u32, work: Work) -> Assignment {
    Assignment {
        attempt: AttemptId::new(n),
        step: StepId::new(n),
        run: RunId::new(n),
        ticket: Some(ticket(request)),
        project: project(),
        lease_expires: Time::from_millis(now_millis() + 60_000),
        hard_deadline: Time::from_millis(now_millis() + 60_000),
        no_progress_timeout: Span::from_secs(30),
        weight: 1,
        work,
    }
}

fn spec(request: u32, base: &CommitSha, mode: WorkspaceMode) -> WorkspaceSpec {
    WorkspaceSpec {
        branch: format!("t/{}", ticket(request)),
        base: base.clone(),
        checkout: None,
        mode,
        merge_base_first: false,
    }
}

fn agent(role: Role, request: u32, base: &CommitSha) -> Work {
    let mode = if role == Role::Implement {
        WorkspaceMode::ReadWrite
    } else {
        WorkspaceMode::ReadOnly
    };
    Work::Agent(Box::new(AgentWork {
        role,
        profile: Profile::Small,
        account: AccountId::parse("main").unwrap(),
        model: "m".to_string(),
        max_turns: 5,
        workspace: Some(spec(request, base, mode)),
        brief: BriefInputs {
            request_id: Some(ticket(request)),
            title: "Say hello".to_string(),
            base: Some(base.clone()),
            ..BriefInputs::default()
        },
        network: Network::Open,
        env: env(),
    }))
}

fn command(run: &str, outputs: &[&str]) -> Work {
    Work::Command(Box::new(CommandWork {
        run: run.to_string(),
        env: env(),
        network: Network::None,
        inputs: Vec::new(),
        outputs: outputs.iter().map(ToString::to_string).collect(),
        workspace: None,
    }))
}

fn gates(run: &str) -> VerifyInput {
    let gate = Gate {
        id: GateId::parse("tests").unwrap(),
        stage: GateStage::Fast,
        run: run.to_string(),
        timeout: Span::from_secs(60),
        junit: Some("report/tests.xml".to_string()),
        network: GateNetwork::None,
    };
    VerifyInput {
        gates: vec![GateDef {
            config: gate.config_hash(&env()),
            gate,
        }],
        criteria: Vec::new(),
        flags: VerifyFlags {
            new_tests_must_fail_on_base: true,
            min_coverage: None,
        },
        known: Vec::new(),
    }
}

fn verify(request: u32, base: &CommitSha, input: VerifyInput) -> Work {
    Work::Verify(Box::new(VerifyWork {
        workspace: spec(request, base, WorkspaceMode::ReadOnly),
        env: env(),
        input,
    }))
}

/// An implement rule: what the agent writes.
fn writes(request: u32, files: &[(&str, &str)]) -> Rule {
    let done = r#"{"outcome":"done","summary":"done","plain_summary":"It says hello."}"#;
    Rule {
        role: Some(Role::Implement),
        ticket: Some(ticket(request)),
        times: None,
        script: Script {
            wait_seconds: 0,
            cost_micros: 0,
            // This builder's script asks for a network, so that the role decides.
            network: true,
            files: files
                .iter()
                .map(|(p, c)| ((*p).to_string(), (*c).to_string()))
                .collect(),
            commit: Some("the change".to_string()),
            outputs: Vec::new(),
            ending: Ending::Result(done.to_string()),
        },
    }
}

fn hangs() -> Vec<Rule> {
    vec![Rule {
        role: None,
        ticket: None,
        times: None,
        script: Script::ending(Ending::Hang),
    }]
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(40);
    while !done() {
        assert!(Instant::now() < until, "waited too long for: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

impl World {
    fn give(&mut self, request: u32, work: Work) -> AttemptId {
        self.next += 1;
        let one = assignment(self.next, request, work);
        let id = one.attempt;
        lock(&self.kernel.record).queue.push_back(one);
        id
    }

    fn report_of(&self, id: AttemptId) -> (Report, Vec<(String, Vec<u8>)>) {
        wait_until(&format!("the report of {id}"), || {
            lock(&self.kernel.record).reports.iter().any(|r| r.0 == id)
        });
        let record = lock(&self.kernel.record);
        let found = record.reports.iter().find(|r| r.0 == id).unwrap();
        (found.1.clone(), found.2.clone())
    }

    fn agent_report(&self, id: AttemptId) -> AgentReport {
        let report = self.report_of(id).0;
        let Report::Agent(found) = report else {
            panic!("not an agent's report: {report:?}");
        };
        *found
    }

    fn facts(&self, id: AttemptId) -> VerifyFacts {
        let report = self.report_of(id).0;
        let Report::Verify(found) = report else {
            panic!("not the facts of a check: {report:?}");
        };
        found
    }

    fn log(&self, id: AttemptId) -> String {
        String::from_utf8_lossy(&lock(&self.kernel.record).log_of(id)).into_owned()
    }

    fn running(&self) -> usize {
        let boxes = lock(&self.engine.boxes);
        boxes.made.values().filter(|b| b.running).count()
    }

    fn killed(&self) -> usize {
        lock(&self.engine.boxes).killed.len()
    }
}

#[test]
fn a_scripted_change_is_implemented_reviewed_checked_and_its_candidate_built() {
    let files = [
        ("hello.txt", "hello\n"),
        ("tests/hello_test.sh", "test -f hello.txt\n"),
    ];
    let mut world = world(vec![writes(1, &files)]);
    let main = world.main.clone();

    let built = world.give(1, agent(Role::Implement, 1, &main));
    let report = world.agent_report(built);
    assert_eq!(report.end, AgentEnd::Finished);
    assert!(report.invalid.is_empty(), "{:?}", report.invalid);
    assert!(matches!(report.result, Some(AgentOutput::Implement(_))));
    let head = report.head.unwrap();
    assert_eq!(head.base, main);
    assert_ne!(head.sha, main);

    let checked = world.give(1, verify(1, &main, gates("sh check.sh")));
    let facts = world.facts(checked);
    assert_eq!(classify(&facts), VerifyClass::Pass, "{facts:?}");
    let diff = facts.diff.as_ref().unwrap();
    assert_eq!(diff.changed_tests[0].as_str(), "tests/hello_test.sh");
    let new = facts.new_tests.unwrap();
    assert_eq!(new.tests, new.failing_on_base);

    let reviewed = world.give(1, agent(Role::Review, 1, &main));
    let review = world.agent_report(reviewed);
    assert!(matches!(review.result, Some(AgentOutput::Review(_))));
    assert_eq!(review.head, None);

    let merge = world.give(
        1,
        Work::MergeCandidate(Box::new(MergeWork {
            branch: "t/APP-1".to_string(),
            onto: main.clone(),
            env: env(),
            input: gates("sh check.sh"),
        })),
    );
    let Report::MergeCandidate(MergeReport::Candidate {
        commit,
        tree,
        base,
        facts,
    }) = world.report_of(merge).0
    else {
        panic!("no candidate");
    };
    assert_eq!(base, main);
    assert_eq!(tree, head.tree);
    assert_ne!(commit, main);
    assert_eq!(classify(&facts), VerifyClass::Pass);
    assert!(world.log(checked).contains("Running the check tests"));
    // Every container that ran to its end is gone again.
    assert!(lock(&world.engine.boxes).present.is_empty());
}

#[test]
fn l08_a_role_that_only_reads_gets_a_read_only_project_and_no_network() {
    let mut world = world(vec![writes(1, &[("a", "a\n")])]);
    let main = world.main.clone();
    let built = world.give(1, agent(Role::Implement, 1, &main));
    world.report_of(built);
    let reviewed = world.give(1, agent(Role::Review, 1, &main));
    world.report_of(reviewed);
    let boxes = lock(&world.engine.boxes);
    let seen: Vec<(String, bool, bool)> = boxes
        .made
        .values()
        .map(|b| {
            let of = |to: &str| b.mounts.iter().find(|m| m.0 == to).unwrap().2;
            (b.network.clone(), of("/workspace"), of("/in"))
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("bridge".to_string(), false, true),
            ("none".to_string(), true, true)
        ]
    );
}

#[test]
fn a_change_that_does_not_fit_is_a_conflict_and_a_broken_base_is_seen_as_one() {
    let mut world = world(vec![writes(1, &[("check.sh", "exit 1 # mine\n")])]);
    let main = world.main.clone();
    let built = world.give(1, agent(Role::Implement, 1, &main));
    world.report_of(built);
    // A check that fails with or without the change is the base's.
    let checked = world.give(1, verify(1, &main, gates("echo broken; false")));
    let facts = world.facts(checked);
    assert!(
        matches!(classify(&facts), VerifyClass::BaseBroken { .. }),
        "{facts:?}"
    );
    // Main moves on the same line the change wrote.
    let bare = world.data.join("repos/app.git");
    let other = world.temp.0.join("other");
    git(
        &world.temp.0,
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    std::fs::write(other.join("check.sh"), "exit 0 # theirs\n").unwrap();
    git(&other, &["commit", "-q", "-a", "-m", "theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    let onto = CommitSha::parse(&git(&other, &["rev-parse", "HEAD"])).unwrap();
    let merge = world.give(
        1,
        Work::MergeCandidate(Box::new(MergeWork {
            branch: "t/APP-1".to_string(),
            onto,
            env: env(),
            input: gates("true"),
        })),
    );
    assert_eq!(
        world.report_of(merge).0,
        Report::MergeCandidate(MergeReport::Conflict)
    );
}

#[test]
fn a_test_criterion_and_coverage_are_looked_at_and_setup_has_the_network() {
    let files = [
        ("hello.txt", "hello\n"),
        ("tests/hello_test.sh", "test -f hello.txt\n"),
    ];
    let mut world = world(vec![writes(1, &files)]);
    let main = world.main.clone();
    let built = world.give(1, agent(Role::Implement, 1, &main));
    world.report_of(built);
    let mut input = gates("sh check.sh");
    input.criteria = vec![
        Criterion::Command {
            run: "test -f hello.txt".to_string(),
            says: "There is a greeting.".to_string(),
        },
        Criterion::Test {
            selector: "tests/hello_test.sh".to_string(),
            says: "The greeting is tested.".to_string(),
        },
    ];
    input.flags.min_coverage = Some(50);
    let mut work = verify(1, &main, input);
    if let Work::Verify(w) = &mut work {
        w.env.setup = vec!["echo fetching".to_string()];
    }
    let checked = world.give(1, work);
    let facts = world.facts(checked);
    assert!(
        facts
            .criteria
            .iter()
            .all(|c| c.on_head.as_ref().unwrap().pass)
    );
    assert!(!facts.criteria[1].on_base.as_ref().unwrap().pass);
    assert_eq!(facts.coverage.unwrap().percent, 0);
    let boxes = lock(&world.engine.boxes);
    for one in boxes.made.values().skip(1) {
        let fetches = one.command[2].contains("fetching");
        assert_eq!(one.network == "bridge", fetches, "{:?}", one.command);
    }
}

#[test]
fn r01_a_hung_step_with_no_output_is_stopped_and_counts_as_the_computers_failure() {
    let mut world = world(hangs());
    let main = world.main.clone();
    let id = {
        let mut one = assignment(100, 1, agent(Role::Implement, 1, &main));
        one.no_progress_timeout = Span::from_millis(600);
        lock(&world.kernel.record).queue.push_back(one.clone());
        one.attempt
    };
    assert_eq!(
        world.agent_report(id).end,
        AgentEnd::TimedOut { no_progress: true }
    );
    let mut one = assignment(101, 2, command("sleep 600", &[]));
    one.no_progress_timeout = Span::from_millis(600);
    lock(&world.kernel.record).queue.push_back(one.clone());
    assert_eq!(
        world.report_of(one.attempt).0,
        Report::Infra(EnvDetail::TimeoutInfra)
    );
    assert_eq!((world.killed(), world.running()), (2, 0));
    world.next = 200;
    let after = world.give(3, command("true", &[]));
    assert!(matches!(
        world.report_of(after).0,
        Report::Command { exit_code: 0, .. }
    ));
}

#[test]
fn l30_output_and_changed_files_are_progress_and_the_hard_deadline_still_holds() {
    let world = world(Vec::new());
    let quiet = "for i in 1 2 3 4 5 6 7 8; do sleep 0.3; echo . >> \"$OUT/x\"; echo $i; done";
    let mut printing = assignment(1, 1, command(quiet, &["x"]));
    printing.no_progress_timeout = Span::from_millis(1200);
    let mut silent = assignment(
        2,
        2,
        command("for i in $(seq 8); do sleep 0.3; echo . > f$i; done", &[]),
    );
    if let Work::Command(w) = &mut silent.work {
        w.workspace = Some(spec(2, &world.main, WorkspaceMode::ReadWrite));
    }
    silent.no_progress_timeout = Span::from_millis(1200);
    let mut endless = assignment(
        3,
        3,
        command("while true; do echo on; sleep 0.1; done", &[]),
    );
    endless.hard_deadline = Time::from_millis(now_millis() + 2000);
    {
        let mut record = lock(&world.kernel.record);
        record.queue.extend([printing, silent, endless]);
    }
    for id in [1, 2] {
        let report = world.report_of(AttemptId::new(id)).0;
        assert!(
            matches!(report, Report::Command { exit_code: 0, .. }),
            "{id}: {report:?}"
        );
    }
    assert_eq!(
        world.report_of(AttemptId::new(3)).0,
        Report::Infra(EnvDetail::TimeoutInfra)
    );
    let record = lock(&world.kernel.record);
    let changed = record.heartbeats.iter().any(|h| {
        h["progress"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["attempt"] == "a-2" && p["workspace_changed"].is_i64())
    });
    assert!(changed, "the workspace marker was never sent");
}

#[test]
fn r11_cancelling_one_of_four_running_steps_stops_exactly_one_container() {
    let mut world = world(Vec::new());
    let ids: Vec<AttemptId> = (1..=4)
        .map(|n| world.give(n, command("sleep 600", &[])))
        .collect();
    wait_until("four running", || world.running() == 4);
    lock(&world.kernel.record).cancel.insert(ids[1]);
    wait_until("one stopped", || world.running() == 3);
    thread::sleep(Duration::from_millis(600));
    assert_eq!((world.running(), world.killed()), (3, 1));
    let boxes = lock(&world.engine.boxes);
    let dead = &boxes.made[&boxes.killed[0]];
    assert_eq!(dead.labels[&label("attempt")], "a-2");
    drop(boxes);
    assert!(lock(&world.kernel.record).reports.is_empty());
}

#[test]
fn the_kernel_restarts_mid_step_and_the_result_arrives_once_with_a_whole_log() {
    let mut world = world(Vec::new());
    let go = world.temp.0.join("go");
    let script = format!(
        "echo one; printf 'half '; while [ ! -f {} ]; do sleep 0.05; done; echo line; echo three",
        go.display()
    );
    let id = world.give(1, command(&script, &[]));
    wait_until("the first bytes", || world.log(id).contains("half"));
    world.kernel.go_away();
    thread::sleep(Duration::from_millis(400));
    assert_eq!(world.running(), 1);
    std::fs::write(&go, "").unwrap();
    thread::sleep(Duration::from_millis(400));
    world.kernel.come_back();
    world.report_of(id);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(world.log(id), "one\nhalf line\nthree\n");
    let record = lock(&world.kernel.record);
    assert_eq!((record.reports.len(), record.refused.len()), (1, 0));
    assert_eq!(world.killed(), 0);
}

#[test]
fn l05_a_second_delivery_of_the_same_work_changes_nothing() {
    let mut world = world(Vec::new());
    lock(&world.kernel.record).twice = true;
    let id = world.give(1, command("sleep 0.5; echo ran", &[]));
    world.report_of(id);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(lock(&world.engine.boxes).made.len(), 1);
    assert_eq!(lock(&world.kernel.record).reports.len(), 1);
    assert_eq!(world.log(id), "ran\n");
}

#[test]
fn l05_a_report_whose_answer_was_lost_is_sent_again_and_refused_as_late() {
    let mut world = world(Vec::new());
    lock(&world.kernel.record).lose_answer = true;
    let id = world.give(1, command("true", &[]));
    wait_until("the second send", || {
        lock(&world.kernel.record).refused.contains(&id)
    });
    wait_until("the record removed", || {
        !world.data.join("spool").join(id.to_string()).exists()
    });
    assert_eq!(lock(&world.kernel.record).reports.len(), 1);
}

#[test]
fn a_report_that_could_not_be_delivered_is_kept_and_sent_by_the_next_runner() {
    let mut world = world(Vec::new());
    let go = world.temp.0.join("go");
    let script = format!(
        "while [ ! -f {} ]; do sleep 0.05; done; echo made > \"$OUT/f\"; echo done",
        go.display()
    );
    let id = world.give(1, command(&script, &["f"]));
    wait_until("running", || world.running() == 1);
    world.kernel.go_away();
    std::fs::write(&go, "").unwrap();
    let kept = world
        .data
        .join("spool")
        .join(id.to_string())
        .join("report.json");
    wait_until("the kept report", || kept.is_file());
    world.runner.halt();
    assert!(kept.is_file());
    world.kernel.come_back();
    world.runner = start(
        config(&world.temp, &world.kernel, &world.engine),
        Vec::new(),
    );
    let (_, files) = world.report_of(id);
    assert_eq!(files, [("f".to_string(), b"made\n".to_vec())]);
    assert_eq!(world.log(id), "done\n");
    wait_until("the record removed", || !kept.exists());
}

#[test]
fn r10_only_this_installations_unwanted_containers_are_removed() {
    let world = world(Vec::new());
    // What a runner removes as it starts is over once it has sent its first heartbeat.
    wait_until("the first heartbeat", || {
        !lock(&world.kernel.record).heartbeats.is_empty()
    });
    let (of_instance, of_attempt) = (label("instance"), label("attempt"));
    let (of_instance, of_attempt) = (of_instance.as_str(), of_attempt.as_str());
    let mine = |attempt: &'static str| {
        t_engine::leave(
            &world.engine,
            &[(of_instance, "one"), (of_attempt, attempt)],
        )
    };
    lock(&world.kernel.record).live.insert(AttemptId::new(2));
    let left = [
        mine("a-2"),
        mine("a-1"),
        t_engine::leave(&world.engine, &[(of_attempt, "a-3")]),
        t_engine::leave(&world.engine, &[(of_instance, "two"), (of_attempt, "a-4")]),
        t_engine::leave(&world.engine, &[]),
    ];
    wait_until("the leftover removed", || {
        !lock(&world.engine.boxes).removed.is_empty()
    });
    thread::sleep(Duration::from_millis(900));
    assert_eq!(lock(&world.engine.boxes).removed, [left[1].clone()]);
}

#[test]
fn r10_a_runner_that_starts_stops_what_its_earlier_run_left_running() {
    let mut left = Vec::new();
    let world = world_with(Vec::new(), |world| {
        let (of_instance, of_attempt) = (label("instance"), label("attempt"));
        // The kernel still counts it: its lease has not run out yet.
        lock(&world.kernel.record).live.insert(AttemptId::new(1));
        left.push(t_engine::leave(
            &world.engine,
            &[(of_instance.as_str(), "one"), (of_attempt.as_str(), "a-1")],
        ));
        left.push(t_engine::leave(
            &world.engine,
            &[(of_instance.as_str(), "two"), (of_attempt.as_str(), "a-2")],
        ));
    });
    wait_until("the first heartbeat", || {
        !lock(&world.kernel.record).heartbeats.is_empty()
    });
    assert_eq!(lock(&world.engine.boxes).removed, [left[0].clone()]);
}

#[test]
fn a_command_gets_earlier_files_and_hands_back_the_ones_it_declares() {
    let world = world(Vec::new());
    let blob = "b".repeat(64);
    lock(&world.kernel.record)
        .blobs
        .insert(blob.clone(), b"from before\n".to_vec());
    let mut work = command(
        "cat /in/notes > \"$OUT/copy\"; ln -s /etc/hostname \"$OUT/link\"; exit 3",
        &["copy", "link", "missing"],
    );
    if let Work::Command(w) = &mut work {
        w.inputs = vec![OutputFile {
            name: "notes".to_string(),
            blob: BlobHash::parse(&blob).unwrap(),
        }];
    }
    lock(&world.kernel.record)
        .queue
        .push_back(assignment(1, 1, work));
    let (report, files) = world.report_of(AttemptId::new(1));
    assert!(matches!(report, Report::Command { exit_code: 3, .. }));
    assert_eq!(files, [("copy".to_string(), b"from before\n".to_vec())]);
    assert!(
        world
            .log(AttemptId::new(1))
            .contains("did not write the file link")
    );
}

#[test]
fn an_image_known_only_by_name_is_not_fetched() {
    let mut world = world(Vec::new());
    let mut work = command("true", &[]);
    if let Work::Command(w) = &mut work {
        w.env.source = ImageSource::Image("debian:13".to_string());
    }
    let id = world.give(1, work);
    assert_eq!(world.report_of(id).0, Report::Infra(EnvDetail::ImageError));
    assert!(lock(&world.engine.boxes).made.is_empty());
}

#[test]
fn r01_a_gate_past_its_own_time_is_stopped_and_known_results_still_give_coverage() {
    let mut world = world(vec![writes(1, &[("hello.txt", "hello\n")])]);
    let main = world.main.clone();
    let built = world.give(1, agent(Role::Implement, 1, &main));
    world.report_of(built);
    let mut slow = gates("while true; do echo on; sleep 0.1; done");
    slow.gates[0].gate.timeout = Span::from_millis(700);
    let stopped = world.give(1, verify(1, &main, slow));
    assert_eq!(
        world.report_of(stopped).0,
        Report::Infra(EnvDetail::TimeoutInfra)
    );
    let lcov = "mkdir -p coverage; printf 'SF:hello.txt\nDA:1,1\n' > coverage/lcov.info";
    let mut input = gates(lcov);
    input.flags.min_coverage = Some(80);
    input.known = vec![KnownGate {
        gate: input.gates[0].gate.id.clone(),
        config: input.gates[0].config.clone(),
        on: Side::Head,
        run: GateRun {
            pass: true,
            failing_tests: Vec::new(),
            reused: true,
        },
    }];
    let checked = world.give(1, verify(1, &main, input));
    assert_eq!(world.facts(checked).coverage.unwrap().percent, 100);
}

/// A command that commits in the request's workspace.
fn committing(request: u32, base: &CommitSha, run: &str) -> Work {
    let mut work = command(
        &format!(
            "{run} && git -c safe.directory='*' add -A && git -c safe.directory='*' \
             -c user.name=a -c user.email=a@localhost commit -q -m made"
        ),
        &[],
    );
    if let Work::Command(w) = &mut work {
        w.workspace = Some(spec(request, base, WorkspaceMode::ReadWrite));
    }
    work
}

#[test]
fn a_new_test_that_passes_on_the_old_code_is_not_said_to_fail_there() {
    let mut world = world(Vec::new());
    let main = world.main.clone();
    let run = "mkdir -p tests && printf '#!/bin/sh\\nexit 0\\n' > tests/empty_test.sh \
               && chmod +x tests/empty_test.sh";
    let built = world.give(1, committing(1, &main, run));
    world.report_of(built);
    // The check runs each test file as a program of its own.
    let check = CHECKS.replace("sh \"$t\"", "\"./$t\"");
    let input = gates(&format!("cat > /tmp/c$$ <<'END'\n{check}END\nsh /tmp/c$$"));
    let checked = world.give(1, verify(1, &main, input));
    let facts = world.facts(checked);
    let new = facts.new_tests.unwrap();
    assert!(new.failing_on_base.is_empty(), "{new:?}");
}

#[test]
fn a_coverage_report_that_no_check_wrote_counts_for_nothing() {
    let files = [
        ("hello.txt", "hello\n"),
        ("coverage/lcov.info", "SF:hello.txt\nDA:1,1\n"),
    ];
    let mut world = world(vec![writes(1, &files)]);
    let main = world.main.clone();
    let built = world.give(1, agent(Role::Implement, 1, &main));
    world.report_of(built);
    let mut input = gates("true");
    input.flags.min_coverage = Some(80);
    let checked = world.give(1, verify(1, &main, input));
    assert_eq!(world.facts(checked).coverage.unwrap().percent, 0);
}

#[test]
fn l08_a_cache_is_one_folder_of_its_own() {
    let mut world = world(Vec::new());
    let main = world.main.clone();
    let mut work = committing(1, &main, "echo x > x");
    if let Work::Command(w) = &mut work {
        w.env.caches = ["deps", "deps/inner", "."]
            .map(|name| domain::manifest::Cache {
                name: name.to_string(),
                path: format!("/cache/{}", name.len()),
            })
            .to_vec();
    }
    let id = world.give(1, work);
    world.report_of(id);
    let boxes = lock(&world.engine.boxes);
    let caches: Vec<&str> = boxes
        .made
        .values()
        .flat_map(|b| &b.mounts)
        .filter(|m| m.0.starts_with("/cache/"))
        .map(|m| m.1.as_str())
        .collect();
    assert_eq!(caches.len(), 1, "{caches:?}");
    assert!(caches[0].ends_with("cache/app/deps"), "{caches:?}");
}

#[test]
fn a_worker_the_kernel_no_longer_knows_registers_again() {
    let mut world = world(Vec::new());
    wait_until("registered", || lock(&world.kernel.record).registered == 1);
    lock(&world.kernel.record).forgot = true;
    let id = world.give(1, command("true", &[]));
    world.report_of(id);
    assert!(lock(&world.kernel.record).registered > 1);
}

#[test]
fn r10_more_leftover_containers_than_one_call_may_name_are_still_removed() {
    let world = world_with(Vec::new(), |world| {
        let (of_instance, of_attempt) = (label("instance"), label("attempt"));
        for n in 1..=300 {
            let attempt = format!("a-{n}");
            t_engine::leave(
                &world.engine,
                &[
                    (of_instance.as_str(), "one"),
                    (of_attempt.as_str(), &attempt),
                ],
            );
        }
    });
    wait_until("all removed", || {
        lock(&world.engine.boxes).present.is_empty()
    });
}

#[test]
fn folders_a_killed_runner_left_are_removed_at_the_next_start() {
    let world = world_with(Vec::new(), |world| {
        std::fs::create_dir_all(world.data.join("io/a-9/out")).unwrap();
        std::fs::write(world.data.join("io/a-9/out/big"), "left").unwrap();
    });
    wait_until("the folder removed", || !world.data.join("io/a-9").exists());
}

#[test]
fn a_step_container_killed_from_outside_is_the_computers_failure() {
    let mut world = world(Vec::new());
    let id = world.give(1, command("sleep 600", &[]));
    wait_until("running", || world.running() == 1);
    t_engine::end_from_outside(&world.engine);
    assert_eq!(world.report_of(id).0, Report::Infra(EnvDetail::EngineError));
    wait_until("removed", || lock(&world.engine.boxes).present.is_empty());
    assert_eq!(world.killed(), 0);
}

#[test]
fn a_runner_told_to_stop_leaves_no_container_and_says_nothing() {
    let mut world = world(Vec::new());
    let id = world.give(1, command("sleep 600", &[]));
    wait_until("running", || world.running() == 1);
    world.runner.halt();
    assert_eq!((world.running(), world.killed()), (0, 1));
    assert!(lock(&world.engine.boxes).present.is_empty());
    assert!(lock(&world.kernel.record).reports.is_empty());
    assert!(!world.data.join("spool").join(id.to_string()).exists());
}

#[test]
fn a_conflict_is_left_in_the_files_for_the_builder_to_solve() {
    let solve = writes(1, &[("check.sh", "solved\n")]);
    let mut first = writes(1, &[("check.sh", "mine\n")]);
    first.times = Some(1);
    let mut world = world(vec![first, solve]);
    let main = world.main.clone();
    let built = world.give(1, agent(Role::Implement, 1, &main));
    world.report_of(built);
    let other = world.temp.0.join("other");
    let bare = world.data.join("repos/app.git");
    git(
        &world.temp.0,
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    std::fs::write(other.join("check.sh"), "theirs\n").unwrap();
    git(&other, &["commit", "-q", "-a", "-m", "theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    let onto = CommitSha::parse(&git(&other, &["rev-parse", "HEAD"])).unwrap();
    let mut work = agent(Role::Implement, 1, &onto);
    if let Work::Agent(w) = &mut work {
        w.workspace.as_mut().unwrap().merge_base_first = true;
    }
    let solved = world.give(1, work);
    let head = world.agent_report(solved).head.unwrap();
    // The new commit holds both sides: the newest main is where the change now starts.
    assert_eq!(head.base, onto);
}
