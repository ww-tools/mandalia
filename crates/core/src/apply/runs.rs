//! Runs and steps: starting a run for a ticket or a project pipeline, appending steps,
//! readiness by `needs`, cancelling a run, and approvals (spec 04 section 2).

use super::attempts::abort_attempt;
use super::{Handled, refuse};
use crate::command::{PROBE_COMMANDS, RefusalCode, Reply};
use crate::manifest::{Env, PipelineDef, StepKind};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::Artifact;
use crate::model::run::{Run, RunState, Step, StepSpec, StepState, Trigger};
use crate::model::ticket::{TicketKind, TicketState};
use crate::model::wait::WaitSubject;
use crate::pipeline;
use crate::state::State;
use crate::time::{Span, Time};
use crate::types::{
    BlobHash, CommitSha, GateStage, Network, PipelineRef, Profile, ProjectId, Role, RunId, StepId,
    StepName, TicketId,
};
use serde_json::json;
use std::collections::BTreeMap;

/// What a new step is made of; the rest comes from the policy.
pub(crate) struct NewStep {
    pub name: StepName,
    pub spec: StepSpec,
    pub needs: Vec<StepId>,
    pub labels: Vec<String>,
    pub inputs: Vec<String>,
    /// The step's own hard timeout, when it has one.
    pub timeout: Option<Span>,
    pub profile: Profile,
}

impl NewStep {
    pub(crate) fn new(name: &str, spec: StepSpec, profile: Profile) -> Option<NewStep> {
        Some(NewStep {
            name: StepName::parse(name).ok()?,
            spec,
            needs: Vec::new(),
            labels: Vec::new(),
            inputs: Vec::new(),
            timeout: None,
            profile,
        })
    }
}

/// The one way to probe: a step for a run of a project (no ticket), to be given to
/// [`append_step`]. When it has succeeded its `probed` holds an answer for every command.
/// `None` when there is nothing to run or too much (see [`PROBE_COMMANDS`]).
pub(crate) fn probe_step(at: CommitSha, env: Env, checks: Vec<String>) -> Option<NewStep> {
    // The setup is the project's own and is run whole; only the checks are counted.
    if env.setup.len() + checks.len() == 0 || checks.len() > PROBE_COMMANDS {
        return None;
    }
    let spec = StepSpec::Probe { at, env, checks };
    NewStep::new("probe", spec, Profile::Standard)
}

/// A run that does nothing but probe, on the project's main branch as it is now.
pub(super) fn start_probe_run(
    state: &mut State,
    project: &ProjectId,
    env: Env,
    checks: Vec<String>,
    now: Time,
) -> Handled {
    let Some(p) = state.active_project(project) else {
        return refuse(RefusalCode::UnknownProject, format!("no project {project}"));
    };
    let Some(at) = p.main.clone() else {
        return refuse(RefusalCode::WrongState, "the project has no saved code yet");
    };
    let Some(step) = probe_step(at, env, checks) else {
        return refuse(
            RefusalCode::InvalidRequest,
            format!("name between 1 and {PROBE_COMMANDS} commands"),
        );
    };
    let pipeline = PipelineRef::parse("probe").ok();
    let run = pipeline.and_then(|p| new_run(state, project, p, None, Trigger::Manual, now));
    match run.filter(|run| append_step(state, run, step, now).is_some()) {
        Some(run) => Ok(Reply::RunStarted(run)),
        None => refuse(RefusalCode::Inconsistent, "the run could not be made"),
    }
}

/// The capacity units, hard timeout and no-progress timeout of a step.
fn limits_of(
    state: &State,
    run: &Run,
    spec: &StepSpec,
    profile: Profile,
    own: Option<Span>,
) -> (u32, Span, Span) {
    let p = state.policy();
    let gate_time = |stages: &[GateStage]| {
        let total = stages
            .iter()
            .flat_map(|s| run.manifest.stage_gates(*s))
            .fold(Span::ZERO, |sum, g| sum.plus(g.timeout));
        if total > Span::ZERO {
            total
        } else {
            p.timeouts.gate
        }
    };
    match spec {
        StepSpec::Agent { role, .. } => (
            p.weights.agent,
            own.unwrap_or_else(|| p.hard_timeout(*role, profile)),
            p.timeouts.no_progress_agent,
        ),
        StepSpec::Review => (
            p.weights.agent,
            own.unwrap_or_else(|| p.hard_timeout(Role::Review, profile)),
            p.timeouts.no_progress_agent,
        ),
        StepSpec::Command { .. } => (
            p.weights.command,
            own.unwrap_or(p.timeouts.gate),
            p.timeouts.no_progress_command,
        ),
        StepSpec::Gates { stages, .. } => (
            p.weights.gates,
            own.unwrap_or_else(|| gate_time(stages)),
            p.timeouts.no_progress_command,
        ),
        StepSpec::Merge => (
            p.weights.gates,
            own.unwrap_or_else(|| gate_time(&[GateStage::Merge])),
            p.timeouts.no_progress_command,
        ),
        StepSpec::Probe { env, checks, .. } => {
            // Every command may take the longest a gate may; one more for making ready.
            let containers = env.setup.len() + checks.len() + 1;
            let most = (0..containers).fold(Span::ZERO, |sum, _| sum.plus(p.timeouts.gate));
            (
                p.weights.command,
                own.unwrap_or(most),
                p.timeouts.no_progress_command,
            )
        }
        StepSpec::Approval { .. } | StepSpec::Publish { .. } => {
            (0, p.timeouts.approval_wait, p.timeouts.approval_wait)
        }
    }
}

/// Adds a step to a run. It is `ready` when everything it needs has succeeded.
pub(crate) fn append_step(
    state: &mut State,
    run_id: &RunId,
    new: NewStep,
    now: Time,
) -> Option<StepId> {
    let run = state.run(run_id)?.clone();
    let (weight, timeout, no_progress) =
        limits_of(state, &run, &new.spec, new.profile, new.timeout);
    let id = state.meta_mut().counters.take_step();
    let ready = new.needs.iter().all(|n| {
        state
            .step(n)
            .is_some_and(|s| s.state == StepState::Succeeded)
    });
    let name = new.name.clone();
    state.put_step(
        id,
        Step {
            id,
            run: *run_id,
            name: new.name,
            state: if ready {
                StepState::Ready
            } else {
                StepState::Pending
            },
            needs: new.needs,
            labels: new.labels,
            weight,
            timeout,
            no_progress_timeout: no_progress,
            profile: new.profile,
            attempts: Vec::new(),
            env_failures_in_row: 0,
            not_before: None,
            skipped_once: false,
            spec: new.spec,
            inputs: new.inputs,
            summary: String::new(),
            handed_back: Vec::new(),
            probed: Vec::new(),
            carried: Vec::new(),
        },
    );
    if let Some(run) = state.run_mut(run_id) {
        run.steps.push(id);
    }
    state.emit(
        &format!("run/{run_id}"),
        EventKind::StepAppended,
        json!({ "step": id.to_string(), "name": name.as_str() }),
        Actor::Kernel,
        now,
    );
    Some(id)
}

/// A step produced a file: it is an artifact of the run, under its name, for the steps
/// after it to take as input and for `publish` to hand on.
pub(crate) fn record_artifact(
    state: &mut State,
    step: &Step,
    name: &str,
    blob: &BlobHash,
    now: Time,
) {
    let ticket = state.run_ticket(&step.run);
    let id = state.meta_mut().counters.take_artifact();
    state.put_artifact(
        id,
        Artifact {
            id,
            ticket,
            run: Some(step.run),
            step: Some(step.id),
            name: name.to_string(),
            blob: blob.clone(),
            created: now,
        },
    );
}

/// After a step failed for good, the steps that wait for it can never run: they are skipped.
pub(crate) fn skip_dependents(state: &mut State, run_id: &RunId) {
    loop {
        let Some(run) = state.run(run_id) else {
            return;
        };
        let doomed: Vec<StepId> = run
            .steps
            .iter()
            .filter_map(|id| state.step(id))
            .filter(|s| s.state == StepState::Pending)
            .filter(|s| {
                s.needs.iter().any(|n| {
                    state
                        .step(n)
                        .is_some_and(|d| matches!(d.state, StepState::Failed | StepState::Skipped))
                })
            })
            .map(|s| s.id)
            .collect();
        if doomed.is_empty() {
            return;
        }
        for id in doomed {
            if let Some(step) = state.step_mut(&id) {
                step.state = StepState::Skipped;
            }
        }
    }
}

/// Pending steps whose needs have all succeeded become ready.
pub(crate) fn refresh_ready(state: &mut State, run_id: &RunId) {
    let Some(run) = state.run(run_id) else {
        return;
    };
    let ready: Vec<StepId> = run
        .steps
        .iter()
        .filter_map(|id| state.step(id))
        .filter(|s| s.state == StepState::Pending)
        .filter(|s| {
            s.needs.iter().all(|n| {
                state
                    .step(n)
                    .is_some_and(|d| d.state == StepState::Succeeded)
            })
        })
        .map(|s| s.id)
        .collect();
    for id in ready {
        if let Some(step) = state.step_mut(&id) {
            step.state = StepState::Ready;
        }
    }
}

pub(super) fn new_run(
    state: &mut State,
    project: &ProjectId,
    pipeline: PipelineRef,
    ticket: Option<TicketId>,
    trigger: Trigger,
    now: Time,
) -> Option<RunId> {
    let manifest = state.project(project)?.manifest.clone();
    let id = state.meta_mut().counters.take_run();
    state.put_run(
        id,
        Run {
            id,
            project: project.clone(),
            pipeline,
            ticket,
            trigger,
            state: RunState::Running,
            steps: Vec::new(),
            created: now,
            finished: None,
            manifest,
        },
    );
    state.emit(
        &format!("run/{id}"),
        EventKind::RunStarted,
        json!({}),
        Actor::Kernel,
        now,
    );
    Some(id)
}

/// Starts the built-in pipeline of a ready ticket: its first step is made ready.
pub(crate) fn start_ticket_run(
    state: &mut State,
    ticket_id: &TicketId,
    now: Time,
) -> Option<RunId> {
    let ticket = state.ticket(ticket_id)?;
    let (project, profile) = (
        ticket.project.clone(),
        ticket.plan_profile.unwrap_or(ticket.profile),
    );
    let (pipeline, first) = match &ticket.kind {
        TicketKind::Change => (PipelineRef::Change, pipeline::first_step(false, profile)?),
        TicketKind::Task { .. } => (PipelineRef::Task, pipeline::first_step(true, profile)?),
        TicketKind::Question(_) | TicketKind::Todo => return None,
    };
    let run = new_run(
        state,
        &project,
        pipeline,
        Some(ticket_id.clone()),
        Trigger::Ticket,
        now,
    )?;
    append_step(state, &run, first, now)?;
    if let Some(t) = state.ticket_mut(ticket_id) {
        t.state = TicketState::Active;
        t.run = Some(run);
    }
    state.emit(
        &format!("ticket/{ticket_id}"),
        EventKind::TicketStarted,
        json!({ "run": run.to_string() }),
        Actor::Kernel,
        now,
    );
    Some(run)
}

pub(super) fn start_project_run(
    state: &mut State,
    project: &ProjectId,
    pipeline: &PipelineRef,
    now: Time,
) -> Handled {
    let Some(p) = state.active_project(project) else {
        return refuse(RefusalCode::UnknownProject, format!("no project {project}"));
    };
    let PipelineRef::Custom(id) = pipeline else {
        return refuse(
            RefusalCode::InvalidRequest,
            "the built-in pipelines run for a ticket, not on their own",
        );
    };
    let Some(def) = p.manifest.pipeline(id).cloned() else {
        return refuse(
            RefusalCode::UnknownPipeline,
            format!("{project} has no pipeline {id}"),
        );
    };
    match start_custom_run(state, project, &def, Trigger::Manual, now) {
        Some(run) => Ok(Reply::RunStarted(run)),
        None => refuse(RefusalCode::Inconsistent, "the run could not be made"),
    }
}

/// A project pipeline: every step is made at once, ready when its `needs` have succeeded.
pub(crate) fn start_custom_run(
    state: &mut State,
    project: &ProjectId,
    def: &PipelineDef,
    trigger: Trigger,
    now: Time,
) -> Option<RunId> {
    let run = new_run(
        state,
        project,
        PipelineRef::Custom(def.id.clone()),
        None,
        trigger,
        now,
    )?;
    let mut ids: BTreeMap<StepName, StepId> = BTreeMap::new();
    for step in &def.steps {
        let mut needs: Vec<StepId> = step
            .needs
            .iter()
            .filter_map(|n| ids.get(n).copied())
            .collect();
        // A step that declares an input waits for the step that produces it.
        for input in &step.inputs {
            let producer = def
                .steps
                .iter()
                .take_while(|s| s.id != step.id)
                .filter(|s| s.outputs().contains(input))
                .filter_map(|s| ids.get(&s.id).copied())
                .last();
            if let Some(producer) = producer.filter(|p| !needs.contains(p)) {
                needs.push(producer);
            }
        }
        let spec = match &step.kind {
            StepKind::Agent { brief } => StepSpec::Agent {
                role: Role::Perform,
                rework: None,
                conflict_resolution: false,
                brief: Some(brief.clone()),
            },
            StepKind::Command { run, outputs } => StepSpec::Command {
                run: run.clone(),
                network: Network::None,
                outputs: outputs.clone(),
            },
            StepKind::Gates { stage } => StepSpec::Gates {
                stages: vec![*stage],
                with_criteria: false,
            },
            StepKind::Approval {
                default_approved,
                deadline,
            } => StepSpec::Approval {
                default_approved: *default_approved,
                within: *deadline,
            },
            StepKind::Publish { outputs } => StepSpec::Publish {
                outputs: outputs.clone(),
            },
        };
        let new = NewStep {
            name: step.id.clone(),
            spec,
            needs,
            labels: step.runner_labels.clone(),
            inputs: step.inputs.clone(),
            timeout: step.timeout,
            profile: Profile::Standard,
        };
        let id = append_step(state, &run, new, now)?;
        ids.insert(step.id.clone(), id);
    }
    Some(run)
}

/// Ends a run whose steps are all terminal: failed if any step failed.
pub(crate) fn settle_run(state: &mut State, run_id: &RunId, now: Time) {
    let Some(run) = state.run(run_id) else {
        return;
    };
    if run.state.is_terminal() {
        return;
    }
    // Steps behind a failed one can never run: a run is never left half-pending.
    skip_dependents(state, run_id);
    let Some(run) = state.run(run_id) else {
        return;
    };
    let steps: Vec<StepState> = run
        .steps
        .iter()
        .filter_map(|id| state.step(id))
        .map(|s| s.state)
        .collect();
    if steps.iter().any(|s| !s.is_terminal()) {
        return;
    }
    let failed = steps.contains(&StepState::Failed);
    set_run_terminal(
        state,
        run_id,
        if failed {
            RunState::Failed
        } else {
            RunState::Succeeded
        },
        now,
    );
}

pub(crate) fn set_run_terminal(state: &mut State, run_id: &RunId, to: RunState, now: Time) {
    if let Some(run) = state.run_mut(run_id) {
        run.state = to;
        run.finished = Some(now);
    }
    state.emit(
        &format!("run/{run_id}"),
        EventKind::RunFinished,
        json!({ "state": format!("{to:?}") }),
        Actor::Kernel,
        now,
    );
    super::drafts::run_ended(state, run_id, now);
}

/// Stops a run: running attempts are told to stop, the steps are cancelled, its waits end.
pub(crate) fn cancel_run(state: &mut State, run_id: &RunId, now: Time) {
    let Some(run) = state.run(run_id) else {
        return;
    };
    let steps = run.steps.clone();
    for id in steps {
        if let Some(attempt) = state.live_attempt_of(&id).map(|a| a.id) {
            abort_attempt(state, &attempt, now);
        }
        state.clear_waits(&WaitSubject::Step(id));
        state.clear_waits(&WaitSubject::Approval(id));
        state.meta_mut().holds.remove(&id);
        if let Some(step) = state.step_mut(&id)
            && !step.state.is_terminal()
        {
            step.state = StepState::Cancelled;
        }
    }
    if state.run(run_id).is_some_and(|r| !r.state.is_terminal()) {
        set_run_terminal(state, run_id, RunState::Cancelled, now);
    }
}

pub(super) fn approve(state: &mut State, step_id: &StepId, approved: bool, now: Time) -> Handled {
    let Some(step) = state.step(step_id) else {
        return refuse(RefusalCode::UnknownStep, format!("no step {step_id}"));
    };
    if !matches!(step.spec, StepSpec::Approval { .. }) {
        return refuse(
            RefusalCode::NotAnApproval,
            format!("{step_id} is not an approval"),
        );
    }
    if step.state != StepState::Running {
        return refuse(
            RefusalCode::WrongState,
            format!("{step_id} is not waiting for an answer"),
        );
    }
    resolve_approval(state, step_id, approved, now);
    Ok(Reply::Done)
}

/// An approval was decided by a person, or by its default at the deadline.
pub(crate) fn resolve_approval(state: &mut State, step_id: &StepId, approved: bool, now: Time) {
    state.clear_waits(&WaitSubject::Approval(*step_id));
    if approved {
        pipeline::advance(
            state,
            step_id,
            &crate::model::attempt::Outcome::Ok,
            &pipeline::Facts::none(),
            now,
        );
        return;
    }
    let Some(step) = state.step_mut(step_id) else {
        return;
    };
    step.state = StepState::Failed;
    let run = step.run;
    let ticket = state.run_ticket(&run);
    settle_run(state, &run, now);
    if let Some(ticket) = ticket {
        super::tickets::park_ticket(state, &ticket, "an approval was rejected", Vec::new(), now);
    }
}
