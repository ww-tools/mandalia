//! Property tests (the M1 exit criterion): random command sequences over a small world, with
//! the invariants checked after every command and `apply` never panicking. The world has two
//! projects (one the kernel project), two runners, and every outcome class a runner can report,
//! plus duplicate, late and wrong-runner reports, cancels, usage readings and time jumps.

#[cfg(test)]
mod tests {
    use crate::apply::apply;
    use crate::command::{
        AccountReading, AgentEnd, AgentReport, Assignment, Command, MergeReport, NewKind,
        NewTicket, Reply, Report, Work,
    };
    use crate::invariants;
    use crate::manifest::Manifest;
    use crate::model::account::{Reading, UsageWindow};
    use crate::model::attempt::{EnvDetail, Markers, Outcome};
    use crate::model::run::{StepSpec, StepState};
    use crate::model::ticket::{TicketKind, TicketState};
    use crate::output::{
        AgentClaim, AgentOutput, DiagnoseOutput, DraftRequest, ImplementOutput, Question,
        ReviewOutput,
    };
    use crate::policy::Policy;
    use crate::sim::{
        World, agent_report, command_criterion, failing_facts, finding, gated_manifest, hex,
        pass_facts,
    };
    use crate::state::State;
    use crate::time::{Money, Span};
    use crate::types::{
        AccountId, AttemptId, CommitSha, PipelineRef, Priority, Profile, ProjectId, Role, RunnerId,
        ScheduleId, ServiceId, StepId, TicketId, TreeHash,
    };
    use crate::verify_plan::{DiffFacts, VerifyFacts};
    use proptest::prelude::*;

    /// What the second project declares besides its gates: two pipelines (one with an
    /// approval and an artifact hand-off, one that fails), an hourly schedule and a service.
    const WORKFLOWS: &str = r#"
schema = 1
key = "SITE"

[[pipeline]]
id = "release"
  [[pipeline.step]]
  id = "make"
  executor = "command"
  run = "make report"
  outputs = ["report.txt"]
  [[pipeline.step]]
  id = "sign"
  executor = "approval"
  needs = ["make"]
  deadline_hours = 1
  [[pipeline.step]]
  id = "file"
  executor = "agent"
  needs = ["sign"]
  inputs = ["report.txt"]
  brief = "File the report."
  [[pipeline.step]]
  id = "ship"
  executor = "publish"
  needs = ["file"]
  outputs = ["report.txt"]

[[pipeline]]
id = "lonely"
  [[pipeline.step]]
  id = "first"
  executor = "command"
  run = "false"
  [[pipeline.step]]
  id = "second"
  executor = "command"
  needs = ["first"]
  run = "true"

[[schedule]]
id = "hourly"
cron = "0 * * * *"
start = { pipeline = "lonely" }
overlap = "queue"
catch_up = "one"

[[service]]
id = "web"
run = "serve"
health = { http = "/up", interval_s = 10 }
restart = { max_per_hour = 2 }
auto_deploy = true
"#;

    #[derive(Clone, Debug)]
    enum Op {
        Create {
            project: u8,
            title: u8,
            priority: u8,
            kind: u8,
        },
        Claim(u8),
        Heartbeat {
            runner: u8,
            progress: bool,
        },
        Report {
            pick: u8,
            how: u8,
            cost: u8,
            twice: bool,
        },
        LateReport {
            pick: u8,
            runner: u8,
        },
        Cancel(u8),
        Usage {
            percent: u8,
            hours: u8,
        },
        Jump(u32),
        /// A long time passes (days), so that retention can bite.
        Leap(u16),
        Prune,
        Tick,
        Answer {
            pick: u8,
            choice: u8,
        },
        Restart(u8),
        Pause(bool),
        Probe(bool),
        /// Store (true) or remove the scripted account's credential.
        Credential(bool),
        Settle(u8),
        StartRun(u8),
        Approve {
            pick: u8,
            yes: bool,
        },
        Service(bool),
        Observe {
            healthy: bool,
            new: bool,
        },
        Schedule(bool),
        MainMoved(u8),
        /// Ask for a draft (true) or for a project to be read.
        Ask(bool),
    }

    fn op() -> impl Strategy<Value = Op> {
        let jump = prop_oneof![
            4 => 1_u32..120,
            2 => 120_u32..1_500,
            1 => 1_500_u32..3_600,
        ];
        prop_oneof![
            4 => (0_u8..2, 0_u8..6, 0_u8..4, 0_u8..8).prop_map(|(project, title, priority, kind)| Op::Create { project, title, priority, kind }),
            5 => (0_u8..2).prop_map(Op::Claim),
            3 => (0_u8..2, any::<bool>()).prop_map(|(runner, progress)| Op::Heartbeat { runner, progress }),
            8 => (any::<u8>(), 0_u8..15, 0_u8..4, any::<bool>()).prop_map(|(pick, how, cost, twice)| Op::Report { pick, how, cost, twice }),
            1 => (any::<u8>(), 0_u8..2).prop_map(|(pick, runner)| Op::LateReport { pick, runner }),
            1 => any::<u8>().prop_map(Op::Cancel),
            1 => (0_u8..101, 0_u8..8).prop_map(|(percent, hours)| Op::Usage { percent, hours }),
            4 => jump.prop_map(Op::Jump),
            1 => (31_u16..800).prop_map(Op::Leap),
            2 => Just(Op::Prune),
            6 => Just(Op::Tick),
            1 => (any::<u8>(), 0_u8..3).prop_map(|(pick, choice)| Op::Answer { pick, choice }),
            1 => any::<u8>().prop_map(Op::Restart),
            1 => any::<bool>().prop_map(Op::Pause),
            1 => any::<bool>().prop_map(Op::Probe),
            1 => any::<bool>().prop_map(Op::Credential),
            3 => any::<u8>().prop_map(Op::Settle),
            2 => any::<u8>().prop_map(Op::StartRun),
            2 => (any::<u8>(), any::<bool>()).prop_map(|(pick, yes)| Op::Approve { pick, yes }),
            1 => any::<bool>().prop_map(Op::Service),
            3 => (any::<bool>(), any::<bool>()).prop_map(|(healthy, new)| Op::Observe { healthy, new }),
            1 => any::<bool>().prop_map(Op::Schedule),
            1 => any::<u8>().prop_map(Op::MainMoved),
        ]
    }

    /// The same, with drafts and project setups among the work, and reports often enough
    /// that their steps fail outside as often as is allowed.
    fn asking_op() -> impl Strategy<Value = Op> {
        let report =
            (any::<u8>(), prop_oneof![Just(12_u8), Just(14), 0_u8..15]).prop_map(|(pick, how)| {
                Op::Report {
                    pick,
                    how,
                    cost: 1,
                    twice: false,
                }
            });
        prop_oneof![
            8 => op(),
            1 => any::<bool>().prop_map(Op::Ask),
            4 => report,
            4 => (0_u8..2).prop_map(Op::Claim),
            2 => Just(Op::Tick),
            2 => (1_500_u32..3_600).prop_map(Op::Jump),
        ]
    }

    /// The small world and what has been handed out in it.
    struct Play {
        world: World,
        projects: Vec<ProjectId>,
        runners: Vec<RunnerId>,
        issued: Vec<(RunnerId, Assignment)>,
        tickets: Vec<TicketId>,
        only: Option<u8>,
    }

    impl Play {
        fn new(only: Option<u8>) -> Play {
            let mut policy = Policy::default();
            policy.budget.weekly_floor = Money::from_units(10);
            let mut world = World::with_policy(policy);
            let projects = vec![
                world.project("factory", "FAC", true),
                world.gated_project("site", "SITE"),
            ];
            let runners = vec![world.runner("big", 8), world.runner("small", 3)];
            let mut manifest = gated_manifest("SITE");
            if let Ok(flows) = Manifest::parse(WORKFLOWS) {
                manifest.pipelines = flows.pipelines;
                manifest.services = flows.services;
                manifest.schedules = flows.schedules;
            }
            world.send(Command::SetManifest {
                project: projects[1].clone(),
                manifest: Box::new(manifest),
            });
            Play {
                world,
                projects,
                runners,
                issued: Vec::new(),
                tickets: Vec::new(),
                only,
            }
        }

        /// Applies a command and asserts the invariants this run watches.
        fn send(&mut self, command: Command) -> Reply {
            let reply = apply(&mut self.world.state, command, self.world.now);
            let broken: Vec<_> = invariants::check(&self.world.state)
                .into_iter()
                .filter(|v| self.only.is_none_or(|n| v.invariant == n))
                .collect();
            assert!(broken.is_empty(), "invariants broke: {broken:?}");
            self.nobody_waits_past_the_limit();
            reply
        }

        /// A step a person waits for is given up once it has failed outside the work as
        /// often as is allowed: it is never left to be tried for ever.
        fn nobody_waits_past_the_limit(&self) {
            let state = &self.world.state;
            let limit = state.policy().backoff.incident_after;
            for step in state.steps().values().filter(|s| !s.state.is_terminal()) {
                let run = state.run(&step.run);
                if run.is_some_and(crate::apply::drafts::is_waited_for) {
                    // Counted from the attempts: the step's own counter starts again.
                    let outside = step
                        .attempts
                        .iter()
                        .filter_map(|a| state.attempt(a)?.outcome())
                        .filter(|o| matches!(o, Outcome::Environment(_)))
                        .count();
                    assert!(outside < limit as usize, "{step:?}");
                }
            }
        }

        fn pick<T: Clone>(items: &[T], n: u8) -> Option<T> {
            (!items.is_empty()).then(|| items[usize::from(n) % items.len()].clone())
        }

        fn run(&mut self, op: Op) {
            match op {
                Op::Create {
                    project,
                    title,
                    priority,
                    kind,
                } => self.create(project, title, priority, kind),
                Op::Claim(runner) => {
                    let runner = self.runners[usize::from(runner) % self.runners.len()].clone();
                    if let Reply::Assignments(list) = self.send(Command::RunnerClaim {
                        runner: runner.clone(),
                    }) {
                        self.issued
                            .extend(list.into_iter().map(|a| (runner.clone(), a)));
                    }
                }
                Op::Heartbeat { runner, progress } => self.heartbeat(runner, progress),
                Op::Report {
                    pick,
                    how,
                    cost,
                    twice,
                } => self.report(pick, how, cost, twice),
                Op::LateReport { pick, runner } => {
                    if let Some((_, a)) = Self::pick(&self.issued, pick) {
                        let runner = self.runners[usize::from(runner) % self.runners.len()].clone();
                        let report = Box::new(Report::Infra(EnvDetail::EngineError));
                        self.send(Command::RunnerReport {
                            runner,
                            attempt: a.attempt,
                            report,
                        });
                    }
                }
                Op::Cancel(pick) => {
                    if let Some(ticket) = Self::pick(&self.tickets, pick) {
                        self.send(Command::CancelTicket { ticket });
                    }
                }
                Op::Usage { percent, hours } => {
                    let resets = self.world.now.plus(Span::from_hours(i64::from(hours) + 1));
                    let reading = Reading::Windows(vec![UsageWindow {
                        name: "5h".into(),
                        percent: u32::from(percent),
                        resets,
                    }]);
                    self.send(Command::UsageReading(AccountReading {
                        account: AccountId::scripted(),
                        reading,
                    }));
                }
                Op::Jump(secs) => self.world.pass(Span::from_secs(i64::from(secs))),
                Op::Leap(days) => self.world.pass(Span::from_days(i64::from(days))),
                Op::Prune => {
                    self.send(Command::Prune);
                }
                Op::Tick => {
                    // As the engine does: whatever has not been looked at today is, and works.
                    for due in self.world.state.probes_due(self.world.now) {
                        if !self.world.state.is_refused(&due.subject) {
                            self.send(Command::CredentialProbe {
                                subject: due.subject,
                                epoch: due.epoch,
                                outcome: crate::command::ProbeOutcome::Passed,
                            });
                        }
                    }
                    self.send(Command::Tick);
                }
                Op::Answer { pick, choice } => {
                    let questions: Vec<TicketId> = self
                        .world
                        .state
                        .tickets()
                        .values()
                        .filter(|t| matches!(t.kind, TicketKind::Question(_)))
                        .map(|t| t.id.clone())
                        .collect();
                    if let Some(ticket) = Self::pick(&questions, pick) {
                        self.send(Command::AnswerQuestion {
                            ticket,
                            choice: usize::from(choice),
                            note: String::new(),
                        });
                    }
                }
                Op::Restart(pick) => {
                    if let Some(ticket) = Self::pick(&self.tickets, pick) {
                        self.send(Command::RestartTicket {
                            ticket,
                            body: None,
                            criteria: None,
                        });
                    }
                }
                Op::Pause(on) => {
                    self.send(if on { Command::Pause } else { Command::Resume });
                }
                Op::Settle(how) => self.settle(how),
                Op::StartRun(pick) => self.start_run(pick),
                Op::Approve { pick, yes } => self.approve(pick, yes),
                Op::Service(enabled) => self.service(enabled),
                Op::Observe { healthy, new } => self.observe(healthy, new),
                Op::Schedule(enabled) => self.schedule(enabled),
                Op::MainMoved(n) => self.main_moved(n),
                Op::Ask(draft) => {
                    // Work without code waits for it: the project has some from here on.
                    self.main_moved(0);
                    let project = self.projects[1].clone();
                    self.send(if draft {
                        let text = "say what it costs".to_string();
                        Command::CreateDraft { project, text }
                    } else {
                        Command::StartOnboard { project }
                    });
                }
                Op::Credential(set) => {
                    let name = "runtime.scripted.api_key".to_string();
                    self.send(if set {
                        Command::CredentialSet(Box::new(crate::command::NewCredential {
                            name,
                            kind: "api_key".to_string(),
                            subject: crate::command::ProbeSubject::Account(AccountId::scripted()),
                            fingerprint: "c0ffee".to_string(),
                            expires_at: None,
                            revoke_hint: "the keys page".to_string(),
                        }))
                    } else {
                        Command::CredentialRemoved { name }
                    });
                }
                Op::Probe(ok) => {
                    let subject = crate::command::ProbeSubject::Account(AccountId::scripted());
                    let outcome = if ok {
                        crate::command::ProbeOutcome::Passed
                    } else {
                        crate::command::ProbeOutcome::Rejected
                    };
                    let epoch = self.world.state.probe_epoch(&subject);
                    self.send(Command::CredentialProbe {
                        subject,
                        epoch,
                        outcome,
                    });
                }
            }
        }

        /// The forge and the other adapters answer what is waiting for them: a merge lands,
        /// finds the base moved, or fails; anything else is done.
        fn settle(&mut self, how: u8) {
            use crate::model::effect::{EffectKind, EffectResult, EffectState};
            let pending: Vec<_> = self
                .world
                .state
                .effects()
                .values()
                .filter(|e| e.state == EffectState::Pending)
                .map(|e| (e.id, matches!(e.kind, EffectKind::ForgeMerge(_))))
                .collect();
            for (effect, merge) in pending {
                let result = match (merge, how % 4) {
                    (false, _) => EffectResult::Done,
                    (true, 0 | 1) => EffectResult::Merged,
                    (true, 2) => EffectResult::BaseMoved,
                    (true, _) => EffectResult::Failed("forge said no".into()),
                };
                self.send(Command::EffectDone { effect, result });
            }
        }

        fn create(&mut self, project: u8, title: u8, priority: u8, kind: u8) {
            let project = self.projects[usize::from(project) % self.projects.len()].clone();
            let mut new =
                NewTicket::change(project, &format!("work item {title}"), command_criterion());
            new.priority =
                [Priority::P0, Priority::P1, Priority::P2, Priority::P3][usize::from(priority) % 4];
            match kind {
                0 => {
                    new.kind = NewKind::Task {
                        review: false,
                        artifact: "notes".into(),
                    };
                    new.criteria = Vec::new();
                }
                3 => {
                    new.kind = NewKind::Task {
                        review: true,
                        artifact: "notes".into(),
                    };
                    new.criteria = Vec::new();
                }
                1 => {
                    let asker = Self::pick(&self.tickets, title);
                    new.kind = NewKind::Question {
                        options: vec!["a".into(), "b".into()],
                        recommended: 0,
                        deadline: Some(self.world.now.plus(Span::from_hours(1))),
                        reversible: true,
                        asked_by: asker,
                    };
                    new.criteria = Vec::new();
                }
                _ => {}
            }
            if let Reply::Created(id) = self.send(Command::CreateTicket(Box::new(new))) {
                self.tickets.push(id);
            }
        }

        fn heartbeat(&mut self, runner: u8, progress: bool) {
            let runner = self.runners[usize::from(runner) % self.runners.len()].clone();
            let mine: Vec<AttemptId> = self
                .issued
                .iter()
                .filter(|(r, _)| *r == runner)
                .map(|(_, a)| a.attempt)
                .collect();
            let n = self.world.now.millis().unsigned_abs();
            let marks = if progress {
                mine.iter()
                    .map(|a| {
                        (
                            *a,
                            Markers {
                                log_bytes: n,
                                workspace_changed: None,
                                ..Markers::default()
                            },
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };
            self.send(Command::RunnerHeartbeat {
                runner,
                progress: marks,
                running: mine,
            });
        }

        fn report(&mut self, pick: u8, how: u8, cost: u8, twice: bool) {
            // Mostly a live attempt (a runner reporting what it is doing); late ones are `LateReport`.
            let live: Vec<(RunnerId, Assignment)> = self
                .issued
                .iter()
                .filter(|(_, a)| {
                    self.world
                        .state
                        .attempt(&a.attempt)
                        .is_some_and(|x| x.is_live())
                })
                .cloned()
                .collect();
            let pool = if live.is_empty() { &self.issued } else { &live };
            let Some((runner, a)) = Self::pick(pool, pick) else {
                return;
            };
            let cost = Money::from_micros(i64::from(cost) * 250_000);
            let report = self.build_report(&a.work, how, cost);
            for _ in 0..if twice { 2 } else { 1 } {
                let reply = self.send(Command::RunnerReport {
                    runner: runner.clone(),
                    attempt: a.attempt,
                    report: Box::new(report.clone()),
                });
                if let (Reply::Done | Reply::Late(_), Report::Agent(agent)) = (&reply, &report) {
                    // The row of a late one may be older than what is kept.
                    let kept = self
                        .world
                        .state
                        .spend()
                        .iter()
                        .any(|r| r.attempt == a.attempt);
                    if kept || reply == Reply::Done {
                        self.counted_once(a.attempt, agent.cost);
                    }
                }
            }
        }

        /// What an agent says it spent is in one row, however its step ended.
        fn counted_once(&self, attempt: AttemptId, cost: Money) {
            let spend = self.world.state.spend().iter();
            let rows: Vec<Money> = spend
                .filter(|row| row.attempt == attempt)
                .map(|row| row.cost)
                .collect();
            assert_eq!(rows, vec![cost], "{attempt}");
        }

        /// A report of one of the outcome classes, in the shape the assigned work calls for.
        fn build_report(&mut self, work: &Work, how: u8, cost: Money) -> Report {
            let ok = self.world.ok_report(work, cost);
            let agent = |end| {
                Report::Agent(Box::new(AgentReport {
                    end,
                    result: None,
                    invalid: Vec::new(),
                    head: None,
                    cost,
                    tokens_in: 1,
                    tokens_out: 1,
                    inputs_opened: Vec::new(),
                    inputs_offered: Vec::new(),
                    notes_cut: false,
                    files: Vec::new(),
                    usage: Vec::new(),
                    cost_known: true,
                }))
            };
            match (work, how) {
                (_, 0..=4) => ok,
                (_, 12) => Report::Infra(EnvDetail::EngineError),
                (_, 5) => Report::Infra(EnvDetail::TimeoutInfra),
                (Work::Agent(_), 6) => agent(AgentEnd::Crashed),
                (Work::Agent(_), 7) => agent(AgentEnd::UsageLimited {
                    resets: Some(self.world.now.plus(Span::from_hours(2))),
                }),
                (Work::Agent(_), 8) => agent(AgentEnd::CredentialRejected),
                (Work::Agent(_), 9) => agent(AgentEnd::TimedOut { no_progress: true }),
                (Work::Agent(_), 10) => agent(AgentEnd::Finished),
                (Work::Agent(_), 11) => blocked(cost),
                (Work::Agent(_), 14) => agent(AgentEnd::CutOff(EnvDetail::EngineError)),
                (Work::Command(_), _) => Report::Command {
                    exit_code: 1,
                    outputs: Vec::new(),
                },
                (Work::Verify(v), 6 | 7) => {
                    Report::Verify(failing_facts(&v.input, "tests", &["t::work"], false, true))
                }
                (Work::Verify(v), 8 | 9) => {
                    Report::Verify(failing_facts(&v.input, "tests", &["t::flaky"], true, true))
                }
                (Work::Verify(v), 13) => {
                    Report::Verify(failing_facts(&v.input, "lint", &["t::base"], false, false))
                }
                (Work::Verify(_), _) => Report::Verify(VerifyFacts {
                    diff: Some(DiffFacts {
                        empty: true,
                        changed_tests: Vec::new(),
                    }),
                    ..pass_facts()
                }),
                (Work::MergeCandidate(_), 6..=8) => Report::MergeCandidate(MergeReport::Conflict),
                (Work::MergeCandidate(m), 9 | 13) => {
                    let n = self.world.next_counter();
                    Report::MergeCandidate(MergeReport::Candidate {
                        commit: CommitSha::parse(&hex(n + 3000)).unwrap(),
                        tree: TreeHash::parse(&hex(n + 4000)).unwrap(),
                        base: m.onto.clone(),
                        facts: Box::new(failing_facts(
                            &m.input,
                            "integration",
                            &["t::together"],
                            false,
                            true,
                        )),
                    })
                }
                (Work::MergeCandidate(_) | Work::Probe(_), _) => ok,
                (Work::Agent(a), 13) => self.agent_verdict(a.role, ok),
                (Work::Agent(_), _) => ok,
            }
        }
    }

    impl Play {
        /// What a reviewer or the troubleshooter might say: blocking findings (with and without
        /// evidence), and each of the five diagnosis results.
        fn agent_verdict(&mut self, role: Role, ok: Report) -> Report {
            let n = self.world.next_counter();
            let result = match role {
                Role::Review => AgentOutput::Review(ReviewOutput {
                    findings: vec![finding(
                        &format!("defect number {}", n % 3),
                        if n.is_multiple_of(2) {
                            "the run shows it"
                        } else {
                            ""
                        },
                    )],
                }),
                Role::Diagnose => AgentOutput::Diagnose(match n % 5 {
                    0 => DiagnoseOutput::Rewrite {
                        why: "unclear".into(),
                        body: "clearer".into(),
                        criteria: command_criterion(),
                        effort: None,
                    },
                    1 => DiagnoseOutput::Split {
                        why: "two pieces".into(),
                        children: vec![DraftRequest {
                            title: format!("piece {n}"),
                            plain_summary: "a piece".into(),
                            body: "one piece".into(),
                            criteria: command_criterion(),
                            profile: Profile::Standard,
                            after: Vec::new(),
                        }],
                    },
                    2 => DiagnoseOutput::Environment {
                        what: "the disk is full".into(),
                    },
                    3 => DiagnoseOutput::Cancel {
                        why: "not needed".into(),
                    },
                    _ => DiagnoseOutput::Park {
                        why: "a choice".into(),
                        question: Question {
                            text: "which?".into(),
                            options: vec!["a".into(), "b".into()],
                            recommended: 0,
                            reversible: true,
                            effects: Vec::new(),
                        },
                    },
                }),
                Role::Implement | Role::Intake | Role::Onboard | Role::Perform => {
                    return ok;
                }
            };
            agent_report(Some(result), None)
        }
    }

    impl Play {
        fn start_run(&mut self, pick: u8) {
            let id = ["release", "lonely"][usize::from(pick) % 2];
            self.send(Command::StartRun {
                project: self.projects[1].clone(),
                pipeline: PipelineRef::parse(id).unwrap(),
            });
        }

        fn approve(&mut self, pick: u8, yes: bool) {
            let approvals: Vec<StepId> = self
                .world
                .state
                .steps()
                .values()
                .filter(|s| matches!(s.spec, StepSpec::Approval { .. }))
                .map(|s| s.id)
                .collect();
            if let Some(step) = Self::pick(&approvals, pick) {
                self.send(Command::Approve {
                    step,
                    approved: yes,
                });
            }
        }

        fn service(&mut self, enabled: bool) {
            self.send(Command::SetService {
                id: ServiceId::parse("web").unwrap(),
                enabled,
            });
        }

        /// A health check of the current instance, or of the one being deployed.
        fn observe(&mut self, healthy: bool, new: bool) {
            let id = ServiceId::parse("web").unwrap();
            let commit = self
                .world
                .state
                .service(&id)
                .and_then(|s| s.next.as_ref())
                .and_then(|n| n.commit.clone())
                .filter(|_| new);
            self.send(Command::ServiceObserved {
                service: id,
                healthy,
                commit,
            });
        }

        fn schedule(&mut self, enabled: bool) {
            self.send(Command::SetSchedule {
                id: ScheduleId::parse("hourly").unwrap(),
                enabled,
            });
        }

        fn main_moved(&mut self, n: u8) {
            let n = u64::from(n) + 7_000;
            self.send(Command::MainMoved {
                project: self.projects[1].clone(),
                sha: CommitSha::parse(&hex(n)).unwrap(),
                tree: TreeHash::parse(&hex(n + 1)).unwrap(),
            });
        }
    }

    fn blocked(cost: Money) -> Report {
        let q = Question {
            text: "which way?".into(),
            options: vec!["left".into(), "right".into()],
            recommended: 0,
            reversible: true,
            effects: Vec::new(),
        };
        Report::Agent(Box::new(AgentReport {
            end: AgentEnd::Finished,
            result: Some(AgentOutput::Implement(ImplementOutput {
                claim: AgentClaim::Blocked,
                summary: "asking".into(),
                plain_summary: "asking".into(),
                evidence: Vec::new(),
                questions: vec![q],
                discovered: Vec::new(),
            })),
            invalid: Vec::new(),
            head: None,
            cost,
            tokens_in: 1,
            tokens_out: 1,
            inputs_opened: Vec::new(),
            inputs_offered: Vec::new(),
            notes_cut: false,
            files: Vec::new(),
            usage: Vec::new(),
            cost_known: true,
        }))
    }

    fn play(ops: Vec<Op>, only: Option<u8>) -> State {
        let mut p = Play::new(only);
        for op in ops {
            p.run(op);
        }
        p.world.state
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 96, failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn inv1_a_step_never_has_two_live_attempts(ops in prop::collection::vec(op(), 1..90)) {
            play(ops, Some(1));
        }

        #[test]
        fn inv2_assigned_weight_never_exceeds_a_runners_capacity(ops in prop::collection::vec(op(), 1..90)) {
            play(ops, Some(2));
        }

        #[test]
        fn inv3_work_failures_change_only_on_a_work_outcome(ops in prop::collection::vec(op(), 1..90)) {
            play(ops, Some(3));
        }

        #[test]
        fn inv4_every_wait_has_a_deadline_and_ends(ops in prop::collection::vec(op(), 1..90)) {
            play(ops, Some(4));
        }

        #[test]
        fn inv5_no_ticket_is_done_without_its_result(ops in prop::collection::vec(op(), 1..90)) {
            play(ops, Some(5));
        }

        #[test]
        fn inv10_self_work_stays_within_its_share_by_at_most_one_attempt(ops in prop::collection::vec(op(), 1..90)) {
            play(ops, Some(10));
        }

        #[test]
        fn l03_nobody_waits_past_the_limit_for_a_draft_or_a_reading(ops in prop::collection::vec(asking_op(), 1..200)) {
            play(ops, None);
        }

        #[test]
        fn every_invariant_holds_after_every_command(ops in prop::collection::vec(op(), 1..120)) {
            play(ops, None);
        }

        #[test]
        fn the_same_commands_always_make_the_same_state(ops in prop::collection::vec(op(), 1..60)) {
            let (first, second) = (play(ops.clone(), None), play(ops, None));
            prop_assert_eq!(&first, &second);
            // Byte for byte, not only equal: nothing depends on the order a map was walked in.
            prop_assert_eq!(
                serde_json::to_string(&first).unwrap(),
                serde_json::to_string(&second).unwrap()
            );
        }

        #[test]
        fn the_rows_take_changes_names_are_the_whole_state(ops in prop::collection::vec(op(), 1..90)) {
            // Nobody drained the changes during the play, so they are all of them: every row
            // that was ever touched. Writing exactly those rows must make the state.
            let mut state = play(ops, None);
            let changes = state.take_changes();
            let touched: std::collections::BTreeSet<_> = changes.touched.iter().cloned().collect();
            let mut shadow = State::default();
            for what in state.entity_refs().iter().filter(|r| touched.contains(*r)) {
                if let Some(row) = state.entity(what) {
                    shadow.restore(row);
                }
            }
            for gone in &changes.removed {
                shadow.forget(gone);
            }
            shadow.set_clock(state.clock());
            prop_assert_eq!(&shadow, &state);
        }

        #[test]
        fn a_state_survives_a_json_round_trip_whatever_happened_to_it(ops in prop::collection::vec(op(), 1..90)) {
            let state = play(ops, None);
            let json = serde_json::to_string(&state).unwrap();
            let back: State = serde_json::from_str(&json).unwrap();
            prop_assert_eq!(&back, &state);
            // And the loaded state is as sound as the one that was saved.
            prop_assert!(invariants::check(&back).is_empty());
            prop_assert_eq!(serde_json::to_string(&back).unwrap(), json);
        }

        #[test]
        fn a_report_from_a_runner_that_does_not_hold_the_attempt_changes_nothing(ops in prop::collection::vec(op(), 1..60)) {
            let mut p = Play::new(None);
            for op in ops {
                p.run(op);
            }
            for (_, a) in p.issued.clone() {
                p.world.state.take_changes();
                let before = p.world.state.clone();
                let report = Box::new(Report::Infra(EnvDetail::EngineError));
                let reply = apply(&mut p.world.state, Command::RunnerReport { runner: RunnerId::parse("nobody").unwrap(), attempt: a.attempt, report }, p.world.now);
                prop_assert!(matches!(reply, Reply::Refused(_)));
                prop_assert_eq!(&p.world.state, &before);
                prop_assert!(p.world.state.take_changes().touched.is_empty());
            }
        }
    }

    #[test]
    fn a_twelve_ticket_world_runs_every_ticket_to_done() {
        // A sanity run of the generator's own world, with every report a success.
        let mut p = Play::new(None);
        for n in 0..12 {
            p.create(n % 2, n, 2, 2);
        }
        for _ in 0..300 {
            if p.world
                .state
                .tickets()
                .values()
                .all(|t| t.state == TicketState::Done)
            {
                break;
            }
            p.run(Op::Jump(10));
            p.run(Op::Tick);
            p.run(Op::Claim(0));
            p.run(Op::Claim(1));
            let issued = p.issued.len();
            for pick in 0..issued {
                p.report(u8::try_from(pick % 200).unwrap_or(0), 0, 0, false);
            }
            p.world.settle_effects();
        }
        let state = &p.world.state;
        for ticket in state.tickets().values() {
            assert_eq!(
                ticket.state,
                TicketState::Done,
                "{} did not finish",
                ticket.id
            );
        }
        assert!(
            state
                .steps()
                .values()
                .all(|s| s.state != StepState::Leased || state.live_attempt_of(&s.id).is_some())
        );
    }

    #[test]
    fn the_generator_reaches_every_outcome_class_and_the_interesting_states() {
        use crate::model::attempt::OutcomeClass;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;
        let mut runner = TestRunner::deterministic();
        let strategy = prop::collection::vec(op(), 60..120);
        let mut classes = std::collections::BTreeSet::new();
        let (
            mut done,
            mut parked,
            mut cancelled,
            mut waits,
            mut stalled,
            mut questions,
            mut refused,
        ) = (0, 0, 0, 0, 0, 0, 0);
        let mut workflows = [0_usize; 6];
        for _ in 0..6000 {
            let ops = strategy.new_tree(&mut runner).unwrap().current();
            let mut p = Play::new(None);
            for op in ops {
                p.run(op);
            }
            let state = &p.world.state;
            classes.extend(state.spend().iter().map(|r| format!("{:?}", r.outcome)));
            done += state
                .tickets()
                .values()
                .filter(|t| t.state == TicketState::Done)
                .count();
            parked += state
                .tickets()
                .values()
                .filter(|t| t.state == TicketState::Parked)
                .count();
            cancelled += state
                .tickets()
                .values()
                .filter(|t| t.state == TicketState::Cancelled)
                .count();
            waits += state.waits().len();
            stalled += state
                .incidents()
                .values()
                .filter(|i| i.kind == crate::model::infra::IncidentKind::Stall)
                .count();
            questions += state
                .tickets()
                .values()
                .filter(|t| matches!(t.kind, TicketKind::Question(_)))
                .count();
            refused += usize::from(!state.effects().is_empty());
            workflows[0] += state
                .runs()
                .values()
                .filter(|r| matches!(r.pipeline, PipelineRef::Custom(_)))
                .count();
            workflows[1] += state
                .runs()
                .values()
                .filter(|r| matches!(r.trigger, crate::model::run::Trigger::Schedule(_)))
                .count();
            workflows[2] += state
                .steps()
                .values()
                .filter(|s| matches!(s.spec, StepSpec::Approval { .. }) && s.state.is_terminal())
                .count();
            workflows[3] += state.artifacts().len();
            workflows[4] += state
                .effects()
                .values()
                .filter(|e| {
                    matches!(
                        e.kind,
                        crate::model::effect::EffectKind::ServiceStart { .. }
                            | crate::model::effect::EffectKind::ServiceStop { .. }
                    )
                })
                .count();
            workflows[5] += state
                .effects()
                .values()
                .filter(|e| {
                    matches!(
                        e.kind,
                        crate::model::effect::EffectKind::WorkspaceRemove { .. }
                    )
                })
                .count();
        }
        assert!(
            workflows.iter().all(|n| *n > 0),
            "pipeline runs, schedule runs, decided approvals, artifacts, service and workspace effects: {workflows:?}"
        );
        for class in [
            OutcomeClass::Ok,
            OutcomeClass::Work,
            OutcomeClass::Environment,
            OutcomeClass::Budget,
            OutcomeClass::Conflict,
            OutcomeClass::Blocked,
        ] {
            assert!(
                classes.contains(&format!("{class:?}")),
                "no attempt ended {class:?}: {classes:?}"
            );
        }
        assert!(
            done > 0 && parked > 0 && cancelled > 0 && waits > 0 && questions > 0 && refused > 0,
            "{done} {parked} {cancelled} {waits} {questions} {refused}"
        );
        let _ = stalled;
    }
}
