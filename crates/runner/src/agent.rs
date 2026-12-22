//! An agent step: the brief and input files of its role, one container, and what it left.
//! The sandbox holds the role to its limits: a role that must not change the project gets a
//! read-only mount, and one that has no network gets none.

use crate::checks::{self, Container, InOut};
use crate::credential;
use crate::deliver::Outcome;
use crate::sandbox::{self, FROM_OUTSIDE, Halt, How};
use crate::task::{self, Handed, Job};
use crate::{lock, note};
use adapters::containers::{ContainerError, Mount, Owner, RelayFor, Relayed};
use adapters::program;
use adapters::runtime::{AgentRan, AgentTask, Credential, Ended, Launch, Places, Program, Runtime};
use adapters::sign_in::StepSignIn;
use domain::command::{AgentEnd, AgentReport, AgentWork, BriefInputs, Head, Report, WorkspaceMode};
use domain::manifest::ImageSource;
use domain::model::attempt::EnvDetail;
use domain::output::AgentOutput;
use domain::time::Money;
use domain::types::{AccountId, Network, Role};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// The project's notes at the step's base commit, cut to what a brief may hold.
fn notes_of(job: &Job<'_>, inputs: &BriefInputs) -> (Option<String>, bool) {
    let (Some(path), Some(base)) = (&inputs.notes_file, &inputs.base) else {
        return (None, false);
    };
    let repos = job.shared.workspaces.repos();
    let Some(bytes) = repos.file_at(&job.assignment.project, base, path) else {
        checks::say(job, &format!("The project has no notes file {path}."));
        return (None, false);
    };
    let text = String::from_utf8_lossy(&bytes);
    let (kept, cut) = agents::cap_notes(&text);
    (Some(kept.to_string()), cut)
}

/// A file that holds nothing: no agent has a reason to open it, so it is not one it was given.
fn says_nothing(content: &[u8]) -> bool {
    matches!(content, b"" | b"[]")
}

/// Lays the files of `/in` out. Answers with the names of those that hold something, and
/// whether the project notes were cut.
fn lay_out(
    job: &Job<'_>,
    work: &AgentWork,
    role: &agents::Role,
    io: &InOut,
) -> Result<(Vec<String>, bool), Halt> {
    let inputs = &work.brief;
    let (notes, cut) = notes_of(job, inputs);
    let diff = match (&inputs.base, &inputs.head) {
        (Some(base), Some(head)) if role.inputs.iter().any(|i| i == "diff.patch") => job
            .shared
            .workspaces
            .repos()
            .patch(&job.assignment.project, base, head)
            .map_err(Halt::adapter)?,
        _ => Vec::new(),
    };
    let read = agents::Read {
        notes: notes.as_deref(),
        diff: &diff,
    };
    let brief = agents::brief(role, inputs, &read).map_err(Halt::engine)?;
    io.put("brief.md", brief.text.as_bytes())?;
    let mut offered = vec!["brief.md".to_string()];
    for (name, content) in &brief.files {
        io.put(name, content)?;
        if !says_nothing(content) {
            offered.push(name.clone());
        }
    }
    io.fetch(job, &inputs.inputs)?;
    let fetched = inputs.inputs.iter().map(|file| file.name.clone());
    offered.extend(fetched);
    Ok((offered, cut))
}

/// What to run for the agent. The program that plays a script is in the step image only, so a
/// project that names an image of its own gets the script for its shell.
fn launch(job: &Job<'_>, work: &AgentWork, runtime: &dyn Runtime, places: &Places) -> Launch {
    let step_program = match work.env.source {
        ImageSource::Unspecified => job.shared.config.launcher.as_deref(),
        ImageSource::Image(_) | ImageSource::Dockerfile(_) => None,
    };
    runtime.launch(&AgentTask {
        role: work.role,
        ticket: job.assignment.ticket.as_ref(),
        model: &work.model,
        effort: work.profile,
        max_turns: work.max_turns,
        cost_cap: Some(work.cost_cap),
        account: &work.account,
        places,
        step_program,
    })
}

/// The private network of the step and the relay on it, which reaches `hosts` only.
fn relay<'a>(job: &Job<'a>, hosts: &[&str]) -> Result<Relayed<'a>, Halt> {
    let config = &job.shared.config;
    // The program that relays is ours, so it is in the step image whatever image the
    // project's steps use.
    let program = config.launcher.as_deref().ok_or_else(|| {
        Halt::engine("This worker cannot give a step a connection to the AI provider.")
    })?;
    let engine = job.shared.engine().map_err(Halt::engine)?;
    engine
        .open_relay(&RelayFor {
            image: config.step_image.clone(),
            owner: Owner {
                attempt: job.assignment.attempt,
                ticket: job.assignment.ticket.clone(),
            },
            program,
            hosts,
        })
        .map_err(Halt::container)
}

/// Ends the relay and puts what it refused into the step's log. The answer is the error when
/// the relay had stopped while the step ran.
fn close(job: &Job<'_>, relay: Relayed<'_>) -> Option<ContainerError> {
    match relay.close() {
        Ok(lines) => lines.iter().for_each(|line| checks::say(job, line)),
        Err(why @ ContainerError::NoRelay(_)) => return Some(why),
        Err(why) => note(&format!("{why} {}", job.task.about)),
    }
    None
}

/// The installed program, read-only, for a step of the runtime that needs it and no other.
/// It is checked against its row before the first use of each day.
fn program_mount(job: &Job<'_>, needed: &Program) -> Result<Mount, Halt> {
    let row = job.shared.runtimes.programs.iter();
    let Some(row) = { row }.find(|p| p.name == needed.name) else {
        return Err(Halt::engine("This worker does not know the AI program."));
    };
    let today = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400);
    program::ready(&job.shared.config.data_root, row, today).map_err(Halt::engine)?;
    checks::mount(&row.folder(), needed.mounted_at, true)
}

/// What of the account is on this computer for one step. Held until the container is gone:
/// dropping it removes the key's file and lets the sign-in folder go.
struct OfAccount {
    given: Option<credential::Given>,
    _signed_in: Option<StepSignIn>,
}

/// Adds what the step needs of its account: the sign-in folder, or the file with the key.
fn hand_over_account(
    job: &Job<'_>,
    account: &AccountId,
    wants: Option<&Credential>,
    env: &mut Vec<(String, String)>,
    mounts: &mut Vec<Mount>,
) -> Result<OfAccount, Halt> {
    // Nothing else uses the account's folder meanwhile.
    let signed_in = matches!(wants, Some(Credential::LoginFolder { .. }))
        .then(|| credential::signed_in(job, account))
        .transpose()?;
    if let Some(sign_in) = &signed_in {
        env.retain(|(name, _)| !sign_in.env.iter().any(|(own, _)| own == name));
        env.extend(sign_in.env.iter().cloned());
        mounts.extend(sign_in.mounts.iter().cloned());
    }
    let given = credential::give(job, account)?;
    if let Some(given) = &given {
        env.push(given.env.clone());
        mounts.push(given.mount.clone());
    } else if matches!(wants, Some(Credential::Key { .. })) {
        let why = "This worker holds no key for this AI account.";
        return Err(Halt::Infra(EnvDetail::CredentialRejected, why.to_string()));
    }
    Ok(OfAccount {
        given,
        _signed_in: signed_in,
    })
}

/// The result of the role, or why it was refused.
fn parse(role: Role, text: Option<&str>) -> (Option<AgentOutput>, Vec<String>) {
    let Some(text) = text else {
        return (None, Vec::new());
    };
    match agents::results::parse(kind_of(role), text) {
        Ok(output) => (Some(output), Vec::new()),
        Err(reasons) => (None, reasons),
    }
}

/// The branch after the step, when it holds anything of its own; or what was found in it.
fn head_of(job: &Job<'_>, writes: bool) -> Result<(Option<Head>, Vec<String>), Halt> {
    if !writes {
        return Ok((None, Vec::new()));
    }
    Ok(match task::hand_over(job)? {
        Handed::Over(head) => (head.filter(|h| h.sha != h.base), Vec::new()),
        Handed::Leaked(said) => (None, said),
    })
}

/// [`head_of`] after the agent has run: a hand-over that failed cuts the step off instead of
/// losing what it spent.
fn handed_over(
    job: &Job<'_>,
    writes: bool,
    cut_off: &mut bool,
) -> Result<(Option<Head>, Vec<String>), Halt> {
    match head_of(job, writes) {
        Ok(handed) => Ok(handed),
        Err(Halt::Infra(_, why)) => {
            checks::say(job, &why);
            *cut_off = true;
            Ok((None, Vec::new()))
        }
        Err(Halt::Stopped) => Err(Halt::Stopped),
    }
}

/// Nothing the step made is kept when its work held a credential.
fn keep_nothing(outcome: &mut Outcome, said: Vec<String>) {
    outcome.files.clear();
    if let Report::Agent(report) = &mut outcome.report {
        report.end = AgentEnd::LeakedSecret;
        report.result = None;
        report.invalid = said;
    }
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
    let runtime = job.shared.runtimes.pick(&work.account)?;
    let places = Places {
        workspace: checks::WORKSPACE.to_string(),
        input: checks::IN.to_string(),
        output: checks::OUT.to_string(),
    };
    let launch = launch(job, work, runtime, &places);
    let writes = role.workspace == agents::Workspace::ReadWrite
        && work
            .workspace
            .as_ref()
            .is_some_and(|w| w.mode == WorkspaceMode::ReadWrite);
    let looks = work.workspace.as_ref().is_some_and(|w| w.branch.is_none());
    let prepared = work
        .workspace
        .as_ref()
        .map(|spec| match spec.branch {
            Some(_) => checks::prepare(job, spec, writes),
            None => checks::look(job, spec),
        })
        .transpose()?;
    let io = InOut::make(job)?;
    *lock(&job.task.output) = Some((io.out.clone(), work.account.clone()));
    let (offered, notes_cut) = lay_out(job, work, role, &io)?;
    for (name, content) in &launch.inputs {
        io.put(name, content)?;
    }
    let mut mounts = io.mounts()?;
    if prepared.is_some() {
        mounts.push(if looks {
            checks::look_mount(job)?
        } else {
            checks::workspace_mount(job, !writes)?
        });
    }
    if let Some(program) = &launch.program {
        mounts.push(program_mount(job, program)?);
    }
    let mut env = checks::plain_env();
    env.extend(launch.env);
    let account = hand_over_account(
        job,
        &work.account,
        launch.credential.as_ref(),
        &mut env,
        &mut mounts,
    )?;
    let command = match account.given {
        Some(_) if matches!(launch.credential, Some(Credential::Key { .. })) => {
            credential::behind_the_key(launch.command)
        }
        Some(_) | None => launch.command,
    };
    // The role says what a step may reach and the agent program what it needs: both.
    let network = match role.network {
        agents::Network::Open if launch.network => work.network,
        agents::Network::Open | agents::Network::None => Network::None,
    };
    // No open network for this step, yet a program that has to reach its provider.
    let relay = match network {
        Network::None if !launch.hosts.is_empty() => Some(relay(job, &launch.hosts)?),
        Network::None | Network::Open => None,
    };
    if let Some(relay) = &relay {
        env.push(("HTTPS_PROXY".to_string(), relay.proxy()));
    }
    let mut spec = checks::spec(
        job,
        Container {
            command,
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
    spec.behind = relay.as_ref().map(|r| r.network().to_string());
    // The step's container is removed before this returns, so its network can go too. On a
    // failure the relay goes when it is dropped.
    let end = sandbox::run(job, &spec)?;
    drop(account);
    let lost = relay.and_then(|relay| close(job, relay));
    let ran = runtime.read(Ended {
        exit_code: i64::from(end.exit_code),
        log: &end.output,
        output: &io.out,
        input: checks::IN,
        account: &work.account,
    });
    let mut cut_off = relay_lost(job, lost, ran.end, end.how);
    if ran.broken_lines > 0 {
        let lines = format!(
            "Lines from the agent that could not be read: {}",
            ran.broken_lines
        );
        checks::say(job, &lines);
    }
    let (head, leaked) = handed_over(job, writes, &mut cut_off)?;
    let mut outcome = report(&io, work.role, end.how, ran, head, offered);
    if let Report::Agent(report) = &mut outcome.report {
        report.notes_cut = notes_cut;
    }
    if cut_off {
        cut(&mut outcome);
    }
    // After the cut: a key in the work is still said, however the step ended.
    if !leaked.is_empty() {
        keep_nothing(&mut outcome, leaked);
    }
    Ok(outcome)
}

/// Says what ended the step besides itself. True when it got nowhere without the connection
/// that was lost: that is the computer's failure, not the agent's.
fn relay_lost(job: &Job<'_>, lost: Option<ContainerError>, end: AgentEnd, how: How) -> bool {
    if how == How::FromOutside {
        checks::say(job, FROM_OUTSIDE);
    }
    let Some(why) = lost else {
        return false;
    };
    checks::say(job, &why.to_string());
    let nowhere = matches!(
        end,
        AgentEnd::Crashed | AgentEnd::TimedOut { .. } | AgentEnd::ProviderFailed
    );
    nowhere || how != How::Exited
}

/// The agent has spent what it spent: a step the computer ended after it keeps the figures
/// and nothing else.
fn cut(outcome: &mut Outcome) {
    if let Report::Agent(report) = &mut outcome.report {
        report.end = cut_end(report.end);
        report.result = None;
        report.invalid = Vec::new();
        report.head = None;
    }
    outcome.files = Vec::new();
}

/// How a step the computer ended is told: a limit that was hit and a sign-in that was refused
/// are still said, because they hold the account.
fn cut_end(said: AgentEnd) -> AgentEnd {
    match said {
        AgentEnd::UsageLimited { .. } | AgentEnd::CredentialRejected | AgentEnd::LeakedSecret => {
            said
        }
        AgentEnd::Finished
        | AgentEnd::TimedOut { .. }
        | AgentEnd::Crashed
        | AgentEnd::OutOfRoom
        | AgentEnd::ProviderFailed
        | AgentEnd::CutOff(_) => AgentEnd::CutOff(EnvDetail::EngineError),
    }
}

/// A step that was stopped before it said a cost did not cost nothing: nobody knows.
fn cost_known(how: How, ran: &AgentRan) -> bool {
    ran.cost_known && (how == How::Exited || ran.cost > Money::ZERO)
}

fn report(
    io: &InOut,
    role: Role,
    how: How,
    ran: AgentRan,
    head: Option<Head>,
    inputs_offered: Vec<String>,
) -> Outcome {
    let stopped = match how {
        How::Exited => None,
        How::Silent => Some(AgentEnd::TimedOut { no_progress: true }),
        How::Overtime => Some(AgentEnd::TimedOut { no_progress: false }),
        How::FromOutside => Some(cut_end(ran.end)),
    };
    let (result, invalid) = if stopped.is_some() {
        (None, Vec::new())
    } else {
        parse(role, ran.result.as_deref())
    };
    let cost_known = cost_known(how, &ran);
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
            inputs_offered,
            notes_cut: false,
            files: Vec::new(),
            usage: ran.usage,
            cost_known,
        })),
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_list_of_findings_is_not_a_file_the_agent_was_given() {
        assert!(says_nothing(b"[]") && says_nothing(b""));
        assert!(!says_nothing(b"# the brief"));
    }

    #[test]
    fn l27_a_stopped_step_that_never_said_its_cost_is_not_known_to_cost_nothing() {
        let mut ran = AgentRan {
            end: AgentEnd::Crashed,
            result: None,
            cost: Money::ZERO,
            tokens_in: 0,
            tokens_out: 0,
            cost_known: true,
            inputs_opened: Vec::new(),
            usage: Vec::new(),
            broken_lines: 0,
        };
        assert!(!cost_known(How::Silent, &ran));
        assert!(!cost_known(How::Overtime, &ran));
        assert!(cost_known(How::Exited, &ran));
        ran.cost = Money::from_units(1);
        assert!(cost_known(How::Silent, &ran));
        ran.cost_known = false;
        assert!(!cost_known(How::Exited, &ran));
    }

    #[test]
    fn l27_a_step_the_computer_ended_still_says_that_the_account_hit_its_limit() {
        let limit = AgentEnd::UsageLimited { resets: None };
        for said in [limit, AgentEnd::CredentialRejected] {
            assert_eq!(cut_end(said), said);
        }
        for said in [AgentEnd::Finished, AgentEnd::Crashed] {
            assert_eq!(cut_end(said), AgentEnd::CutOff(EnvDetail::EngineError));
        }
    }
}
