//! Fault injection from a seed (spec 07 section 3): runner disappears, a step hangs, the
//! kernel crashes between any two effects, a forge that times out, errors or says the base
//! moved, a report that is sent twice, out of order, lost or corrupt, a usage limit in the
//! middle of an attempt, a save that fails, a clock that jumps, a result that is broken or cut
//! off, a question and a person's answer, discovered work and every diagnosis. Each call to `World::chaos`
//! plays one step, which is a normal round or one fault; the world checks every invariant after
//! it. The same seed gives the same run.

use crate::runner::{Act, Rule, StepKind};
use crate::universe::{Mode, lock};
use crate::world::{CrashPlan, Play, World, criteria};
use domain::command::{Command, Reply};
use domain::model::draft::{DraftState, OnboardState};
use domain::model::ticket::{TicketKind, TicketState};
use domain::output::{DiagnoseOutput, Discovered, DraftRequest, Question, WorkKind};
use domain::time::{Money, Span};
use domain::types::{AccountId, DraftId, ForgeId, Profile, ProjectId, TicketId};
use engine::CrashPoint;

pub struct Chaos {
    /// How many steps in a hundred are faults.
    pub fault_percent: u64,
    /// New tickets the chaos may still create, and the project names to create them in.
    pub new_tickets: u32,
    /// Drafts and project setups it may still ask for; half as many as the tickets.
    new_asks: u32,
    forge_down_for: u32,
    runner_gone_for: u32,
    host_down_for: u32,
    runtime_down_for: u32,
    refused_for: u32,
}

impl Chaos {
    pub fn new(fault_percent: u64, new_tickets: u32) -> Chaos {
        Chaos {
            fault_percent,
            new_tickets,
            new_asks: new_tickets / 2,
            forge_down_for: 0,
            runner_gone_for: 0,
            host_down_for: 0,
            runtime_down_for: 0,
            refused_for: 0,
        }
    }
}

const KINDS: [StepKind; 10] = [
    StepKind::Implement,
    StepKind::Verify,
    StepKind::Review,
    StepKind::Merge,
    StepKind::Diagnose,
    StepKind::Command,
    StepKind::Perform,
    StepKind::Intake,
    StepKind::Onboard,
    StepKind::Probe,
];

fn question(reversible: bool, n: u64) -> Question {
    Question {
        text: format!("Which way should thing {n} go?"),
        options: vec!["This way".to_string(), "That way".to_string()],
        recommended: 0,
        reversible,
        effects: Vec::new(),
    }
}

fn part(step: u64, n: u32, after: Vec<usize>) -> DraftRequest {
    DraftRequest {
        title: format!("part {n} of the split at {step}"),
        plain_summary: "A smaller piece.".to_string(),
        body: "Do this piece.".to_string(),
        criteria: criteria(),
        profile: Profile::Small,
        after,
    }
}

impl World {
    /// One step of a run with faults.
    pub fn chaos(&mut self, c: &mut Chaos) {
        self.expire_faults(c);
        if !self.rng.chance(c.fault_percent) {
            self.normal(c);
            return;
        }
        match self.rng.below(36) {
            0 => self.inject_lost_report(),
            1 => self.inject_duplicate(),
            2 => self.inject_reordered(),
            3 => self.inject_corrupt(),
            4 => self.inject_usage_limit(),
            5 => self.inject_forge_fault(c),
            6 => self.inject_base_moved(),
            7 => self.inject_outside_push(),
            8 => self.inject_restart(),
            9 => self.inject_crash_plan(),
            10 => self.inject_save_failure(),
            11 => self.inject_clock_jump(),
            12 => c.runner_gone_for = 2 + u32::try_from(self.rng.below(5)).unwrap_or(0),
            13 => self.inject_hang(),
            14 => self.inject_cancel(),
            15 => self.inject_credential_refused(c),
            16 => self.inject_spend(),
            17 => self.inject_late_report(),
            18 => self.inject_hang_with_output(),
            19 => self.inject_host_fault(c),
            20 => self.inject_runtime_fault(c),
            21 => self.inject_draft(c),
            22 => self.inject_setup(c),
            23 => self.inject_question(),
            24 => self.inject_discovered(),
            25 => self.answer_one(),
            26 => self.inject_diagnosis(c),
            27 => self.inject_manifest_file(),
            28 => self.inject_pause(),
            29 => self.inject_restart_parked(),
            30 => self.inject_sign_in_change(),
            31 => self.inject_dear_attempt(),
            32 => self.inject_cut_off(),
            33 => self.inject_computer_failing(c),
            34 => self.inject_long_outage(c),
            _ => {
                self.inject_new_ticket(c);
            }
        }
    }

    fn expire_faults(&mut self, c: &mut Chaos) {
        if c.forge_down_for > 0 {
            c.forge_down_for -= 1;
            if c.forge_down_for == 0 {
                lock(&self.universe).forge_mode.clear();
            }
        }
        if c.host_down_for > 0 {
            c.host_down_for -= 1;
            if c.host_down_for == 0 {
                lock(&self.universe).host_mode = None;
            }
        }
        if c.runtime_down_for > 0 {
            c.runtime_down_for -= 1;
            if c.runtime_down_for == 0 {
                lock(&self.universe).runtime_mode = None;
            }
        }
        if c.refused_for > 0 {
            c.refused_for -= 1;
            if c.refused_for == 0 {
                lock(&self.universe).credential_ok.clear();
            }
        }
        self.deliver_late();
        self.answer_what_waits();
    }

    /// The person looks at what waits for them, now and then, and does something about it.
    /// A refusal or a save that fails is an answer like any other.
    fn answer_what_waits(&mut self) {
        if !self.rng.chance(25) {
            return;
        }
        let drafts: Vec<(DraftId, bool)> = self.read(|s| {
            s.drafts()
                .values()
                .filter_map(|d| match d.state {
                    DraftState::Ready { .. } => Some((d.id, true)),
                    DraftState::Question { .. } | DraftState::Failed { .. } => Some((d.id, false)),
                    DraftState::Drafting { .. }
                    | DraftState::Started { .. }
                    | DraftState::Dropped => None,
                })
                .collect()
        });
        let proposals: Vec<ProjectId> = self.read(|s| {
            s.onboardings()
                .values()
                .filter(|o| matches!(o.state, OnboardState::Ready { .. }))
                .map(|o| o.project.clone())
                .collect()
        });
        for (draft, ready) in drafts {
            let command = match self.rng.below(5) {
                0 => Command::DropDraft { draft },
                1 => Command::ReviseDraft {
                    draft,
                    text: format!("chaos change {}", self.steps),
                },
                _ if ready => Command::StartDraft { draft },
                _ => continue,
            };
            let _ = self.try_send(command);
        }
        for project in proposals {
            let text = None;
            let _ = self.try_send(Command::AcceptOnboard { project, text });
        }
    }

    /// Somebody changes the project's settings file on main: good, unreadable or too large.
    fn inject_manifest_file(&mut self) {
        let Some(project) = self.some_project() else {
            return;
        };
        let key = self.read(|s| s.project(&project).map(|p| p.key.to_string()));
        let key = key.unwrap_or_default();
        let gate = |id: &str, stage: &str| {
            format!("[[gate]]\nid = \"{id}\"\nstage = \"{stage}\"\nrun = \"run-{id}\"\n")
        };
        let mut text = format!("key = \"{key}\"\n");
        match self.rng.below(4) {
            0 => text.push_str("[[gate]]\nid = 3\n"),
            1 => text.push_str(&gate("lint", "fast")),
            _ => {
                for (id, stage) in [("lint", "fast"), ("tests", "full"), ("more", "merge")] {
                    text.push_str(&gate(id, stage));
                }
                text.push_str(&format!("# {}\n", self.steps));
            }
        }
        let path = format!(
            "{}/{}",
            domain::names::MANIFEST_DIR,
            domain::names::PROJECT_MANIFEST
        );
        self.outside_push(&project, &path, &text);
        self.round();
    }

    /// The person pauses everything, or lets it go on.
    fn inject_pause(&mut self) {
        let command = if self.read(|s| s.is_paused()) {
            Command::Resume
        } else {
            Command::Pause
        };
        let _ = self.try_send(command);
        self.round();
    }

    fn inject_restart_parked(&mut self) {
        let parked: Vec<TicketId> = self.read(|s| {
            s.tickets()
                .values()
                .filter(|t| t.state == TicketState::Parked)
                .map(|t| t.id.clone())
                .collect()
        });
        if parked.is_empty() {
            return;
        }
        let ticket = parked[self.pick(parked.len())].clone();
        let _ = self.try_send(Command::RestartTicket {
            ticket,
            body: None,
            criteria: None,
        });
        self.round();
    }

    /// The person saves a sign-in for the scripted account, or takes it away.
    fn inject_sign_in_change(&mut self) {
        let name = "account.scripted".to_string();
        let command = if self.rng.chance(50) {
            Command::CredentialSet(Box::new(domain::command::NewCredential {
                name,
                kind: "token".to_string(),
                subject: domain::command::ProbeSubject::Account(AccountId::scripted()),
                fingerprint: "ab12".to_string(),
                expires_at: None,
                revoke_hint: String::new(),
            }))
        } else {
            Command::CredentialRemoved { name }
        };
        let _ = self.try_send(command);
        self.round();
    }

    /// An agent step that costs about a whole ticket's allowance.
    fn inject_dear_attempt(&mut self) {
        let kind = self.some_agent_kind();
        let cost = Money::from_units(1 + i64::try_from(self.rng.below(40)).unwrap_or(0));
        self.runner
            .script
            .push(Rule::times(kind, Act::Spend(cost), 1));
        self.round();
        self.heartbeat();
    }

    /// The computer ends agent steps that have spent something, a few times over.
    fn inject_cut_off(&mut self) {
        let kind = self.some_agent_kind();
        let cost = Money::from_units(1 + i64::try_from(self.rng.below(8)).unwrap_or(0));
        let times = 1 + u32::try_from(self.rng.below(4)).unwrap_or(0);
        self.runner
            .script
            .push(Rule::times(kind, Act::CutOff(cost), times));
        self.round();
    }

    /// Something on the computer keeps ending the work a person waits for, long enough for
    /// it to be given up.
    fn inject_computer_failing(&mut self, c: &mut Chaos) {
        let kind = match self.rng.below(3) {
            0 => StepKind::Intake,
            1 => StepKind::Onboard,
            _ => StepKind::Probe,
        };
        let act = Act::CutOff(Money::from_micros(1_000));
        self.runner.script.push(Rule::times(kind, act, 8));
        if kind == StepKind::Onboard {
            self.inject_setup(c);
        } else {
            self.inject_draft(c);
        }
        // The waits between tries go by.
        for _ in 0..8 {
            self.advance(Span::from_minutes(20));
            self.round();
        }
    }

    /// The code host is away long enough to be an incident.
    fn inject_long_outage(&mut self, c: &mut Chaos) {
        let id = ForgeId::parse("local").expect("a forge id");
        let mode = if self.rng.chance(70) {
            Mode::Down
        } else {
            Mode::SaysNo
        };
        lock(&self.universe).forge_mode.insert(id, mode);
        c.forge_down_for = 3 + u32::try_from(self.rng.below(6)).unwrap_or(0);
        for _ in 0..2 {
            self.advance(Span::from_minutes(6));
            self.round();
        }
    }

    fn some_project(&mut self) -> Option<ProjectId> {
        let projects: Vec<_> = self.read(|s| s.projects().keys().cloned().collect());
        let pick = self.rng.below(projects.len().max(1) as u64);
        projects.get(usize::try_from(pick).unwrap_or(0)).cloned()
    }

    fn inject_draft(&mut self, c: &mut Chaos) {
        if c.new_asks > 0
            && let Some(project) = self.some_project()
        {
            c.new_asks -= 1;
            let text = format!("chaos wish {}", self.steps);
            // The same words come from the planner each time: later ones repeat open requests.
            let _ = self.try_send(Command::CreateDraft { project, text });
        }
        self.round();
    }

    fn inject_setup(&mut self, c: &mut Chaos) {
        if c.new_asks > 0
            && let Some(project) = self.some_project()
        {
            c.new_asks -= 1;
            let _ = self.try_send(Command::StartOnboard { project });
        }
        self.round();
    }

    fn normal(&mut self, c: &mut Chaos) {
        if c.runner_gone_for > 0 {
            // The runner is gone: time passes and the kernel goes on without it.
            c.runner_gone_for -= 1;
            self.advance(Span::from_secs(30));
            self.tick_now();
            self.settle();
        } else {
            self.round();
        }
    }

    fn some_kind(&mut self) -> StepKind {
        KINDS[usize::try_from(self.rng.below(KINDS.len() as u64)).unwrap_or(0)]
    }

    fn inject_lost_report(&mut self) {
        let kind = self.some_kind();
        self.runner.script.push(Rule::times(kind, Act::Lose, 1));
        self.round();
    }

    fn inject_duplicate(&mut self) {
        self.advance(Span::from_secs(30));
        self.tick_now();
        self.play_with(Play {
            duplicate: true,
            reversed: false,
        });
    }

    fn inject_reordered(&mut self) {
        self.advance(Span::from_secs(30));
        self.tick_now();
        self.play_with(Play {
            duplicate: false,
            reversed: true,
        });
    }

    fn inject_corrupt(&mut self) {
        let kind = self.some_kind();
        let act = match self.rng.below(4) {
            0 => Act::NoResult,
            1 => Act::Crash,
            2 => Act::Broken,
            _ => Act::Truncated,
        };
        self.runner.script.push(Rule::times(kind, act, 1));
        self.round();
    }

    fn pick(&mut self, len: usize) -> usize {
        usize::try_from(self.rng.below(len.max(1) as u64)).unwrap_or(0)
    }

    fn worker_kind(&mut self) -> StepKind {
        if self.rng.chance(75) {
            StepKind::Implement
        } else {
            StepKind::Perform
        }
    }

    fn inject_question(&mut self) {
        let reversible = self.rng.chance(50);
        let kind = self.worker_kind();
        let act = Act::Ask(vec![question(reversible, self.steps % 4)]);
        self.runner.script.push(Rule::times(kind, act, 1));
        self.round();
    }

    fn inject_discovered(&mut self) {
        let kind = self.worker_kind();
        let found = Discovered {
            kind: if self.rng.chance(50) {
                WorkKind::Change
            } else {
                WorkKind::Task
            },
            // A few names only, so that the same thing is found more than once.
            title: format!("found thing {}", self.steps % 5),
            body: "something else to do".to_string(),
        };
        let act = Act::Discover(vec![found]);
        self.runner.script.push(Rule::times(kind, act, 1));
        self.round();
    }

    /// A person answers one of the open questions.
    pub fn answer_one(&mut self) {
        let open: Vec<TicketId> = self.read(|s| {
            s.tickets()
                .values()
                .filter(|t| matches!(t.kind, TicketKind::Question(_)) && !t.state.is_closed())
                .map(|t| t.id.clone())
                .collect()
        });
        if open.is_empty() {
            return;
        }
        let ticket = open[self.pick(open.len())].clone();
        let choice = self.pick(2);
        let _ = self.try_send(Command::AnswerQuestion {
            ticket,
            choice,
            note: String::new(),
        });
    }

    /// A new change fails until it is diagnosed, and the troubleshooter says any of the five.
    fn inject_diagnosis(&mut self, c: &mut Chaos) {
        let Some(ticket) = self.inject_new_ticket(c) else {
            return;
        };
        let diagnosis = match self.rng.below(5) {
            0 => DiagnoseOutput::Rewrite {
                why: "unclear".to_string(),
                body: "clearer".to_string(),
                criteria: criteria(),
                effort: None,
            },
            1 => DiagnoseOutput::Split {
                why: "two things".to_string(),
                children: vec![part(self.steps, 1, vec![]), part(self.steps, 2, vec![0])],
            },
            2 => DiagnoseOutput::Environment {
                what: "the disk is full".to_string(),
            },
            3 => DiagnoseOutput::Cancel {
                why: "not needed".to_string(),
            },
            _ => DiagnoseOutput::Park {
                why: "a choice is needed".to_string(),
                question: question(false, 0),
            },
        };
        self.runner
            .script
            .push(Rule::times(StepKind::Implement, Act::Crash, 3).for_ticket(&ticket));
        self.runner
            .script
            .push(Rule::times(StepKind::Diagnose, Act::Diagnose(diagnosis), 1).for_ticket(&ticket));
        self.round();
    }

    fn some_agent_kind(&mut self) -> StepKind {
        match self.rng.below(5) {
            0 => StepKind::Implement,
            1 => StepKind::Review,
            2 => StepKind::Intake,
            3 => StepKind::Onboard,
            _ => StepKind::Diagnose,
        }
    }

    fn inject_usage_limit(&mut self) {
        let resets = self
            .rng
            .chance(70)
            .then(|| self.now().plus(Span::from_hours(1)));
        let kind = self.some_agent_kind();
        let act = Act::UsageLimit(resets);
        self.runner.script.push(Rule::times(kind, act, 1));
        self.round();
    }

    /// The account's credential is refused mid-attempt, and its probe says no for a while.
    fn inject_credential_refused(&mut self, c: &mut Chaos) {
        lock(&self.universe)
            .credential_ok
            .insert(AccountId::scripted(), false);
        c.refused_for = 2 + u32::try_from(self.rng.below(6)).unwrap_or(0);
        let kind = self.some_agent_kind();
        self.runner
            .script
            .push(Rule::times(kind, Act::Credential, 1));
        self.round();
    }

    fn inject_spend(&mut self) {
        let kind = self.some_agent_kind();
        let cost = Money::from_micros(1 + i64::try_from(self.rng.below(2_000_000)).unwrap_or(0));
        self.runner
            .script
            .push(Rule::times(kind, Act::Spend(cost), 1));
        self.round();
        self.heartbeat();
    }

    fn inject_late_report(&mut self) {
        let kind = self.some_kind();
        self.runner.script.push(Rule::times(kind, Act::Late, 1));
        self.round();
    }

    fn inject_hang_with_output(&mut self) {
        let kind = self.some_kind();
        self.runner
            .script
            .push(Rule::times(kind, Act::HangPrinting, 1));
        self.round();
    }

    fn some_mode(&mut self) -> Mode {
        match self.rng.below(3) {
            0 => Mode::Down,
            1 => Mode::SaysNo,
            _ => Mode::Slow(400),
        }
    }

    fn inject_host_fault(&mut self, c: &mut Chaos) {
        let mode = self.some_mode();
        lock(&self.universe).host_mode = Some(mode);
        c.host_down_for = 2 + u32::try_from(self.rng.below(6)).unwrap_or(0);
        self.round();
    }

    fn inject_runtime_fault(&mut self, c: &mut Chaos) {
        let mode = self.some_mode();
        lock(&self.universe).runtime_mode = Some(mode);
        c.runtime_down_for = 2 + u32::try_from(self.rng.below(6)).unwrap_or(0);
        self.round();
        self.poll_meters();
    }

    fn inject_forge_fault(&mut self, c: &mut Chaos) {
        let mode = self.some_mode();
        let id = ForgeId::parse("local").expect("a forge id");
        lock(&self.universe).forge_mode.insert(id, mode);
        c.forge_down_for = 2 + u32::try_from(self.rng.below(6)).unwrap_or(0);
        self.round();
        if matches!(mode, Mode::Slow(_)) {
            // Let the slow calls that were given up on finish, so nothing outlives the run.
            std::thread::sleep(std::time::Duration::from_millis(450));
        }
    }

    fn inject_base_moved(&mut self) {
        lock(&self.universe).lag_base_moved = 1 + u32::try_from(self.rng.below(3)).unwrap_or(0);
        self.round();
    }

    fn inject_outside_push(&mut self) {
        let projects: Vec<_> = self.read(|s| s.projects().keys().cloned().collect());
        if projects.is_empty() {
            return;
        }
        let pick = usize::try_from(self.rng.below(projects.len() as u64)).unwrap_or(0);
        let n = self.steps;
        self.outside_push(
            &projects[pick],
            &format!("outside/{n}"),
            "someone else's work",
        );
        self.round();
    }

    fn inject_restart(&mut self) {
        self.restart();
        self.round();
    }

    fn inject_crash_plan(&mut self) {
        let point = match self.rng.below(3) {
            0 => CrashPoint::Claimed,
            1 => CrashPoint::Called,
            _ => CrashPoint::Recorded,
        };
        self.crash_plan = Some(CrashPlan { nth: 0, point });
        self.round();
        self.crash_plan = None;
    }

    fn inject_save_failure(&mut self) {
        let at = usize::try_from(self.rng.below(8)).unwrap_or(0);
        self.engine().fail_save_at(Some(at));
        self.round();
        self.engine().fail_save_at(None);
    }

    fn inject_clock_jump(&mut self) {
        if self.rng.chance(70) {
            let minutes = 1 + i64::try_from(self.rng.below(180)).unwrap_or(0);
            self.advance(Span::from_minutes(minutes));
        } else {
            // Backwards: the kernel's own time must never run back.
            let back = Span::from_minutes(1 + i64::try_from(self.rng.below(10)).unwrap_or(0));
            let now = self.now();
            self.clock.set(now.minus(back));
        }
        self.round();
    }

    fn inject_hang(&mut self) {
        let kind = if self.rng.chance(50) {
            StepKind::Verify
        } else {
            StepKind::Implement
        };
        self.runner.script.push(Rule::times(kind, Act::Hang, 1));
        self.round();
    }

    fn inject_cancel(&mut self) {
        let open: Vec<TicketId> = self.read(|s| {
            s.tickets()
                .values()
                .filter(|t| matches!(t.state, TicketState::Open | TicketState::Active))
                .map(|t| t.id.clone())
                .collect()
        });
        if open.is_empty() {
            return;
        }
        let pick = usize::try_from(self.rng.below(open.len() as u64)).unwrap_or(0);
        let ticket = open[pick].clone();
        // A persist failure may swallow this; the world checks either way.
        let _ = self.try_send(Command::CancelTicket { ticket });
    }

    fn inject_new_ticket(&mut self, c: &mut Chaos) -> Option<TicketId> {
        if c.new_tickets == 0 {
            return None;
        }
        let projects: Vec<_> = self.read(|s| s.projects().keys().cloned().collect());
        if projects.is_empty() {
            return None;
        }
        c.new_tickets -= 1;
        let pick = usize::try_from(self.rng.below(projects.len() as u64)).unwrap_or(0);
        let title = format!("chaos work {}", self.steps);
        let new = domain::command::NewTicket::change(projects[pick].clone(), &title, criteria());
        match self.try_send(Command::CreateTicket(Box::new(new))) {
            Ok(Reply::Created(id)) => Some(id),
            Ok(_) | Err(_) => None,
        }
    }
}
