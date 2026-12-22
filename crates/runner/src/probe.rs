//! A probe: can these commands run at all? Each one runs once, in a container of its own, on
//! a fresh copy of the code. The environment's `setup` commands come first, with network;
//! the checks have none. Every command gets an answer, whatever the others did. A probe that
//! a restart cut off is given out again and starts from the beginning.

use crate::checks::{self, Container};
use crate::deliver::Outcome;
use crate::sandbox::{self, End, FROM_OUTSIDE, Halt, How};
use crate::task::Job;
use adapters::containers::{Mount, SubPath};
use domain::command::{PROBE_LINES, ProbeAnswer, ProbeRow, ProbeWork, Report};
use domain::model::attempt::EnvDetail;
use domain::time::Span;
use domain::types::Network;
use std::time::{Duration, Instant};

/// The most lines of a failed command's output that are answered.
const LINES: usize = 20;

pub(crate) fn run(job: &Job<'_>, work: &ProbeWork) -> Result<Outcome, Halt> {
    let commands: Vec<(&String, bool)> = work
        .env
        .setup
        .iter()
        .map(|run| (run, true))
        .chain(work.checks.iter().map(|run| (run, false)))
        .collect();
    // An image that is not there answers for every command: none of them can be tried.
    let missing = match checks::image(job.shared, &work.env) {
        Ok(_) => None,
        Err(Halt::Infra(EnvDetail::ImageError, why)) => Some(why),
        Err(other) => return Err(other),
    };
    let mounts = match missing {
        None => folders(job, work)?,
        Some(_) => Vec::new(),
    };
    let mut rows = Vec::new();
    for (command, setup) in commands {
        checks::say(job, &format!("Trying: {command}"));
        let answer = match &missing {
            Some(why) => could_not(why.clone()),
            None => one(job, work, command, setup, mounts.clone())?,
        };
        rows.push(ProbeRow {
            run: command.clone(),
            setup,
            answer,
        });
    }
    Ok(Outcome::of(Report::Probe(rows)))
}

/// The copy of the code and the project's caches. The copy lies in the attempt's own folder
/// below `io`, which is removed when the attempt ends.
fn folders(job: &Job<'_>, work: &ProbeWork) -> Result<Vec<Mount>, Halt> {
    let shared = job.shared;
    let project = &job.assignment.project;
    if let Some(remote) = &shared.remote {
        remote.sync(project, None).map_err(Halt::adapter)?;
    }
    let relative = format!("io/{}/code", job.task.attempt);
    let dir = shared.config.data_root.join(&relative);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| Halt::engine(e.to_string()))?;
    shared
        .workspaces
        .copy_at(project, &work.at, &dir)
        .map_err(Halt::adapter)?;
    #[cfg(unix)]
    shared
        .workspaces
        .give_copy(
            &dir,
            adapters::containers::STEP_USER,
            adapters::containers::STEP_GROUP,
        )
        .map_err(Halt::adapter)?;
    *crate::lock(&job.task.workspace) = Some(dir);
    let mut mounts = vec![Mount {
        from: SubPath::parse(&relative).map_err(Halt::container)?,
        to: checks::WORKSPACE.to_string(),
        read_only: false,
    }];
    mounts.extend(checks::caches(job, &work.env)?);
    Ok(mounts)
}

fn one(
    job: &Job<'_>,
    work: &ProbeWork,
    command: &str,
    setup: bool,
    mounts: Vec<Mount>,
) -> Result<ProbeAnswer, Halt> {
    let limit = Duration::from_millis(u64::try_from(work.limit.millis()).unwrap_or(0));
    // A command that says nothing is ended here before the kernel gives up on the whole step.
    let mut assignment = job.assignment.clone();
    assignment.no_progress_timeout =
        Span::from_millis(assignment.no_progress_timeout.millis() / 4 * 3);
    let own = Job {
        assignment: &assignment,
        deadline: job.deadline.min(Instant::now() + limit),
        ..*job
    };
    let spec = checks::spec(
        &own,
        Container {
            command: checks::shell(command),
            env: checks::plain_env(),
            mounts,
            folder: checks::WORKSPACE,
            network: if setup { Network::Open } else { Network::None },
            env_of: &work.env,
        },
    )?;
    match sandbox::run(&own, &spec) {
        Ok(end) if end.how == How::FromOutside => Err(Halt::engine(FROM_OUTSIDE)),
        Ok(end) => Ok(judge(&end)),
        // The engine said no to the image itself: trying again would say the same.
        Err(Halt::Infra(EnvDetail::ImageError, why)) => Ok(could_not(why)),
        Err(other) => Err(other),
    }
}

fn could_not(reason: impl Into<String>) -> ProbeAnswer {
    ProbeAnswer::CouldNotRun {
        reason: reason.into(),
    }
}

fn judge(end: &End) -> ProbeAnswer {
    match (end.how, end.exit_code) {
        (How::Overtime, _) => could_not("it did not finish in time and was stopped"),
        (How::Silent, _) => could_not("it showed nothing for too long and was stopped"),
        (How::FromOutside, _) => could_not(FROM_OUTSIDE),
        (How::Exited, 0) => ProbeAnswer::Passed,
        // The shell's own two answers for a program it could not start.
        (How::Exited, 127) => could_not("a program it needs is not there"),
        (How::Exited, 126) => could_not("a program it needs is there but cannot be started"),
        (How::Exited, _) => ProbeAnswer::Failed {
            last_lines: last_lines(&end.tail),
        },
    }
}

fn last_lines(output: &str) -> String {
    let clean: String = output
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let lines: Vec<&str> = clean.trim_end().lines().collect();
    let text = lines[lines.len().saturating_sub(LINES)..].join("\n");
    let mut from = text.len().saturating_sub(PROBE_LINES);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    text.get(from..).unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(how: How, exit_code: i32) -> End {
        End {
            how,
            exit_code,
            tail: "one\ntwo\u{7}\n".to_string(),
            output: Vec::new(),
        }
    }

    #[test]
    fn what_could_not_run_is_told_apart_from_what_failed() {
        assert_eq!(judge(&end(How::Exited, 0)), ProbeAnswer::Passed);
        assert_eq!(
            judge(&end(How::Exited, 1)),
            ProbeAnswer::Failed {
                last_lines: "one\ntwo".to_string()
            }
        );
        for (how, code) in [
            (How::Exited, 127),
            (How::Exited, 126),
            (How::Silent, -1),
            (How::Overtime, -1),
        ] {
            let answer = judge(&end(how, code));
            assert!(
                matches!(answer, ProbeAnswer::CouldNotRun { .. }),
                "{how:?} {code}"
            );
        }
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let long: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let kept = last_lines(&long);
        assert!(kept.starts_with("line 80\n") && kept.ends_with("line 99"));
        assert!(last_lines(&"é".repeat(5000)).len() <= PROBE_LINES);
    }
}
