//! What a runner is asked to do for a step: the typed work in an assignment (spec 03
//! section 6). Built from the state at the moment of the lease, so rework briefs and
//! known gate results are current.

use super::refuse;
use super::reports::base_is_main;
use crate::command::{
    AgentWork, Answered, BriefCheck, BriefInputs, BriefTask, CheckResult, CommandWork, MergeWork,
    OpenRequest, OutputFile, ProbeWork, RefusalCode, Stood, Tried, VerifyWork, Work, WorkspaceMode,
    WorkspaceSpec,
};
use crate::manifest::Env;
use crate::model::gate::GateResult;
use crate::model::infra::Artifact;
use crate::model::run::{Run, Step, StepSpec};
use crate::model::ticket::{Ticket, TicketKind};
use crate::output::Criterion;
use crate::state::State;
use crate::types::{
    CommitSha, ConfigHash, GateId, GateStage, Network, Profile, ProjectId, Role, StepId, TicketId,
    TreeHash,
};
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
            branch: Some(branch.clone()),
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
                Role::Intake | Role::Onboard | Role::Diagnose | Role::Perform => look(&base),
            };
            let mut inputs = brief_inputs(state, run, ticket, &base, head.clone());
            inputs.step_brief = brief.clone();
            inputs.conflict = *conflict_resolution;
            inputs.inputs = inputs_of(state, step);
            if ticket.is_none() && *role == Role::Perform {
                inputs.title = format!("The step {}", step.name);
                inputs.body = inputs.step_brief.take().unwrap_or_default();
            }
            if *role == Role::Intake {
                inputs.draft = super::drafts::brief_input(state, &run.id);
            }
            hand_over(state, step, ticket, *role, &mut inputs);
            Ok(agent(state, step, *role, ws, inputs, run))
        }
        StepSpec::Review => review_step(state, step, run, ticket, &base, head),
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
            let ws = on_the_change(state, ticket, ws);
            Ok(verify_work(state, run, ticket, ws, stages, *with_criteria))
        }
        StepSpec::Merge => {
            let Some(branch) = branch else {
                return refuse(RefusalCode::Inconsistent, "a merge step needs a ticket");
            };
            Ok(merge_work(state, run, ticket, branch, base))
        }
        StepSpec::Probe { at, env, checks } => Ok(probe_work(state, at, env, checks)),
        StepSpec::Approval { .. } | StepSpec::Publish { .. } => refuse(
            RefusalCode::Inconsistent,
            "approval and publish steps run in the kernel, not on a runner",
        ),
    }
}

/// A probe's commands, each with the longest a gate may take.
fn probe_work(state: &State, at: &CommitSha, env: &Env, checks: &[String]) -> Built {
    Built {
        work: Work::Probe(Box::new(ProbeWork {
            at: at.clone(),
            env: env.clone(),
            checks: checks.to_vec(),
            limit: state.policy().timeouts.gate,
        })),
        agent: None,
    }
}

/// Where `verify` looks: the head, with the commit it is built on as the base. A branch that
/// is behind takes main in first, and is then checked as it is.
fn on_the_change(state: &State, ticket: Option<&Ticket>, ws: WorkspaceSpec) -> WorkspaceSpec {
    match ticket.and_then(|t| state.change(&t.id)) {
        Some(change) if change.behind => WorkspaceSpec {
            checkout: None,
            merge_base_first: true,
            ..ws
        },
        Some(change) => WorkspaceSpec {
            base: change.base.clone(),
            ..ws
        },
        None => ws,
    }
}

/// The candidate: the branch on top of main, checked with the `merge` gates.
fn merge_work(
    state: &State,
    run: &Run,
    ticket: Option<&Ticket>,
    branch: String,
    onto: CommitSha,
) -> Built {
    let (known, known_trees) = merge_known(state, run);
    let mut input = VerifyInput::new(&run.manifest, &[GateStage::Merge], Vec::new(), known, false);
    input.flags.repair = ticket.is_some_and(|t| t.repair);
    Built {
        work: Work::MergeCandidate(Box::new(MergeWork {
            branch,
            onto,
            env: run.manifest.env.clone(),
            input,
            known_trees,
        })),
        agent: None,
    }
}

/// Every role that only reads main gets it at one commit, with or without a request.
fn look(base: &CommitSha) -> Option<WorkspaceSpec> {
    (*base != CommitSha::zero()).then(|| WorkspaceSpec {
        branch: None,
        base: base.clone(),
        checkout: Some(base.clone()),
        mode: WorkspaceMode::ReadOnly,
        merge_base_first: false,
    })
}

fn review_step(
    state: &State,
    step: &Step,
    run: &Run,
    ticket: Option<&Ticket>,
    base: &CommitSha,
    head: Option<CommitSha>,
) -> Result<Built, crate::command::Refusal> {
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
    let ws = if task {
        look(base)
    } else {
        ticket.map(|t| WorkspaceSpec {
            branch: Some(format!("t/{}", t.id)),
            base: base.clone(),
            checkout: head.clone(),
            mode: WorkspaceMode::ReadOnly,
            merge_base_first: false,
        })
    };
    let mut inputs = brief_inputs(state, run, ticket, base, head);
    if task {
        inputs.inputs = files_of(state.run_artifacts(&run.id));
    }
    hand_over(state, step, ticket, Role::Review, &mut inputs);
    Ok(agent(state, step, Role::Review, ws, inputs, run))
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
    let mut input = VerifyInput::new(&run.manifest, stages, criteria, known, true);
    input.flags.repair = ticket.is_some_and(|t| t.repair);
    // The fix of a flaky test changes a test that passes on the base, now and then.
    let fixes_flake = ticket.is_some_and(|t| {
        state
            .flakes()
            .iter()
            .any(|f| f.ticket.as_ref() == Some(&t.id))
    });
    input.flags.new_tests_must_fail_on_base &= !fixes_flake;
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
            cost_cap: super::attempts::cost_cap(state, run.ticket.as_ref(), step.profile),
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
    let manifest = &run.manifest;
    let checks = [GateStage::Fast, GateStage::Full]
        .into_iter()
        .flat_map(|stage| {
            manifest
                .stage_gates(stage)
                .into_iter()
                .map(move |g| BriefCheck {
                    id: g.id.to_string(),
                    stage,
                    run: g.run.clone(),
                })
        })
        .collect();
    let tasks = manifest
        .tasks
        .iter()
        .map(|t| BriefTask {
            id: t.id.to_string(),
            run: t.run.clone(),
        })
        .collect();
    BriefInputs {
        project: Some(run.project.clone()),
        request_id: ticket.map(|t| t.id.clone()),
        title: ticket.map(|t| t.title.clone()).unwrap_or_default(),
        body: ticket.map(|t| t.body.clone()).unwrap_or_default(),
        criteria: ticket.map(|t| t.criteria.clone()).unwrap_or_default(),
        base: Some(base.clone()),
        head,
        decided_by_tools: class_names(state, &run.project, true),
        known_classes: class_names(state, &run.project, false),
        checks,
        tasks,
        failures: ticket.map_or(0, Ticket::work_failures),
        artifact: ticket.and_then(|t| match &t.kind {
            TicketKind::Task { artifact, .. } => Some(artifact.clone()),
            TicketKind::Change | TicketKind::Question(_) | TicketKind::Todo => None,
        }),
        notes_file: manifest.brief_notes.clone(),
        ..BriefInputs::default()
    }
}

/// How each criterion stands for the reviewer: what `verify` ran passed or failed, and a
/// file or a sentence is for the reviewer to judge.
fn stood(t: &Ticket) -> Vec<Stood> {
    let one = |(index, criterion): (usize, &Criterion)| {
        let ran = match criterion {
            Criterion::Command { .. } | Criterion::Test { .. } => {
                t.criteria_results.iter().find(|r| r.index == index)
            }
            Criterion::Artifact { .. } | Criterion::Judgement { .. } => None,
        };
        match ran {
            Some(r) if r.passed => Stood::Passed,
            Some(r) => Stood::Failed(r.detail.clone()),
            None => Stood::ForYouToJudge,
        }
    };
    t.criteria.iter().enumerate().map(one).collect()
}

/// Every finished attempt at a request, in order.
fn history(state: &State, ticket: &TicketId) -> Vec<Tried> {
    state
        .attempts()
        .values()
        .filter(|a| a.ticket.as_ref() == Some(ticket) && !a.is_live())
        .map(|a| Tried {
            step: state
                .step(&a.step)
                .map(|s| s.name.to_string())
                .unwrap_or_default(),
            profile: a.profile,
            outcome: a.outcome().copied(),
            refused: a.refused.clone(),
            checks: state
                .gate_results()
                .iter()
                .filter(|r| r.attempt == Some(a.id))
                .map(|r| CheckResult {
                    id: r.key.gate.to_string(),
                    passed: r.pass,
                    failing_tests: r.failing_tests.iter().map(ToString::to_string).collect(),
                })
                .collect(),
            findings: a.findings.clone(),
            cost: a.cost,
        })
        .collect()
}

/// A stored result as the plan takes it.
fn known_gate(result: &GateResult, on: Side) -> KnownGate {
    KnownGate {
        gate: result.key.gate.clone(),
        config: result.key.config.clone(),
        on,
        run: GateRun {
            pass: result.pass,
            failing_tests: result.failing_tests.clone(),
            reused: true,
        },
    }
}

/// The stored result of a gate on a tree that may be reused (L17).
fn stored<'a>(
    state: &'a State,
    tree: &TreeHash,
    gate: &GateId,
    config: &ConfigHash,
) -> Option<&'a GateResult> {
    state.gate_results().iter().find(|r| {
        !r.excused && &r.key.tree == tree && &r.key.gate == gate && &r.key.config == config
    })
}

/// How much of a class's first claim a brief shows.
const CLAIM_SHOWN: usize = 80;

/// The project's finding classes as words for a brief: those a tool now decides, or the
/// named ones a reviewer may still report. The newest fifty.
fn class_names(state: &State, project: &ProjectId, decided: bool) -> Vec<String> {
    let mut names: Vec<String> = state
        .finding_classes()
        .iter()
        .rev()
        .filter(|c| &c.project == project && c.decided_by_tool == decided)
        .filter(|c| decided || c.slug.is_some())
        .take(50)
        .map(|c| {
            // One short line each: fifty whole claims would swamp the brief.
            let words: Vec<&str> = c.claim.split_whitespace().collect();
            let claim: String = words.join(" ").chars().take(CLAIM_SHOWN).collect();
            match &c.slug {
                Some(slug) => format!("{slug}: {claim}"),
                None => claim,
            }
        })
        .collect();
    names.reverse();
    names
}

/// Stored gate results `verify` may reuse: on the head's tree, and on the base's when it is
/// still main. A head that is about to take main in has no tree yet.
fn known_results(
    state: &State,
    run: &Run,
    ticket: Option<&Ticket>,
    stages: &[GateStage],
) -> Vec<KnownGate> {
    let change = ticket.and_then(|t| state.change(&t.id));
    let head_tree = change.filter(|c| !c.behind).map(|c| c.tree.clone());
    let project = state.project(&run.project);
    let on_main = change.is_some_and(|c| c.behind || base_is_main(state, &run.id, Some(&c.base)));
    let base_tree = project
        .and_then(|p| p.main_tree.clone())
        .filter(|_| on_main);
    let mut out = Vec::new();
    for gate in stages.iter().flat_map(|s| run.manifest.stage_gates(*s)) {
        let config = gate.config_hash(&run.manifest.env);
        for (tree, on) in [(&head_tree, Side::Head), (&base_tree, Side::Base)] {
            let found = tree
                .as_ref()
                .and_then(|tree| stored(state, tree, &gate.id, &config));
            out.extend(found.map(|r| known_gate(r, on)));
        }
    }
    out
}

/// How many trees of one merge gate are handed to a runner, the newest first.
const KNOWN_TREES: usize = 100;

/// For the candidate: what is known of main's tree, and of every tree a merge gate has run
/// on, for whichever one the runner builds (L17).
fn merge_known(state: &State, run: &Run) -> (Vec<KnownGate>, Vec<(TreeHash, KnownGate)>) {
    let main_tree = state
        .project(&run.project)
        .and_then(|p| p.main_tree.clone());
    let (mut base, mut trees) = (Vec::new(), Vec::new());
    for gate in run.manifest.stage_gates(GateStage::Merge) {
        let config = gate.config_hash(&run.manifest.env);
        let found = main_tree
            .as_ref()
            .and_then(|tree| stored(state, tree, &gate.id, &config));
        base.extend(found.map(|r| known_gate(r, Side::Base)));
        let mut results: Vec<&GateResult> = state
            .gate_results()
            .iter()
            .filter(|r| !r.excused && r.key.gate == gate.id && r.key.config == config)
            .collect();
        results.sort_by_key(|r| std::cmp::Reverse(r.at));
        trees.extend(
            results
                .iter()
                .take(KNOWN_TREES)
                .map(|r| (r.key.tree.clone(), known_gate(r, Side::Head))),
        );
    }
    (base, trees)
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
    inputs.refused = if step.handed_back.is_empty() {
        step.carried.clone()
    } else {
        step.handed_back.clone()
    };
    if role == Role::Intake {
        inputs.open_requests = open_requests(state, inputs.project.as_ref());
    }
    let Some(t) = ticket else {
        return;
    };
    match role {
        Role::Implement | Role::Perform => inputs.previous_findings = t.rework.clone(),
        Role::Diagnose => {
            inputs.previous_findings = t.rework.clone();
            inputs.history = history(state, &t.id);
        }
        Role::Review => {
            inputs.previous_findings = t.review_findings.clone();
            inputs.criteria_results = stood(t);
        }
        Role::Intake | Role::Onboard => {}
    }
    for asked in state.tickets().values() {
        if let TicketKind::Question(q) = &asked.kind
            && (q.asked_by.as_ref() == Some(&t.id) || t.deps.contains(&asked.id))
            && let Some(a) = &q.answer
        {
            inputs.answers.push(Answered {
                question: asked.title.clone(),
                option: q.options.get(a.choice).cloned().unwrap_or_default(),
                note: a.note.clone(),
            });
        }
    }
}

fn open_requests(state: &State, project: Option<&ProjectId>) -> Vec<OpenRequest> {
    state
        .tickets()
        .values()
        .filter(|t| Some(&t.project) == project && !t.state.is_closed())
        .filter(|t| matches!(t.kind, TicketKind::Change | TicketKind::Task { .. }))
        .map(|t| OpenRequest {
            id: t.id.clone(),
            title: t.title.clone(),
        })
        .collect()
}
