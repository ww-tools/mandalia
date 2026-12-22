//! What a runner is asked to do for a step: the typed work in an assignment (spec 03
//! section 6). Built from the state at the moment of the lease, so rework briefs and
//! known gate results are current.

use super::refuse;
use crate::command::{
    AgentWork, BriefInputs, CommandWork, MergeWork, OutputFile, RefusalCode, VerifyWork, Work,
    WorkspaceMode, WorkspaceSpec,
};
use crate::model::infra::Artifact;
use crate::model::run::{Run, Step, StepSpec};
use crate::model::ticket::{Ticket, TicketKind};
use crate::state::State;
use crate::types::{CommitSha, GateStage, Network, Profile, Role, StepId};
use crate::verify_plan::{GateRun, KnownGate, Side, VerifyInput};

pub(crate) struct Built {
    pub work: Work,
    /// Set for agent steps: the role and profile whose settings pick the account.
    pub agent: Option<(Role, Profile)>,
}

pub(crate) fn build(state: &State, step_id: &StepId) -> Result<Built, crate::command::Refusal> {
    let Some(step) = state.step(step_id) else {
        return refuse(RefusalCode::UnknownStep, format!("no step {step_id}"));
    };
    let Some(run) = state.run(&step.run) else {
        return refuse(RefusalCode::UnknownRun, format!("no run {}", step.run));
    };
    let ticket = run.ticket.as_ref().and_then(|t| state.ticket(t));
    let base = state
        .project(&run.project)
        .and_then(|p| p.main.clone())
        .unwrap_or_else(CommitSha::zero);
    let branch = ticket.map(|t| format!("t/{}", t.id));
    let head = ticket
        .and_then(|t| state.change(&t.id))
        .map(|c| c.head.clone());
    let workspace = |mode, checkout: Option<CommitSha>, merge_base_first| {
        branch.as_ref().map(|branch| WorkspaceSpec {
            branch: branch.clone(),
            base: base.clone(),
            checkout,
            mode,
            merge_base_first,
        })
    };
    match &step.spec {
        StepSpec::Agent {
            role,
            conflict_resolution,
            brief,
            rework: _,
        } => {
            let ws = match role {
                Role::Implement => workspace(WorkspaceMode::ReadWrite, None, *conflict_resolution),
                Role::Review => workspace(WorkspaceMode::ReadOnly, head.clone(), false),
                Role::Intake | Role::Onboard | Role::Diagnose | Role::Perform => None,
            };
            let mut inputs = brief_inputs(state, run, ticket, &base, head.clone());
            inputs.step_brief = brief.clone();
            inputs.inputs = inputs_of(state, step);
            hand_over(state, step, ticket, *role, &mut inputs);
            Ok(agent(state, step, *role, ws, inputs, run))
        }
        StepSpec::Review => {
            let task = ticket.is_some_and(|t| matches!(t.kind, TicketKind::Task { .. }));
            if !task
                && !ticket
                    .and_then(|t| state.change(&t.id))
                    .is_some_and(|c| c.verified)
            {
                return refuse(
                    RefusalCode::Inconsistent,
                    "a review step needs a head that passed verify (L15)",
                );
            }
            // A task has no branch: its reviewer reads the files the worker produced.
            let ws = (!task)
                .then(|| workspace(WorkspaceMode::ReadOnly, head.clone(), false))
                .flatten();
            let mut inputs = brief_inputs(state, run, ticket, &base, head);
            if task {
                inputs.inputs = files_of(state.run_artifacts(&run.id));
            }
            hand_over(state, step, ticket, Role::Review, &mut inputs);
            Ok(agent(state, step, Role::Review, ws, inputs, run))
        }
        StepSpec::Command {
            run: command,
            network,
            outputs,
        } => Ok(Built {
            work: Work::Command(Box::new(CommandWork {
                run: command.clone(),
                env: run.manifest.env.clone(),
                network: *network,
                inputs: inputs_of(state, step),
                outputs: outputs.clone(),
                workspace: workspace(WorkspaceMode::ReadWrite, None, false),
            })),
            agent: None,
        }),
        StepSpec::Gates {
            stages,
            with_criteria,
        } => {
            let Some(ws) = workspace(WorkspaceMode::ReadOnly, head, false) else {
                return refuse(RefusalCode::Inconsistent, "a verify step needs a ticket");
            };
            Ok(verify_work(state, run, ticket, ws, stages, *with_criteria))
        }
        StepSpec::Merge => {
            let Some(branch) = branch else {
                return refuse(RefusalCode::Inconsistent, "a merge step needs a ticket");
            };
            let known = merge_known(state, run, ticket, &base);
            let input =
                VerifyInput::new(&run.manifest, &[GateStage::Merge], Vec::new(), known, false);
            Ok(Built {
                work: Work::MergeCandidate(Box::new(MergeWork {
                    branch,
                    onto: base,
                    env: run.manifest.env.clone(),
                    input,
                })),
                agent: None,
            })
        }
        StepSpec::Approval { .. } | StepSpec::Publish { .. } => refuse(
            RefusalCode::Inconsistent,
            "approval and publish steps run in the kernel, not on a runner",
        ),
    }
}

/// `verify`: the stages' gates on the branch head, then the ticket's criteria.
fn verify_work(
    state: &State,
    run: &Run,
    ticket: Option<&Ticket>,
    workspace: WorkspaceSpec,
    stages: &[GateStage],
    with_criteria: bool,
) -> Built {
    let criteria = match (with_criteria, ticket) {
        (true, Some(t)) => t.criteria.clone(),
        (true, None) | (false, _) => Vec::new(),
    };
    let known = known_results(state, run, ticket, stages);
    let input = VerifyInput::new(&run.manifest, stages, criteria, known, true);
    Built {
        work: Work::Verify(Box::new(VerifyWork {
            workspace,
            env: run.manifest.env.clone(),
            input,
        })),
        agent: None,
    }
}

/// The artifacts a step declared as inputs, as the producing steps stored them.
fn inputs_of(state: &State, step: &Step) -> Vec<OutputFile> {
    files_of(
        step.inputs
            .iter()
            .filter_map(|name| state.run_artifact(&step.run, name))
            .collect(),
    )
}

fn files_of(artifacts: Vec<&Artifact>) -> Vec<OutputFile> {
    artifacts
        .into_iter()
        .map(|a| OutputFile {
            name: a.name.clone(),
            blob: a.blob.clone(),
        })
        .collect()
}

fn agent(
    state: &State,
    step: &Step,
    role: Role,
    workspace: Option<WorkspaceSpec>,
    brief: BriefInputs,
    run: &Run,
) -> Built {
    let settings = state.policy().settings_for(role, step.profile);
    Built {
        work: Work::Agent(Box::new(AgentWork {
            role,
            profile: step.profile,
            account: settings.account.clone(),
            model: settings.model.clone(),
            max_turns: settings.max_turns,
            workspace,
            brief,
            network: Network::Open,
            env: run.manifest.env.clone(),
        })),
        agent: Some((role, step.profile)),
    }
}

fn brief_inputs(
    state: &State,
    run: &Run,
    ticket: Option<&Ticket>,
    base: &CommitSha,
    head: Option<CommitSha>,
) -> BriefInputs {
    let commands = |stage| {
        run.manifest
            .stage_gates(stage)
            .iter()
            .map(|g| g.run.clone())
            .collect::<Vec<_>>()
    };
    BriefInputs {
        request_id: ticket.map(|t| t.id.clone()),
        title: ticket.map(|t| t.title.clone()).unwrap_or_default(),
        body: ticket.map(|t| t.body.clone()).unwrap_or_default(),
        criteria: ticket.map(|t| t.criteria.clone()).unwrap_or_default(),
        base: Some(base.clone()),
        head,
        decided_by_tools: state
            .finding_classes()
            .iter()
            .filter(|c| c.project == run.project && c.decided_by_tool)
            .map(|c| c.class.to_string())
            .collect(),
        fast_gate_commands: commands(GateStage::Fast),
        full_gate_commands: commands(GateStage::Full),
        ..BriefInputs::default()
    }
}

/// Stored gate results the plan may reuse (L17): on the head's tree and on the base's tree.
fn known_results(
    state: &State,
    run: &Run,
    ticket: Option<&Ticket>,
    stages: &[GateStage],
) -> Vec<KnownGate> {
    let head_tree = ticket
        .and_then(|t| state.change(&t.id))
        .map(|c| c.tree.clone());
    let base_tree = state
        .project(&run.project)
        .and_then(|p| p.main_tree.clone());
    let mut out = Vec::new();
    for gate in stages.iter().flat_map(|s| run.manifest.stage_gates(*s)) {
        let config = gate.config_hash(&run.manifest.env);
        for (tree, on) in [(&head_tree, Side::Head), (&base_tree, Side::Base)] {
            let found = tree.as_ref().and_then(|tree| {
                state.gate_results().iter().find(|r| {
                    &r.key.tree == tree && r.key.gate == gate.id && r.key.config == config
                })
            });
            if let Some(result) = found {
                out.push(KnownGate {
                    gate: gate.id.clone(),
                    config: config.clone(),
                    on,
                    run: GateRun {
                        pass: result.pass,
                        failing_tests: result.failing_tests.clone(),
                        reused: true,
                    },
                });
            }
        }
    }
    out
}

/// What this step is handed beyond the request itself (spec 04 sections 2 and 7, spec 12
/// section 2): the findings to fix, the findings the next review checks first, the reasons
/// a refused result is handed back, how each criterion stood, and what a person answered.
fn hand_over(
    state: &State,
    step: &Step,
    ticket: Option<&Ticket>,
    role: Role,
    inputs: &mut BriefInputs,
) {
    let Some(t) = ticket else {
        return;
    };
    let mut notes: Vec<String> = Vec::new();
    match role {
        Role::Implement | Role::Diagnose | Role::Perform => {
            inputs.previous_findings = t.rework.clone()
        }
        Role::Review => {
            inputs.previous_findings = t.review_findings.clone();
            inputs.criteria_results = t.criteria_results.clone();
        }
        Role::Intake | Role::Onboard => {}
    }
    if role == Role::Diagnose {
        notes.push(format!(
            "The work has failed {} times and cost {} so far.",
            t.work_failures(),
            t.cost
        ));
    }
    for answered in state.tickets().values() {
        if let TicketKind::Question(q) = &answered.kind
            && q.asked_by.as_ref() == Some(&t.id)
            && let Some(a) = &q.answer
        {
            let option = q.options.get(a.choice).map_or("", String::as_str);
            notes.push(format!(
                "Answer to \"{}\": {option}. {}",
                answered.title, a.note
            ));
        }
    }
    if !step.handed_back.is_empty() {
        notes.push(format!(
            "Your last result was refused: {}. Fix exactly that.",
            step.handed_back.join("; ")
        ));
    }
    inputs.notes = notes.join("\n");
}

/// Gate results the candidate may reuse: when it was built before on the same main, it is the
/// same tree, so what ran on it is not run again (L17).
fn merge_known(
    state: &State,
    run: &Run,
    ticket: Option<&Ticket>,
    main: &CommitSha,
) -> Vec<KnownGate> {
    let Some(candidate) = ticket
        .and_then(|t| state.change(&t.id))
        .and_then(|c| c.candidate.clone())
        .filter(|c| &c.base == main)
    else {
        return Vec::new();
    };
    run.manifest
        .stage_gates(GateStage::Merge)
        .into_iter()
        .filter_map(|gate| {
            let config = gate.config_hash(&run.manifest.env);
            let found = state.gate_results().iter().find(|r| {
                r.key.tree == candidate.tree && r.key.gate == gate.id && r.key.config == config
            })?;
            Some(KnownGate {
                gate: gate.id.clone(),
                config,
                on: Side::Head,
                run: GateRun {
                    pass: found.pass,
                    failing_tests: found.failing_tests.clone(),
                    reused: true,
                },
            })
        })
        .collect()
}
