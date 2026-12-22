//! The scripted runtime, played by a real shell in temp folders.

use super::*;
use crate::testutil::{Temp, run_in, source};
use agents::ResultKind;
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
    let launch = runtime.launch(task, &stage.places);
    let done = Command::new(&launch.command[0])
        .args(&launch.command[1..])
        .output()
        .unwrap();
    runtime.read(Ended {
        exit_code: i64::from(done.status.code().unwrap()),
        log: &done.stdout,
        output: Path::new(&stage.places.output),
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
