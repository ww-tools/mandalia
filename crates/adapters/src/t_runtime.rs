//! The scripted runtime, played by a real shell in temp folders.

use super::*;
use crate::conformance::{
    Played, RuntimeCase, RuntimeUnderTest, SUITE_COST_MICROS, SUITE_RESET_SECONDS, check_runtime,
};
use crate::testutil::{Temp, run_in, source};
use agents::ResultKind;
use domain::types::Profile;
use std::process::Command;

struct Stage {
    temp: Temp,
    places: Places,
}

fn stage() -> Stage {
    let temp = Temp::new();
    let workspace = source(temp.path());
    let output = temp.path().join("out");
    std::fs::create_dir_all(&output).unwrap();
    let places = Places {
        workspace: workspace.display().to_string(),
        input: temp.path().join("in").display().to_string(),
        output: output.display().to_string(),
    };
    Stage { temp, places }
}

fn play(runtime: &ScriptedRuntime, task: Task<'_>, stage: &Stage) -> AgentRan {
    let account = AccountId::scripted();
    let launch = runtime.launch(&AgentTask {
        role: task.role,
        ticket: task.ticket,
        model: "",
        effort: Profile::Standard,
        max_turns: 1,
        cost_cap: None,
        account: &account,
        places: &stage.places,
        step_program: None,
    });
    let done = Command::new(&launch.command[0])
        .args(&launch.command[1..])
        .output()
        .unwrap();
    runtime.read(Ended {
        exit_code: i64::from(done.status.code().unwrap()),
        log: &done.stdout,
        output: Path::new(&stage.places.output),
        input: &stage.places.input,
        account: &account,
    })
}

fn task(role: Role) -> Task<'static> {
    Task { role, ticket: None }
}

#[test]
fn every_step_no_rule_names_leaves_a_result_the_kernel_accepts() {
    let ticket = TicketId::parse("APP-1").unwrap();
    for (role, kind) in [
        (Role::Intake, ResultKind::Intake),
        (Role::Onboard, ResultKind::Onboard),
        (Role::Implement, ResultKind::Implement),
        (Role::Review, ResultKind::Review),
        (Role::Diagnose, ResultKind::Diagnose),
        (Role::Perform, ResultKind::Perform),
    ] {
        let stage = stage();
        let task = Task {
            role,
            ticket: Some(&ticket),
        };
        let ran = play(&ScriptedRuntime::default(), task, &stage);
        assert_eq!(ran.end, AgentEnd::Finished, "{role:?}");
        let text = ran.result.unwrap();
        agents::results::parse(kind, &text).unwrap();
    }
}

#[test]
fn a_script_writes_and_commits_in_the_workspace() {
    let stage = stage();
    let workspace = Path::new(&stage.places.workspace);
    let tricky = "it's $(touch nope) `x`\n";
    let runtime = ScriptedRuntime::new(vec![Rule {
        role: Some(Role::Implement),
        ticket: None,
        times: Some(1),
        script: Script {
            files: vec![("deep/a b's.txt".into(), tricky.into())],
            commit: Some("it's done".into()),
            ..Script::ending(Ending::NoResult)
        },
    }]);
    let ran = play(&runtime, task(Role::Implement), &stage);
    assert_eq!((ran.end, ran.result), (AgentEnd::Finished, None));
    let written = std::fs::read_to_string(workspace.join("deep/a b's.txt")).unwrap();
    assert_eq!(written, tricky);
    assert!(!workspace.join("nope").exists());
    assert_eq!(
        run_in(workspace, &["log", "-1", "--format=%s"]),
        "it's done"
    );
    // The rule applied once; the next time the step goes well.
    assert!(
        play(&runtime, task(Role::Implement), &stage)
            .result
            .is_some()
    );
}

#[test]
fn each_way_of_ending_is_read_back() {
    let resets = Some(Time::from_millis(12_345));
    for (ending, end) in [
        (Ending::Crash, AgentEnd::Crashed),
        (
            Ending::UsageLimit(resets),
            AgentEnd::UsageLimited { resets },
        ),
        (
            Ending::UsageLimit(None),
            AgentEnd::UsageLimited { resets: None },
        ),
        (Ending::Credential, AgentEnd::CredentialRejected),
        (Ending::Fail("no luck".into()), AgentEnd::Finished),
    ] {
        let stage = stage();
        let runtime = ScriptedRuntime::new(vec![Rule {
            role: None,
            ticket: None,
            times: None,
            script: Script::ending(ending.clone()),
        }]);
        let ran = play(&runtime, task(Role::Implement), &stage);
        assert_eq!(ran.end, end, "{ending:?}");
        if let Ending::Fail(_) = ending {
            let text = ran.result.unwrap();
            agents::results::parse(ResultKind::Implement, &text).unwrap();
        }
    }
}

#[test]
fn a_hanging_script_does_not_end_and_a_bad_path_is_not_written() {
    let stage = stage();
    let hang = shell_script(&Script::ending(Ending::Hang), &stage.places);
    let mut child = Command::new("sh").args(["-c", &hang]).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none());
    child.kill().unwrap();
    child.wait().unwrap();
    let escape = Script {
        files: vec![("../escaped".into(), "x".into())],
        ..Script::ending(Ending::NoResult)
    };
    let text = shell_script(&escape, &stage.places);
    let done = Command::new("sh").args(["-c", &text]).output().unwrap();
    assert!(!done.status.success() && !stage.temp.path().join("escaped").exists());
}

#[test]
fn a_link_left_as_the_result_is_not_read() {
    let stage = stage();
    let output = Path::new(&stage.places.output);
    let secret = stage.temp.path().join("secret");
    std::fs::write(&secret, "canary").unwrap();
    std::os::unix::fs::symlink(&secret, output.join(RESULT_FILE)).unwrap();
    assert_eq!(read_output(output, RESULT_FILE), None);
    assert_eq!(read_output(output, "../secret"), None);
    std::fs::remove_file(output.join(RESULT_FILE)).unwrap();
    std::fs::write(output.join(RESULT_FILE), vec![b'a'; 2 << 20]).unwrap();
    assert_eq!(read_output(output, RESULT_FILE), None);
}

#[test]
fn what_a_running_step_said_it_cost_can_be_seen() {
    let temp = Temp::new();
    let folder = temp.path().to_path_buf();
    let runtime = ScriptedRuntime::default();
    assert!(!runtime.seen(&folder).cost_known);
    std::fs::write(folder.join("agent-cost"), "1500000").unwrap();
    let seen = runtime.seen(&folder);
    assert_eq!(
        (seen.cost, seen.cost_known),
        (domain::time::Money::from_micros(1_500_000), true)
    );
}

#[test]
fn the_scripted_runtime_does_what_every_runtime_has_to() {
    let stage = stage();
    let account = AccountId::scripted();
    let task = AgentTask {
        role: Role::Perform,
        ticket: None,
        model: "",
        effort: Profile::Standard,
        max_turns: 1,
        cost_cap: None,
        account: &account,
        places: &stage.places,
        step_program: None,
    };
    let resets = Time::from_millis(SUITE_RESET_SECONDS * 1000);
    let cases = |case: RuntimeCase| {
        let mut script = Script::success(Role::Perform, None);
        match case {
            RuntimeCase::Finishes => {
                script.cost_micros = SUITE_COST_MICROS;
                script.opens = vec!["brief.md".into()];
            }
            RuntimeCase::NoResult => script = Script::ending(Ending::NoResult),
            RuntimeCase::UsageLimit => script = Script::ending(Ending::UsageLimit(Some(resets))),
            RuntimeCase::UsageLimitNoReset => {
                script = Script::ending(Ending::UsageLimit(None));
            }
            RuntimeCase::Credential => script = Script::ending(Ending::Credential),
            RuntimeCase::OutOfRoom => script = Script::ending(Ending::OutOfRoom),
            RuntimeCase::ProviderDown => script = Script::ending(Ending::ProviderDown),
            RuntimeCase::Crash => script = Script::ending(Ending::Crash),
        }
        ScriptedRuntime::new(vec![Rule {
            role: None,
            ticket: None,
            times: None,
            script,
        }])
    };
    let default = ScriptedRuntime::default();
    check_runtime(&RuntimeUnderTest {
        runtime: &default,
        task,
        play: &|case, _| {
            let output = Path::new(&stage.places.output);
            let _ = std::fs::remove_dir_all(output);
            std::fs::create_dir_all(output).map_err(|e| e.to_string())?;
            let launch = cases(case).launch(&task);
            let done = Command::new(&launch.command[0])
                .args(&launch.command[1..])
                .output()
                .map_err(|e| e.to_string())?;
            Ok(Played {
                exit_code: i64::from(done.status.code().unwrap_or(-1)),
                log: done.stdout,
                output: output.to_path_buf(),
            })
        },
    })
    .unwrap();
}
