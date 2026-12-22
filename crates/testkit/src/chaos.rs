//! Fault injection from a seed (spec 07 section 3): runner disappears, a step hangs, the
//! kernel crashes between any two effects, a forge that times out, errors or says the base
//! moved, a report that is sent twice, out of order, lost or corrupt, a usage limit in the
//! middle of an attempt, a save that fails, a clock that jumps. Each call to `World::chaos`
//! plays one step, which is a normal round or one fault; the world checks every invariant after
//! it. The same seed gives the same run.

use crate::runner::{Act, Rule, StepKind};
use crate::universe::{Mode, lock};
use crate::world::{CrashPlan, Play, World};
use domain::command::Command;
use domain::model::ticket::TicketState;
use domain::time::Span;
use domain::types::{ForgeId, TicketId};
use engine::CrashPoint;

pub struct Chaos {
    /// How many steps in a hundred are faults.
    pub fault_percent: u64,
    /// New tickets the chaos may still create, and the project names to create them in.
    pub new_tickets: u32,
    forge_down_for: u32,
    runner_gone_for: u32,
}

impl Chaos {
    pub fn new(fault_percent: u64, new_tickets: u32) -> Chaos {
        Chaos {
            fault_percent,
            new_tickets,
            forge_down_for: 0,
            runner_gone_for: 0,
        }
    }
}

const KINDS: [StepKind; 7] = [
    StepKind::Implement,
    StepKind::Verify,
    StepKind::Review,
    StepKind::Merge,
    StepKind::Diagnose,
    StepKind::Command,
    StepKind::Perform,
];

impl World {
    /// One step of a run with faults.
    pub fn chaos(&mut self, c: &mut Chaos) {
        self.expire_faults(c);
        if !self.rng.chance(c.fault_percent) {
            self.normal(c);
            return;
        }
        match self.rng.below(16) {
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
            _ => self.inject_new_ticket(c),
        }
    }

    fn expire_faults(&mut self, c: &mut Chaos) {
        if c.forge_down_for > 0 {
            c.forge_down_for -= 1;
            if c.forge_down_for == 0 {
                lock(&self.universe).forge_mode.clear();
            }
        }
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
        let act = if self.rng.chance(50) {
            Act::NoResult
        } else {
            Act::Crash
        };
        self.runner.script.push(Rule::times(kind, act, 1));
        self.round();
    }

    fn inject_usage_limit(&mut self) {
        let resets = self.now().plus(Span::from_hours(1));
        self.runner.script.push(Rule::times(
            StepKind::Implement,
            Act::UsageLimit(Some(resets)),
            1,
        ));
        self.round();
    }

    fn inject_forge_fault(&mut self, c: &mut Chaos) {
        let mode = match self.rng.below(3) {
            0 => Mode::Down,
            1 => Mode::SaysNo,
            _ => Mode::Slow(400),
        };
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

    fn inject_new_ticket(&mut self, c: &mut Chaos) {
        if c.new_tickets == 0 {
            return;
        }
        let projects: Vec<_> = self.read(|s| s.projects().keys().cloned().collect());
        if projects.is_empty() {
            return;
        }
        c.new_tickets -= 1;
        let pick = usize::try_from(self.rng.below(projects.len() as u64)).unwrap_or(0);
        let title = format!("chaos work {}", self.steps);
        let new = domain::command::NewTicket::change(
            projects[pick].clone(),
            &title,
            vec![domain::output::Criterion::Command {
                run: "true".to_string(),
                says: "it passes".to_string(),
            }],
        );
        let _ = self.try_send(Command::CreateTicket(Box::new(new)));
    }
}
