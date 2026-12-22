//! An agent step: the brief and input files of its role, one container, and what it left.
//! The sandbox holds the role to its limits: a role that must not change the project gets a
//! read-only mount, and one that has no network gets none.

use crate::checks::{self, Container, InOut};
use crate::deliver::Outcome;
use crate::reports::agent_output;
use crate::sandbox::{self, Halt, How};
use crate::task::{self, Job};
use adapters::runtime_scripted::{AgentRan, Ended, Launch, Places, Task as RuntimeTask};
use domain::command::{AgentEnd, AgentReport, AgentWork, BriefInputs, Head, Report, WorkspaceMode};
use domain::manifest::ImageSource;
use domain::output::{AgentOutput, Criterion};
use domain::types::{Network, ProjectId, Role};

fn role_of<'a>(job: &'a Job<'_>, role: Role) -> Result<&'a agents::Role, Halt> {
    let id = kind_of(role).as_str();
    job.shared
        .roles
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| Halt::engine("this worker does not know the step's kind of agent"))
}

pub(crate) fn kind_of(role: Role) -> agents::ResultKind {
    match role {
        Role::Intake => agents::ResultKind::Intake,
        Role::Onboard => agents::ResultKind::Onboard,
        Role::Implement => agents::ResultKind::Implement,
        Role::Review => agents::ResultKind::Review,
        Role::Diagnose => agents::ResultKind::Diagnose,
        Role::Perform => agents::ResultKind::Perform,
    }
}

fn list(items: impl Iterator<Item = String>) -> String {
    let lines: Vec<String> = items.map(|i| format!("- {i}")).collect();
    if lines.is_empty() {
        "- none".to_string()
    } else {
        lines.join("\n")
    }
}

fn criterion(one: &Criterion) -> String {
    match one {
        Criterion::Command { run, says } => format!("{says} (command: {run})"),
        Criterion::Test { selector, says } => format!("{says} (test: {selector})"),
        Criterion::Artifact { name, shows } => format!("a file {name} showing {shows}"),
        Criterion::Judgement { text } => text.clone(),
    }
}

/// The value of one slot of a brief.
fn value(name: &str, project: &ProjectId, inputs: &BriefInputs) -> String {
    let commit = |c: &Option<domain::types::CommitSha>| {
        c.as_ref().map(ToString::to_string).unwrap_or_default()
    };
    match name {
        "project" => project.to_string(),
        "request_id" => inputs
            .request_id
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        "title" => inputs.title.clone(),
        "body" => inputs.body.clone(),
        "branch" => inputs
            .request_id
            .as_ref()
            .map(|t| format!("t/{t}"))
            .unwrap_or_default(),
        "criteria" => list(inputs.criteria.iter().map(criterion)),
        "criteria_results" => list(inputs.criteria_results.iter().map(|r| {
            let said = inputs.criteria.get(r.index).map(criterion);
            let how = if r.passed { "passes" } else { "fails" };
            format!("{}: {how}. {}", said.unwrap_or_default(), r.detail)
        })),
        "checks" => list(
            inputs
                .fast_gate_commands
                .iter()
                .chain(&inputs.full_gate_commands)
                .cloned(),
        ),
        "tasks" => list(inputs.tasks.iter().cloned()),
        "base" => commit(&inputs.base),
        "head" => commit(&inputs.head),
        "project_notes" => inputs.notes.clone(),
        "previous_findings" => list(inputs.previous_findings.iter().map(|f| f.claim.clone())),
        "decided_by_tools" => list(inputs.decided_by_tools.iter().cloned()),
        "artifact" => inputs
            .criteria
            .iter()
            .find_map(|c| match c {
                Criterion::Artifact { name, .. } => Some(name.clone()),
                Criterion::Command { .. }
                | Criterion::Test { .. }
                | Criterion::Judgement { .. } => None,
            })
            .unwrap_or_else(|| "result".to_string()),
        // The kernel states the count in its notes.
        "failures" => inputs
            .notes
            .split("has failed ")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .unwrap_or("several")
            .to_string(),
        _ => String::new(),
    }
}

fn brief(role: &agents::Role, project: &ProjectId, inputs: &BriefInputs) -> Result<String, Halt> {
    let values: Vec<(&str, String)> = role
        .vars
        .iter()
        .map(|name| (name.as_str(), value(name, project, inputs)))
        .collect();
    let borrowed: Vec<(&str, &str)> = values.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let mut text = role.render(&borrowed).map_err(Halt::engine)?;
    let shown = role.vars.iter().any(|v| v == "project_notes");
    if !shown && !inputs.notes.is_empty() {
        text.push_str(&format!("\n## Also\n{}\n", inputs.notes));
    }
    if let Some(extra) = &inputs.step_brief {
        text.push_str(&format!("\n## This step\n{extra}\n"));
    }
    Ok(text)
}

/// What the step finds under `/in`.
fn lay_out(job: &Job<'_>, work: &AgentWork, role: &agents::Role, io: &InOut) -> Result<(), Halt> {
    let inputs = &work.brief;
    let project = &job.assignment.project;
    for name in &role.inputs {
        let content = match name.as_str() {
            "brief.md" => brief(role, project, inputs)?.into_bytes(),
            "findings.json" | "history.json" => {
                serde_json::to_vec_pretty(&inputs.previous_findings).unwrap_or_default()
            }
            "request.md" => inputs.body.clone().into_bytes(),
            "diff.patch" => match (&inputs.base, &inputs.head) {
                (Some(base), Some(head)) => job
                    .shared
                    .workspaces
                    .repos()
                    .patch(project, base, head)
                    .map_err(Halt::adapter)?,
                _ => Vec::new(),
            },
            _ => b"{}".to_vec(),
        };
        io.put(name, &content)?;
    }
    io.fetch(job, &inputs.inputs)
}

/// What to run for the agent. The program that plays a script is in the step image only, so a
/// project that names an image of its own gets the script for its shell.
fn launch(job: &Job<'_>, work: &AgentWork) -> Launch {
    let task = RuntimeTask {
        role: work.role,
        ticket: job.assignment.ticket.as_ref(),
    };
    let places = Places {
        workspace: checks::WORKSPACE.to_string(),
        input: checks::IN.to_string(),
        output: checks::OUT.to_string(),
    };
    let runtime = &job.shared.runtime;
    match &job.shared.config.launcher {
        Some(program) if work.env.source == ImageSource::Unspecified => {
            runtime.launch_through(program, task, &places)
        }
        Some(_) | None => runtime.launch(task, &places),
    }
}

/// The result of the role, or why it was refused.
fn parse(role: Role, text: Option<&str>) -> (Option<AgentOutput>, Vec<String>) {
    let Some(text) = text else {
        return (None, Vec::new());
    };
    match agents::results::parse(kind_of(role), text) {
        Ok(result) => match agent_output(&result) {
            Ok(output) => (Some(output), Vec::new()),
            Err(why) => (None, vec![why]),
        },
        Err(reasons) => (None, reasons),
    }
}

/// The branch after the step, when it holds anything of its own.
fn head_of(job: &Job<'_>) -> Result<Option<Head>, Halt> {
    Ok(task::hand_over(job)?.filter(|head| head.sha != head.base))
}

fn named_files(io: &InOut, result: Option<&AgentOutput>) -> Vec<(String, Vec<u8>)> {
    let Some(AgentOutput::Perform(done)) = result else {
        return Vec::new();
    };
    done.artifacts
        .iter()
        .filter_map(|name| Some((name.clone(), checks::read_plain(&io.out, name)?)))
        .collect()
}

pub(crate) fn run(job: &Job<'_>, work: &AgentWork) -> Result<Outcome, Halt> {
    let role = role_of(job, work.role)?;
    let writes = role.workspace == agents::Workspace::ReadWrite
        && work
            .workspace
            .as_ref()
            .is_some_and(|w| w.mode == WorkspaceMode::ReadWrite);
    let prepared = work
        .workspace
        .as_ref()
        .map(|spec| checks::prepare(job, spec, writes))
        .transpose()?;
    let io = InOut::make(job)?;
    lay_out(job, work, role, &io)?;
    let launch = launch(job, work);
    for (name, content) in &launch.inputs {
        io.put(name, content)?;
    }
    let mut mounts = io.mounts()?;
    if prepared.is_some() {
        mounts.push(checks::workspace_mount(job, !writes)?);
    }
    let mut env = checks::plain_env();
    env.extend(launch.env);
    // The role says what a step may reach and the agent program what it needs: both.
    let network = match role.network {
        agents::Network::Open if launch.network => work.network,
        agents::Network::Open | agents::Network::None => Network::None,
    };
    let spec = checks::spec(
        job,
        Container {
            command: launch.command,
            env,
            mounts,
            folder: if prepared.is_some() {
                checks::WORKSPACE
            } else {
                checks::OUT
            },
            network,
            env_of: &work.env,
        },
    )?;
    let end = sandbox::run(job, &spec)?;
    let ran = job.shared.runtime.read(Ended {
        exit_code: i64::from(end.exit_code),
        log: &end.output,
        output: &io.out,
    });
    let head = if writes { head_of(job)? } else { None };
    Ok(report(&io, work.role, end.how, ran, head))
}

fn report(io: &InOut, role: Role, how: How, ran: AgentRan, head: Option<Head>) -> Outcome {
    let stopped = match how {
        How::Exited => None,
        How::Silent => Some(AgentEnd::TimedOut { no_progress: true }),
        How::Overtime => Some(AgentEnd::TimedOut { no_progress: false }),
    };
    let (result, invalid) = if stopped.is_some() {
        (None, Vec::new())
    } else {
        parse(role, ran.result.as_deref())
    };
    let files = named_files(io, result.as_ref());
    Outcome {
        report: Report::Agent(Box::new(AgentReport {
            end: stopped.unwrap_or(ran.end),
            result,
            invalid,
            head,
            cost: ran.cost,
            tokens_in: ran.tokens_in,
            tokens_out: ran.tokens_out,
            inputs_opened: ran.inputs_opened,
            files: Vec::new(),
            usage: ran.usage,
        })),
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_brief_fills_from_the_kernels_values() {
        let project = ProjectId::parse("app").unwrap();
        let inputs = BriefInputs {
            title: "{{body}}".to_string(),
            notes: "The work has failed 3 times and cost 0 so far.".to_string(),
            ..BriefInputs::default()
        };
        for role in agents::roles().unwrap() {
            let text = brief(&role, &project, &inputs).unwrap();
            assert!(
                !text.is_empty() && text.contains("/out/result.json"),
                "{}",
                role.id
            );
            for var in &role.vars {
                assert!(
                    !value(var, &project, &inputs).contains("{{branch}}"),
                    "{var}"
                );
            }
        }
        assert_eq!(value("failures", &project, &inputs), "3");
    }
}
