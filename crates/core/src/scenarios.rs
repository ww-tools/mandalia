//! Scenario tests at the level of the whole domain: a person, runners and a meter play
//! against `apply`, and every command is followed by a check of all invariants (`World::send`).
//! Tests that enforce a spec rule start with its id (`r07_`, `l30_`, ...).

#[cfg(test)]
mod tests {
    use crate::command::{
        AccountReading, AgentEnd, AgentReport, Command, NewIncident, NewKind, NewProject,
        NewRunner, NewTicket, ProbeOutcome, ProbeSubject, RefusalCode, Reply, Report, Work,
    };
    use crate::model::account::Reading;
    use crate::model::attempt::{EnvDetail, Markers, Outcome, OutcomeClass, WorkDetail};
    use crate::model::effect::{EffectKind, EffectResult};
    use crate::model::event::EventKind;
    use crate::model::infra::{IncidentKind, ReplayRange};
    use crate::model::run::{RunState, StepState};
    use crate::model::ticket::{TicketKind, TicketState};
    use crate::model::wait::WaitSubject;
    use crate::output::{AgentClaim, AgentOutput, Discovered, ImplementOutput, Question, WorkKind};
    use crate::policy::Policy;
    use crate::sim::{World, command_criterion, pass_facts, refusal};
    use crate::state::{EntityRef, HoldReason, State};
    use crate::time::{Money, Span};
    use crate::types::{
        AccountId, AttemptId, EffectId, ForgeId, IncidentId, Priority, Profile, ProjectId,
        ProjectKey, RunnerId, TicketId,
    };

    fn agent_failure(end: AgentEnd) -> Report {
        Report::Agent(Box::new(AgentReport {
            end,
            result: None,
            invalid: Vec::new(),
            head: None,
            cost: Money::ZERO,
            tokens_in: 0,
            tokens_out: 0,
            inputs_opened: Vec::new(),
            inputs_offered: Vec::new(),
            notes_cut: false,
            files: Vec::new(),
            usage: Vec::new(),
            cost_known: true,
        }))
    }

    fn started() -> (World, ProjectId, RunnerId) {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        let r = w.runner("r1", 8);
        (w, p, r)
    }

    fn markers(n: u64) -> Markers {
        Markers {
            log_bytes: n,
            workspace_changed: None,
            ..Markers::default()
        }
    }

    // ------------------------------------------------------------ projects and tickets

    #[test]
    fn a_project_key_and_id_are_unique() {
        let mut w = World::new();
        w.project("app", "APP", false);
        let again = w.send(Command::AddProject(Box::new(NewProject {
            id: ProjectId::parse("other").unwrap(),
            key: ProjectKey::parse("APP").unwrap(),
            name: "x".into(),
            forge: ForgeId::parse("local").unwrap(),
            remote: None,
            default_branch: None,
            kernel_project: false,
            folder: None,
            manifest: None,
        })));
        assert_eq!(refusal(&again), RefusalCode::ProjectExists);
    }

    #[test]
    fn l20_the_definition_of_ready_is_enforced_at_creation() {
        let (mut w, p, _) = started();
        let no_criterion = NewTicket::change(p.clone(), "fix it", Vec::new());
        assert_eq!(
            refusal(&w.send(Command::CreateTicket(Box::new(no_criterion)))),
            RefusalCode::NotReady
        );
        let mut task = NewTicket::change(p.clone(), "look", Vec::new());
        task.kind = NewKind::Task {
            review: false,
            artifact: " ".into(),
        };
        assert_eq!(
            refusal(&w.send(Command::CreateTicket(Box::new(task)))),
            RefusalCode::NotReady
        );
        let mut question = NewTicket::change(p, "which?", Vec::new());
        question.kind = NewKind::Question {
            options: vec!["a".into()],
            recommended: 0,
            deadline: None,
            reversible: true,
            asked_by: None,
        };
        assert_eq!(
            refusal(&w.send(Command::CreateTicket(Box::new(question)))),
            RefusalCode::NotReady
        );
        assert!(w.state.tickets().is_empty());
    }

    #[test]
    fn a_near_duplicate_of_an_open_or_recently_closed_ticket_returns_the_existing_id() {
        let (mut w, p, _) = started();
        let first = w.ticket(&p, "Fix the login page!");
        let again = NewTicket::change(p.clone(), "  fix the LOGIN page ", command_criterion());
        assert_eq!(
            w.send(Command::CreateTicket(Box::new(again.clone()))),
            Reply::Duplicate(first.clone())
        );
        w.send(Command::CancelTicket {
            ticket: first.clone(),
        });
        assert_eq!(
            w.send(Command::CreateTicket(Box::new(again.clone()))),
            Reply::Duplicate(first)
        );
        w.pass(Span::from_days(8));
        assert!(matches!(
            w.send(Command::CreateTicket(Box::new(again))),
            Reply::Created(_)
        ));
    }

    #[test]
    fn ticket_numbers_are_per_project_and_a_duplicate_does_not_use_one() {
        let (mut w, p, _) = started();
        let a = w.ticket(&p, "one");
        w.send(Command::CreateTicket(Box::new(NewTicket::change(
            p.clone(),
            "one",
            command_criterion(),
        ))));
        let b = w.ticket(&p, "two");
        assert_eq!((a.number(), b.number()), (1, 2));
    }

    #[test]
    fn blocked_and_ready_are_derived_from_dependencies() {
        let (mut w, p, _) = started();
        let first = w.ticket(&p, "first");
        let mut second = NewTicket::change(p.clone(), "second", command_criterion());
        second.deps = vec![first.clone()];
        let second = w.create(second);
        let blocked = w.state.ticket(&second).unwrap();
        assert!(w.state.is_blocked(blocked) && !w.state.is_ready(blocked));
        assert!(w.state.is_ready(w.state.ticket(&first).unwrap()));
        w.tick();
        assert_eq!(
            w.state.ticket(&second).unwrap().state,
            TicketState::Open,
            "a blocked ticket does not start"
        );
        assert_eq!(w.state.ticket(&first).unwrap().state, TicketState::Active);
    }

    #[test]
    fn a_whole_change_ticket_runs_to_done_with_a_merged_commit() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "add a thing");
        w.run_to_quiet(&r, 20);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert!(ticket.merged_commit.is_some());
        assert_eq!(ticket.work_failures(), 0);
        assert!(
            w.state
                .runs()
                .values()
                .all(|run| run.state == RunState::Succeeded)
        );
        // implement, verify, review, merge: one attempt and one spend row each.
        assert_eq!(w.state.attempts().len(), 4);
        assert_eq!(w.state.spend().len(), 4);
    }

    #[test]
    fn a_task_ticket_ends_with_a_published_artifact() {
        let (mut w, p, r) = started();
        let t = w.task(&p, "research the options", "options.md");
        w.run_to_quiet(&r, 20);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.artifacts, vec!["options.md".to_string()]);
        assert_eq!(w.state.artifacts().len(), 1);
    }

    #[test]
    fn cancel_stops_running_attempts_and_closes_the_change_request() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "work");
        w.tick();
        let list = w.claim(&r);
        let report = w.ok_report(&list[0].work, Money::ZERO);
        w.report(&r, list[0].attempt, report); // implement succeeds: the ticket now has a change
        w.tick();
        let list = w.claim(&r);
        assert_eq!(list.len(), 1, "verify is leased");
        assert_eq!(
            w.send(Command::CancelTicket { ticket: t.clone() }),
            Reply::Done
        );
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Cancelled);
        assert!(
            w.state.attempts().values().all(|a| !a.is_live()),
            "nothing of a cancelled ticket runs"
        );
        assert!(
            w.state
                .effects()
                .values()
                .any(|e| matches!(e.kind, EffectKind::ForgeCloseChange { .. }))
        );
        w.ticks(3);
        assert_eq!(
            refusal(&w.send(Command::CancelTicket { ticket: t })),
            RefusalCode::WrongState
        );
        // The runner that still listed the attempt is told to stop it.
        let stop = w.heartbeat(&r, &[list[0].attempt], &[]);
        assert_eq!(stop, Reply::Cancellations(vec![list[0].attempt]));
    }

    #[test]
    fn restart_unparks_a_ticket_and_lets_it_try_again() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "hard work");
        for _ in 0..6 {
            w.pass(Span::from_secs(10));
            w.tick();
            let list = w.claim(&r);
            let Some(a) = list.first() else { break };
            w.report(&r, a.attempt, agent_failure(AgentEnd::Crashed));
        }
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Parked);
        assert!(w.state.needs_human(&t));
        // Crashed builders: 1 rework, 2 a higher profile, 3 a diagnosis that crashes twice.
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 5);
        let restart = Command::RestartTicket {
            ticket: t.clone(),
            body: Some("simpler".into()),
            criteria: None,
        };
        assert_eq!(w.send(restart), Reply::Done);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(
            (ticket.state, ticket.work_failures(), ticket.body.as_str()),
            (TicketState::Open, 0, "simpler")
        );
        w.run_to_quiet(&r, 20);
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Done);
    }

    // ------------------------------------------------------------------------- runners

    #[test]
    fn r07_three_environment_outcomes_then_one_work_outcome_leave_the_profile_alone() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "flaky world");
        for detail in [
            EnvDetail::ImageError,
            EnvDetail::EngineError,
            EnvDetail::TimeoutInfra,
        ] {
            w.pass(Span::from_minutes(40));
            w.tick();
            let a = w.claim(&r).remove(0);
            w.report(&r, a.attempt, Report::Infra(detail));
            assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        }
        w.pass(Span::from_minutes(40));
        w.tick();
        let a = w.claim(&r).remove(0);
        w.report(&r, a.attempt, agent_failure(AgentEnd::Crashed));
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.work_failures(), 1);
        assert_eq!(ticket.profile, Profile::Standard);
        let step = w.state.step(&a.step).unwrap();
        assert_eq!(
            step.profile,
            Profile::Standard,
            "no raise before the second work failure"
        );
        assert_eq!(step.attempts.len(), 4);
    }

    #[test]
    fn out_of_room_is_work_not_handed_back_and_a_failing_provider_is_not_work() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "long work");
        w.tick();
        let a = w.claim(&r).remove(0);
        w.report(&r, a.attempt, agent_failure(AgentEnd::OutOfRoom));
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
        assert!(w.state.step(&a.step).unwrap().handed_back.is_empty());
        w.pass(Span::from_minutes(40));
        w.tick();
        let a = w.claim(&r).remove(0);
        w.report(&r, a.attempt, agent_failure(AgentEnd::ProviderFailed));
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
    }

    #[test]
    fn l27_a_reset_far_ahead_holds_an_account_for_days_and_not_for_ever() {
        let (mut w, p, r) = started();
        w.ticket(&p, "limited");
        w.tick();
        let a = w.claim(&r).remove(0);
        let resets = Some(w.now.plus(Span::from_days(100_000)));
        w.report(
            &r,
            a.attempt,
            agent_failure(AgentEnd::UsageLimited { resets }),
        );
        let held = w.state.accounts()[&AccountId::scripted()].usage.hold_until;
        assert!(
            held.is_some_and(|t| t <= w.now.plus(Span::from_days(8))),
            "{held:?}"
        );
        let far = w.now.plus(Span::from_days(100_000));
        w.state.usage_mut(&AccountId::scripted()).hold_until = None;
        w.usage("scripted", 100, far);
        let held = w.state.accounts()[&AccountId::scripted()].usage.hold_until;
        assert!(
            held.is_some_and(|t| t <= w.now.plus(Span::from_days(8))),
            "{held:?}"
        );
    }

    #[test]
    fn l06_attempts_are_counted_by_outcome_class_not_by_how_many_started() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "many attempts");
        for _ in 0..5 {
            w.pass(Span::from_minutes(40));
            w.tick();
            let a = w.claim(&r).remove(0);
            w.report(&r, a.attempt, Report::Infra(EnvDetail::EngineError));
        }
        assert_eq!(w.state.attempts().len(), 5);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(
            ticket.work_failures(),
            0,
            "five attempts, no failure of the work"
        );
        assert_eq!(ticket.state, TicketState::Active, "and so no stop-loss");
        assert!(
            w.state
                .spend()
                .iter()
                .all(|row| row.outcome == OutcomeClass::Environment)
        );
    }

    #[test]
    fn work_failure_two_raises_the_profile_and_a_diagnosis_that_fails_twice_parks_the_ticket() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "stubborn");
        let mut profiles = Vec::new();
        for _ in 0..6 {
            w.pass(Span::from_secs(10));
            w.tick();
            let Some(a) = w.claim(&r).first().cloned() else {
                break;
            };
            profiles.push(w.state.step(&a.step).unwrap().profile);
            w.report(&r, a.attempt, agent_failure(AgentEnd::Crashed));
        }
        use Profile::{Large, Standard};
        assert_eq!(profiles, vec![Standard, Standard, Large, Large, Large]);
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Parked);
        assert!(w.state.ticket(&t).unwrap().park.is_some());
    }

    #[test]
    fn a_report_for_an_attempt_that_ended_is_refused_and_changes_nothing() {
        let (mut w, p, r) = started();
        w.ticket(&p, "once");
        w.tick();
        let a = w.claim(&r).remove(0);
        let report = w.ok_report(&a.work, Money::ZERO);
        assert_eq!(w.report(&r, a.attempt, report.clone()), Reply::Done);
        w.state.take_changes();
        let before = w.state.clone();
        assert_eq!(
            refusal(&w.report(&r, a.attempt, report)),
            RefusalCode::AttemptFinished
        );
        assert_eq!(w.state, before);
        assert!(w.state.take_changes().touched.is_empty());
    }

    #[test]
    fn a_report_from_another_runner_or_of_another_kind_is_refused() {
        let (mut w, p, r) = started();
        let other = w.runner("r2", 8);
        w.ticket(&p, "mine");
        w.tick();
        let a = w.claim(&r).remove(0);
        let ok = w.ok_report(&a.work, Money::ZERO);
        assert_eq!(
            refusal(&w.report(&other, a.attempt, ok)),
            RefusalCode::WrongRunner
        );
        assert_eq!(
            refusal(&w.report(&r, a.attempt, Report::Verify(pass_facts()))),
            RefusalCode::ReportMismatch
        );
        let unknown = w.report(
            &r,
            AttemptId::new(999),
            Report::Infra(EnvDetail::EngineError),
        );
        assert_eq!(refusal(&unknown), RefusalCode::UnknownAttempt);
        assert!(
            w.state.attempt(&a.attempt).unwrap().is_live(),
            "the attempt is untouched"
        );
    }

    #[test]
    fn l10_the_lease_is_made_in_the_same_apply_as_the_assignment_and_capacity_is_respected() {
        let mut policy = Policy::default();
        policy.limits.per_project = 5;
        policy.limits.max_parallel = 5;
        let mut w = World::with_policy(policy);
        let p = w.project("app", "APP", false);
        let r = w.runner("small", 4);
        for n in 0..3 {
            w.ticket(&p, &format!("job {n}"));
        }
        w.tick();
        let list = w.claim(&r);
        // Agent steps weigh 2 and the runner holds 4: two assignments, not three.
        assert_eq!(list.len(), 2);
        for a in &list {
            let attempt = w.state.attempt(&a.attempt).unwrap();
            assert!(attempt.is_live());
            assert_eq!(attempt.lease_expires(), Some(a.lease_expires));
            assert_eq!(w.state.step(&a.step).unwrap().state, StepState::Leased);
        }
        assert_eq!(w.state.runner_load(&r), 4);
        assert!(w.claim(&r).is_empty(), "no room left");
        w.tick();
        let hold = w.state.holds().values().next().unwrap();
        assert_eq!(hold.reason, HoldReason::NoCapacity);
        assert!(hold.until.is_some());
    }

    #[test]
    fn steps_are_offered_by_runner_labels() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        let r = w.runner("r1", 8);
        w.ticket(&p, "needs a gpu");
        w.tick();
        let step = w.state.steps().keys().next().copied().unwrap();
        w.state.step_mut(&step).unwrap().labels = vec!["gpu".to_string()];
        assert!(w.claim(&r).is_empty());
        w.tick();
        assert_eq!(
            w.state.holds().get(&step).unwrap().reason,
            HoldReason::NoRunner
        );
    }

    #[test]
    fn a_step_whose_account_needs_a_credential_waits_for_a_runner_that_holds_one() {
        let mut policy = Policy::default();
        policy
            .accounts_with_credential
            .insert(AccountId::scripted());
        let mut w = World::with_policy(policy);
        let p = w.project("app", "APP", false);
        let without = w.runner("r1", 8);
        w.ticket(&p, "needs a sign-in");
        w.tick();
        let step = w.state.steps().keys().next().copied().unwrap();
        assert!(w.claim(&without).is_empty());
        w.tick();
        let hold = w.state.holds().get(&step).unwrap();
        assert_eq!(hold.reason, HoldReason::NoRunnerWithCredential);
        assert!(hold.until.is_some());
        let with = RunnerId::parse("r2").unwrap();
        let reply = w.send(Command::RunnerRegister(NewRunner {
            id: with.clone(),
            labels: vec!["linux".to_string()],
            capacity: 8,
            modes: Vec::new(),
            holds_credentials: true,
        }));
        assert_eq!(reply, Reply::Done);
        assert!(w.claim(&without).is_empty(), "still not for the first");
        assert_eq!(w.claim(&with).len(), 1);
    }

    #[test]
    fn work_is_offered_by_priority_then_environment_repairs_first_then_age() {
        let mut policy = Policy::default();
        policy.limits.per_project = 5;
        policy.limits.max_parallel = 5;
        let mut w = World::with_policy(policy);
        let p = w.project("app", "APP", false);
        let r = w.runner("big", 16);
        let low = w.ticket(&p, "low");
        let mut urgent = NewTicket::change(p.clone(), "urgent", command_criterion());
        urgent.priority = Priority::P0;
        let urgent = w.create(urgent);
        let mut repair = NewTicket::change(p.clone(), "repair", command_criterion());
        repair.repair = true;
        let repair = w.create(repair);
        w.tick();
        let order: Vec<TicketId> = w
            .claim(&r)
            .iter()
            .filter_map(|a| a.ticket.clone())
            .collect();
        assert_eq!(order, vec![urgent, repair, low]);
    }

    // ----------------------------------------------------------- leases and timeouts

    #[test]
    fn a_missed_lease_ends_the_attempt_runner_lost_and_requeues_the_step() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "lost");
        w.tick();
        let a = w.claim(&r).remove(0);
        w.pass(Span::from_secs(61));
        w.send(Command::Tick);
        let attempt = w.state.attempt(&a.attempt).unwrap();
        assert_eq!(
            attempt.outcome(),
            Some(&Outcome::Environment(EnvDetail::RunnerLost))
        );
        let step = w.state.step(&a.step).unwrap();
        assert_eq!(step.state, StepState::Ready);
        assert!(step.not_before.is_some(), "retried with backoff");
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        // The workspace is kept: the ticket is still wanted.
        assert!(crate::apply::wanted_workspaces(&w.state).contains(&t));
        w.pass(Span::from_secs(60));
        w.tick();
        assert_eq!(w.claim(&r).len(), 1, "a second attempt on the same step");
        assert_eq!(w.state.step(&a.step).unwrap().attempts.len(), 2);
    }

    #[test]
    fn l30_a_lease_renewal_is_not_progress() {
        let (mut w, p, r) = started();
        w.ticket(&p, "silent");
        w.tick();
        let a = w.claim(&r).remove(0);
        w.heartbeat(&r, &[a.attempt], &[(a.attempt, markers(10))]);
        // Eleven minutes of heartbeats that renew the lease and show the same markers.
        for _ in 0..44 {
            w.pass(Span::from_secs(15));
            w.heartbeat(&r, &[a.attempt], &[(a.attempt, markers(10))]);
        }
        assert!(
            w.state.attempt(&a.attempt).unwrap().is_live(),
            "the lease is renewed, so nothing has expired yet"
        );
        w.tick();
        let attempt = w.state.attempt(&a.attempt).unwrap();
        assert_eq!(
            attempt.outcome(),
            Some(&Outcome::Environment(EnvDetail::TimeoutInfra))
        );
        assert!(attempt.cancel, "the runner is asked to stop it");
        assert_eq!(
            w.heartbeat(&r, &[a.attempt], &[]),
            Reply::Cancellations(vec![a.attempt])
        );
    }

    #[test]
    fn l30_changed_markers_are_progress_and_keep_an_attempt_alive() {
        let (mut w, p, r) = started();
        w.ticket(&p, "busy");
        w.tick();
        let a = w.claim(&r).remove(0);
        for n in 0..44_u64 {
            w.pass(Span::from_secs(15));
            w.heartbeat(&r, &[a.attempt], &[(a.attempt, markers(n * 100))]);
        }
        w.tick();
        assert!(w.state.attempt(&a.attempt).unwrap().is_live());
    }

    /// Heartbeats with new markers every 14 seconds until the attempt's hard deadline, then a tick.
    fn run_past_hard_deadline(w: &mut World, r: &RunnerId, a: &crate::command::Assignment) {
        let mut n = 0;
        while w.now < a.hard_deadline {
            n += 1;
            w.pass(Span::from_secs(14));
            w.heartbeat(r, &[a.attempt], &[(a.attempt, markers(n))]);
        }
        w.tick();
    }

    #[test]
    fn the_hard_timeout_is_work_for_an_agent_and_environment_for_a_gate() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "slow");
        w.tick();
        let a = w.claim(&r).remove(0);
        run_past_hard_deadline(&mut w, &r, &a);
        assert_eq!(
            w.state.attempt(&a.attempt).unwrap().outcome(),
            Some(&Outcome::Work(WorkDetail::NoResult))
        );
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);

        let t2 = w.ticket(&p, "slow gate");
        w.pass(Span::from_minutes(1));
        w.tick();
        let implement = w
            .claim(&r)
            .into_iter()
            .find(|a| a.ticket.as_ref() == Some(&t2))
            .unwrap();
        let ok = w.ok_report(&implement.work, Money::ZERO);
        w.report(&r, implement.attempt, ok);
        w.tick();
        let gate = w
            .claim(&r)
            .into_iter()
            .find(|a| a.ticket.as_ref() == Some(&t2))
            .unwrap();
        assert!(matches!(gate.work, Work::Verify(_)));
        run_past_hard_deadline(&mut w, &r, &gate);
        assert_eq!(
            w.state.attempt(&gate.attempt).unwrap().outcome(),
            Some(&Outcome::Environment(EnvDetail::TimeoutInfra))
        );
        assert_eq!(w.state.ticket(&t2).unwrap().work_failures(), 0);
    }

    #[test]
    fn six_environment_failures_in_a_row_make_an_incident_and_a_bounded_wait() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "doomed world");
        let mut delays = Vec::new();
        for _ in 0..6 {
            w.pass(Span::from_hours(1));
            w.tick();
            let a = w.claim(&r).remove(0);
            let before = w.now;
            w.report(&r, a.attempt, Report::Infra(EnvDetail::EngineError));
            delays.push(
                w.state
                    .step(&a.step)
                    .unwrap()
                    .not_before
                    .map(|t| t.since(before).secs()),
            );
        }
        assert_eq!(
            delays[..5],
            [Some(30), Some(60), Some(120), Some(240), Some(480)]
        );
        let incident = w.state.incidents().values().next().unwrap();
        assert_eq!(incident.kind, IncidentKind::Environment);
        assert!(incident.is_open());
        let id = incident.id;
        let wait = w.state.waits().values().next().unwrap();
        assert!(wait.deadline() > w.now, "bounded by a deadline");
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        // Clearing the incident releases the step at once.
        w.send(Command::ClearIncident { incident: id });
        assert!(w.state.waits().is_empty());
        w.tick();
        assert_eq!(w.claim(&r).len(), 1);
    }

    #[test]
    fn a_rejected_credential_holds_the_account_until_a_probe_passes() {
        let (mut w, p, r) = started();
        w.ticket(&p, "no key");
        w.tick();
        let a = w.claim(&r).remove(0);
        w.report(&r, a.attempt, agent_failure(AgentEnd::CredentialRejected));
        let scripted = AccountId::scripted();
        assert!(w.state.is_refused(&ProbeSubject::Account(scripted.clone())));
        assert_eq!(
            w.state.step(&a.step).unwrap().not_before,
            None,
            "no backoff"
        );
        w.tick();
        assert!(w.claim(&r).is_empty());
        assert!(matches!(
            w.state.holds().values().next().unwrap().reason,
            HoldReason::Budget(_)
        ));
        w.probe(ProbeSubject::Account(scripted), ProbeOutcome::Passed);
        w.tick();
        assert_eq!(w.claim(&r).len(), 1);
        assert!(w.state.waits().is_empty());
    }

    // -------------------------------------------------------------------------- budget

    #[test]
    fn r13_a_reading_over_the_reserve_holds_agent_steps_until_the_reset_with_no_command() {
        let (mut w, p, r) = started();
        w.ticket(&p, "wait for the weekend");
        let resets = w.now.plus(Span::from_hours(3));
        w.usage("scripted", 85, resets);
        w.tick();
        assert!(
            w.claim(&r).is_empty(),
            "85% used leaves less than the 20% reserve"
        );
        let hold = w.state.holds().values().next().unwrap();
        assert_eq!(
            (hold.reason.clone(), hold.until),
            (HoldReason::Budget(AccountId::scripted()), Some(resets))
        );
        // Nobody says anything; the clock passes the reset.
        w.now = resets.plus(Span::from_secs(1));
        w.tick();
        assert_eq!(w.claim(&r).len(), 1);
        assert!(
            w.state
                .account(&AccountId::scripted())
                .unwrap()
                .usage
                .hold_until
                .is_none()
        );
    }

    #[test]
    fn r13_a_usage_limit_in_the_middle_of_an_attempt_is_budget_not_work() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "limit hit");
        w.tick();
        let a = w.claim(&r).remove(0);
        let resets = w.now.plus(Span::from_hours(5));
        w.report(
            &r,
            a.attempt,
            agent_failure(AgentEnd::UsageLimited {
                resets: Some(resets),
            }),
        );
        assert_eq!(
            w.state.attempt(&a.attempt).unwrap().outcome(),
            Some(&Outcome::Budget)
        );
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        assert_eq!(w.state.step(&a.step).unwrap().state, StepState::Ready);
        assert_eq!(
            w.state.waits().values().next().unwrap().deadline(),
            resets,
            "a wait until the reset time"
        );
        w.tick();
        assert!(w.claim(&r).is_empty());
        w.now = resets.plus(Span::from_secs(2));
        w.tick();
        assert!(w.state.waits().is_empty(), "the wait ended by itself");
        let again = w.claim(&r);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].step, a.step);
    }

    /// enforces: L27
    #[test]
    fn an_unknown_reading_holds_nothing_and_non_agent_steps_run_during_a_hold() {
        let (mut w, p, r) = started();
        w.send(Command::UsageReading(AccountReading {
            account: AccountId::scripted(),
            reading: Reading::Unknown,
        }));
        let t = w.ticket(&p, "go");
        w.tick();
        let a = w.claim(&r).remove(0);
        let ok = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, ok);
        w.usage("scripted", 95, w.now.plus(Span::from_hours(2)));
        w.tick();
        let list = w.claim(&r);
        assert_eq!(list.len(), 1, "verify is not an agent step");
        assert!(matches!(list[0].work, Work::Verify(_)));
        let ok = w.ok_report(&list[0].work, Money::ZERO);
        w.report(&r, list[0].attempt, ok);
        w.tick();
        assert!(w.claim(&r).is_empty(), "review is an agent step and waits");
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Active);
    }

    fn kernel_world() -> (World, ProjectId, ProjectId, RunnerId) {
        let mut policy = Policy::default();
        policy.budget.weekly_floor = Money::from_units(10);
        policy.limits.per_project = 8;
        policy.limits.max_parallel = 8;
        let mut w = World::with_policy(policy);
        let kernel = w.project("factory", "FAC", true);
        let product = w.project("site", "SITE", false);
        let r = w.runner("r1", 32);
        (w, kernel, product, r)
    }

    #[test]
    fn r14_self_work_at_its_share_waits_except_p0_and_product_work_goes_on() {
        let (mut w, kernel, product, r) = kernel_world();
        // The share is 20% of a $10 floor: $2. One kernel attempt spends $3.
        let first = w.ticket(&kernel, "self work one");
        w.tick();
        let a = w.claim(&r).remove(0);
        let report = w.ok_report(&a.work, Money::from_units(3));
        w.report(&r, a.attempt, report);
        let more = w.ticket(&kernel, "self work two");
        let mut urgent = NewTicket::change(kernel.clone(), "self work urgent", command_criterion());
        urgent.priority = Priority::P0;
        let urgent = w.create(urgent);
        let other = w.ticket(&product, "customer work");
        w.tick();
        let list = w.claim(&r);
        let tickets: Vec<TicketId> = list.iter().filter_map(|a| a.ticket.clone()).collect();
        // First's verify is not an agent step; the p0 and the product ticket go.
        assert!(
            tickets.contains(&first) && tickets.contains(&urgent) && tickets.contains(&other),
            "{tickets:?}"
        );
        assert!(!tickets.contains(&more), "self work two waits");
        let held: Vec<_> = w
            .state
            .holds()
            .values()
            .filter(|h| h.reason == HoldReason::SelfWorkShare)
            .collect();
        assert!(!held.is_empty() && held.iter().all(|h| h.until.is_some()));
    }

    #[test]
    fn r14_an_attempt_in_flight_counts_against_the_share_before_it_has_cost_anything() {
        let (mut w, kernel, _product, r) = kernel_world();
        w.ticket(&kernel, "one");
        w.ticket(&kernel, "two");
        w.tick();
        assert_eq!(w.claim(&r).len(), 1);
    }

    #[test]
    fn l27_a_later_reading_that_resets_sooner_does_not_shorten_a_hold() {
        let (mut w, _p, _r) = started();
        let long = w.now.plus(Span::from_hours(5));
        w.usage("scripted", 95, long);
        w.usage("scripted", 95, w.now.plus(Span::from_hours(1)));
        let account = &w.state.accounts()[&AccountId::scripted()];
        assert_eq!(account.usage.hold_until, Some(long));
    }
    #[test]
    fn r14_a_sprint_lifts_the_share_until_its_date_passes() {
        let (mut w, kernel, _product, r) = kernel_world();
        let mut policy = w.state.policy().clone();
        policy.budget.self_work_sprint_until = Some(w.now.plus(Span::from_hours(2)));
        w.send(Command::SetPolicy(Box::new(policy)));
        w.ticket(&kernel, "a");
        w.tick();
        let a = w.claim(&r).remove(0);
        let report = w.ok_report(&a.work, Money::from_units(3));
        w.report(&r, a.attempt, report);
        let b = w.ticket(&kernel, "b");
        w.tick();
        let during = w.claim(&r);
        assert!(
            during.iter().any(|a| a.ticket.as_ref() == Some(&b)),
            "in a sprint the share is 100%"
        );
        w.pass(Span::from_hours(3));
        let c = w.ticket(&kernel, "c");
        w.tick();
        let after = w.claim(&r);
        assert!(
            after.iter().all(|a| a.ticket.as_ref() != Some(&c)),
            "the sprint expired by itself"
        );
    }

    #[test]
    fn the_ticket_cost_ceiling_parks_a_ticket_at_any_time() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "expensive");
        w.tick();
        let a = w.claim(&r).remove(0);
        let report = w.ok_report(&a.work, Money::from_units(10));
        w.report(&r, a.attempt, report);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(
            ticket.state,
            TicketState::Parked,
            "the standard ceiling is 10"
        );
        assert!(ticket.park.as_ref().unwrap().why.contains("ceiling"));
        assert!(w.state.attempts().values().all(|a| !a.is_live()));
    }

    #[test]
    fn every_finished_attempt_writes_one_spend_row() {
        let (mut w, p, r) = started();
        w.ticket(&p, "ledger");
        w.tick();
        let a = w.claim(&r).remove(0);
        let report = w.ok_report(&a.work, Money::from_units(2));
        w.report(&r, a.attempt, report);
        let row = &w.state.spend()[0];
        assert_eq!(
            (row.attempt, row.cost, row.outcome, row.step_kind.as_str()),
            (
                a.attempt,
                Money::from_units(2),
                OutcomeClass::Ok,
                "implement"
            )
        );
        assert_eq!(row.account, Some(AccountId::scripted()));
    }

    #[test]
    fn r18_an_empty_queue_for_a_simulated_day_makes_no_attempt_and_spends_nothing() {
        let (mut w, _p, r) = started();
        w.state.take_changes();
        for n in 0..17_280 {
            w.tick();
            if n % 6 == 0 {
                assert!(w.claim(&r).is_empty());
            }
        }
        assert!(w.state.attempts().is_empty());
        assert!(w.state.spend().is_empty());
        assert!(w.state.incidents().is_empty());
        assert!(
            w.state.take_changes().events.is_empty(),
            "an idle tick writes no audit event"
        );
    }

    // ------------------------------------------------------------- scheduling safety

    #[test]
    fn r03_an_injected_stuck_hold_makes_a_stall_incident_within_three_ticks() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "stuck forever");
        assert_eq!(
            w.send(Command::InjectStuckHold { ticket: t.clone() }),
            Reply::Done
        );
        for _ in 0..2 {
            w.tick();
            w.heartbeat(&r, &[], &[]);
        }
        assert!(w.state.incidents().is_empty());
        w.tick();
        let incident = w
            .state
            .incidents()
            .values()
            .next()
            .expect("a stall incident");
        assert_eq!(incident.kind, IncidentKind::Stall);
        assert!(incident.subjects.contains(&format!("ticket/{t}")));
        assert!(w.claim(&r).is_empty(), "the stuck item really is held");
    }

    #[test]
    fn a_held_item_with_a_bounded_reason_is_not_a_stall() {
        let (mut w, p, r) = started();
        w.ticket(&p, "waiting for budget");
        w.usage("scripted", 99, w.now.plus(Span::from_hours(12)));
        for _ in 0..10 {
            w.tick();
            w.heartbeat(&r, &[], &[]);
        }
        assert!(w.state.incidents().is_empty());
    }

    #[test]
    fn pause_holds_agent_steps_and_resume_releases_them() {
        let (mut w, p, r) = started();
        w.ticket(&p, "paused");
        w.send(Command::Pause);
        w.tick();
        assert!(w.claim(&r).is_empty());
        assert_eq!(
            w.state.holds().values().next().unwrap().reason,
            HoldReason::Paused
        );
        w.send(Command::Resume);
        w.tick();
        assert_eq!(w.claim(&r).len(), 1);
    }

    #[test]
    fn parallel_limits_hold_the_third_agent_step_of_a_project() {
        let (mut w, p, r) = started();
        for n in 0..3 {
            w.ticket(&p, &format!("parallel {n}"));
        }
        w.tick();
        let list = w.claim(&r);
        assert_eq!(list.len(), 2, "two per project");
        w.tick();
        assert!(
            w.state
                .holds()
                .values()
                .any(|h| h.reason == HoldReason::ProjectLimit && h.until.is_some())
        );
    }

    #[test]
    fn an_account_with_a_limit_runs_one_step_at_a_time_and_says_why_the_next_waits() {
        let (mut w, p, r) = started();
        let account = AccountId::scripted();
        let mut policy = w.state.policy().clone();
        policy.account_parallel.insert(account.clone(), 1);
        w.send(Command::SetPolicy(Box::new(policy)));
        for n in 0..2 {
            w.ticket(&p, &format!("alone {n}"));
        }
        w.tick();
        assert_eq!(w.claim(&r).len(), 1);
        w.tick();
        assert!(
            w.state
                .holds()
                .values()
                .any(|h| h.reason == HoldReason::AccountBusy(account.clone()) && h.until.is_some())
        );
    }

    #[test]
    fn l22_a_step_with_overlapping_path_hints_is_passed_over_once() {
        let (mut w, p, r) = started();
        let mut a = NewTicket::change(p.clone(), "a", command_criterion());
        a.path_hints = vec!["src/lib.rs".into()];
        let mut b = NewTicket::change(p.clone(), "b", command_criterion());
        b.path_hints = vec!["src/".into()];
        b.priority = Priority::P3;
        let a = w.create(a);
        let b = w.create(b);
        w.tick();
        let first = w.claim(&r);
        assert_eq!(
            first
                .iter()
                .filter_map(|x| x.ticket.clone())
                .collect::<Vec<_>>(),
            vec![a],
            "b overlaps a and is passed over"
        );
        let step_b = w
            .state
            .run(&w.state.ticket(&b).unwrap().run.unwrap())
            .unwrap()
            .steps[0];
        assert!(w.state.step(&step_b).unwrap().skipped_once);
        let second = w.claim(&r);
        assert_eq!(
            second
                .iter()
                .filter_map(|x| x.ticket.clone())
                .collect::<Vec<_>>(),
            vec![b],
            "and let through the next time"
        );
    }

    #[test]
    fn a_broken_base_holds_change_work_except_its_fix() {
        let (mut w, p, r) = started();
        let fix = w.ticket(&p, "fix the base");
        w.ticket(&p, "ordinary change");
        w.state.project_mut(&p).unwrap().base_broken = Some(fix.clone());
        w.tick();
        let list = w.claim(&r);
        let tickets: Vec<_> = list.iter().filter_map(|x| x.ticket.clone()).collect();
        assert_eq!(tickets, vec![fix]);
        assert!(
            w.state
                .holds()
                .values()
                .any(|h| h.reason == HoldReason::BaseBroken)
        );
    }

    // --------------------------------------------------------------- questions and waits

    fn blocked_report(question: bool) -> Report {
        let q = Question {
            text: "which database?".into(),
            options: vec!["sqlite".into(), "postgres".into()],
            recommended: 0,
            reversible: false,
            effects: Vec::new(),
        };
        Report::Agent(Box::new(AgentReport {
            end: AgentEnd::Finished,
            result: Some(AgentOutput::Implement(ImplementOutput {
                claim: AgentClaim::Blocked,
                summary: "need an answer".into(),
                plain_summary: "need an answer".into(),
                evidence: Vec::new(),
                questions: if question { vec![q] } else { Vec::new() },
                discovered: Vec::new(),
            })),
            invalid: Vec::new(),
            head: None,
            cost: Money::ZERO,
            tokens_in: 0,
            tokens_out: 0,
            inputs_opened: Vec::new(),
            inputs_offered: Vec::new(),
            notes_cut: false,
            files: Vec::new(),
            usage: Vec::new(),
            cost_known: true,
        }))
    }

    fn first_question(state: &State) -> TicketId {
        state
            .tickets()
            .values()
            .find(|t| matches!(t.kind, TicketKind::Question(_)))
            .unwrap()
            .id
            .clone()
    }

    #[test]
    fn a_question_blocks_only_the_asking_ticket_and_its_answer_unblocks_it() {
        let (mut w, p, r) = started();
        let asker = w.ticket(&p, "needs a decision");
        let other = w.ticket(&p, "independent");
        w.tick();
        let list = w.claim(&r);
        let a = list
            .iter()
            .find(|a| a.ticket.as_ref() == Some(&asker))
            .unwrap();
        w.report(&r, a.attempt, blocked_report(true));
        let question = first_question(&w.state);
        assert!(w.state.is_blocked(w.state.ticket(&asker).unwrap()));
        assert!(!w.state.is_blocked(w.state.ticket(&other).unwrap()));
        assert!(w.state.needs_human(&question));
        assert_eq!(w.state.ticket(&asker).unwrap().work_failures(), 0);
        let wait = w
            .state
            .wait_for(&WaitSubject::Question(question.clone()))
            .unwrap();
        assert!(wait.deadline() > w.now);
        w.tick();
        assert!(
            w.claim(&r)
                .iter()
                .all(|x| x.ticket.as_ref() != Some(&asker))
        );
        let bad = w.send(Command::AnswerQuestion {
            ticket: question.clone(),
            choice: 9,
            note: String::new(),
        });
        assert_eq!(refusal(&bad), RefusalCode::BadAnswer);
        let not_one = w.send(Command::AnswerQuestion {
            ticket: asker.clone(),
            choice: 0,
            note: String::new(),
        });
        assert_eq!(refusal(&not_one), RefusalCode::NotAQuestion);
        assert_eq!(
            w.send(Command::AnswerQuestion {
                ticket: question,
                choice: 1,
                note: "postgres".into()
            }),
            Reply::Done
        );
        w.tick();
        assert!(
            w.claim(&r)
                .iter()
                .any(|x| x.ticket.as_ref() == Some(&asker)),
            "the step goes again with the answer"
        );
    }

    #[test]
    fn r06_a_ticket_whose_agent_always_waits_is_bounded_by_its_wait_deadline_then_parked() {
        let (mut w, p, r) = started();
        let asker = w.ticket(&p, "stuck on a question");
        w.tick();
        let a = w.claim(&r).remove(0);
        w.report(&r, a.attempt, blocked_report(true));
        w.pass(Span::from_days(8));
        w.tick();
        assert_eq!(w.state.ticket(&asker).unwrap().state, TicketState::Parked);
        assert!(w.state.waits().is_empty());
    }

    #[test]
    fn a_reversible_question_with_a_deadline_applies_its_recommended_default() {
        let (mut w, p, _r) = started();
        let asker = w.ticket(&p, "default me");
        let mut question = NewTicket::change(p.clone(), "tabs or spaces?", Vec::new());
        question.kind = NewKind::Question {
            options: vec!["spaces".into(), "tabs".into()],
            recommended: 0,
            deadline: Some(w.now.plus(Span::from_hours(2))),
            reversible: true,
            asked_by: Some(asker.clone()),
        };
        let q = w.create(question);
        assert!(w.state.is_blocked(w.state.ticket(&asker).unwrap()));
        w.pass(Span::from_hours(3));
        w.tick();
        let TicketKind::Question(data) = &w.state.ticket(&q).unwrap().kind else {
            panic!()
        };
        let answer = data.answer.as_ref().unwrap();
        assert!(answer.by_default && answer.choice == 0);
        assert!(!w.state.is_blocked(w.state.ticket(&asker).unwrap()));
    }

    #[test]
    fn cancelling_a_question_parks_the_ticket_that_waited_for_it() {
        let (mut w, p, r) = started();
        let asker = w.ticket(&p, "asker");
        w.tick();
        let a = w.claim(&r).remove(0);
        w.report(&r, a.attempt, blocked_report(true));
        let q = first_question(&w.state);
        w.send(Command::CancelTicket { ticket: q });
        assert_eq!(w.state.ticket(&asker).unwrap().state, TicketState::Parked);
    }

    #[test]
    fn a_blocked_result_that_asks_nothing_is_handed_back_once_and_then_counted() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "needs a person");
        w.tick();
        let a = w.claim(&r).remove(0);
        w.report(&r, a.attempt, blocked_report(false));
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(
            (ticket.state, ticket.work_failures()),
            (TicketState::Active, 0)
        );
        assert!(!w.state.step(&a.step).unwrap().handed_back.is_empty());
        w.pass(Span::from_secs(10));
        w.tick();
        let again = w.claim(&r).remove(0);
        assert_eq!(again.step, a.step, "the same step runs again");
        w.report(&r, again.attempt, blocked_report(false));
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Active);
        assert!(
            w.state
                .tickets()
                .values()
                .all(|t| !matches!(t.kind, TicketKind::Question(_)))
        );
    }

    #[test]
    fn g3_the_kernel_runs_the_result_rules_again_on_what_a_runner_passes_on() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "trusting runner");
        w.tick();
        let a = w.claim(&r).remove(0);
        let mut report = w.ok_report(&a.work, Money::ZERO);
        if let Report::Agent(agent) = &mut report
            && let Some(AgentOutput::Implement(o)) = &mut agent.result
        {
            o.plain_summary = "Run `make` to see it.".into();
        }
        w.report(&r, a.attempt, report);
        let handed_back = &w.state.step(&a.step).unwrap().handed_back;
        assert!(handed_back[0].contains("plain words"), "{handed_back:?}");
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
    }

    #[test]
    fn work_an_agent_discovers_is_filed_linked_to_where_it_was_found() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "found something");
        w.tick();
        let a = w.claim(&r).remove(0);
        let mut report = w.ok_report(&a.work, Money::ZERO);
        if let Report::Agent(agent) = &mut report
            && let Some(AgentOutput::Implement(o)) = &mut agent.result
        {
            o.discovered = vec![Discovered {
                kind: WorkKind::Change,
                title: "tidy the module".into(),
                body: "later".into(),
            }];
        }
        w.report(&r, a.attempt, report);
        let found = w
            .state
            .tickets()
            .values()
            .find(|x| x.discovered_from.as_ref() == Some(&t))
            .unwrap();
        assert_eq!(found.title, "tidy the module");
    }

    // ---------------------------------------------------------- effects and incidents

    #[test]
    fn an_effect_result_is_applied_exactly_once() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "cancel me");
        w.tick();
        let a = w.claim(&r).remove(0);
        let ok = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, ok);
        w.send(Command::CancelTicket { ticket: t });
        let effect = *w.state.effects().keys().next().unwrap();
        assert_eq!(
            w.send(Command::EffectDone {
                effect,
                result: EffectResult::Done
            }),
            Reply::Done
        );
        w.state.take_changes();
        let before = w.state.clone();
        let again = w.send(Command::EffectDone {
            effect,
            result: EffectResult::Done,
        });
        assert_eq!(refusal(&again), RefusalCode::WrongState);
        assert_eq!(w.state, before);
        assert!(w.state.take_changes().touched.is_empty());
        let unknown = w.send(Command::EffectDone {
            effect: EffectId::new(77),
            result: EffectResult::Done,
        });
        assert_eq!(refusal(&unknown), RefusalCode::UnknownEffect);
    }

    #[test]
    fn an_incident_with_the_same_fingerprint_counts_instead_of_repeating_and_can_be_cleared() {
        let mut w = World::new();
        let first = w.state.open_incident(
            IncidentKind::Environment,
            "same-thing",
            "it broke",
            vec![],
            w.now,
        );
        w.pass(Span::from_secs(5));
        let second = w.state.open_incident(
            IncidentKind::Environment,
            "same-thing",
            "it broke",
            vec![],
            w.now,
        );
        assert_eq!(first, second);
        let incident = w.state.incident(&first).unwrap();
        assert_eq!((incident.count, incident.first < incident.last), (2, true));
        w.send(Command::ClearIncident { incident: first });
        assert!(!w.state.incident(&first).unwrap().is_open());
        let unknown = w.send(Command::ClearIncident {
            incident: IncidentId::new(50),
        });
        assert_eq!(refusal(&unknown), RefusalCode::UnknownIncident);
    }

    fn new_incident(fingerprint: &str, ticks: Option<ReplayRange>) -> Command {
        Command::RecordIncident(Box::new(NewIncident {
            kind: IncidentKind::Environment,
            fingerprint: fingerprint.to_string(),
            summary: "Actions could not be carried out.".to_string(),
            detail: "The last one failed six times in a row.".to_string(),
            subjects: vec!["outage:local".to_string()],
            ticks,
        }))
    }

    #[test]
    fn recording_an_incident_is_one_command_and_one_open_incident_per_fingerprint() {
        let mut w = World::new();
        let range = ReplayRange {
            from_tick: 2,
            to_tick: 9,
        };
        assert_eq!(
            w.send(new_incident("outage:local", Some(range))),
            Reply::Done
        );
        w.pass(Span::from_secs(5));
        assert_eq!(w.send(new_incident("outage:local", None)), Reply::Done);
        assert_eq!(w.send(new_incident("outage:other", None)), Reply::Done);
        let all: Vec<_> = w.state.incidents().values().collect();
        assert_eq!(all.len(), 2, "one incident for each fingerprint");
        let first = all
            .iter()
            .find(|i| i.fingerprint == "outage:local")
            .unwrap();
        assert_eq!(first.count, 2);
        assert_eq!(first.replay, Some(range), "the first range stays");
        assert_eq!(first.detail, "The last one failed six times in a row.");
        assert!(first.last > first.first);
        let events = w.state.take_changes().events;
        assert_eq!(
            events
                .iter()
                .filter(|e| EventKind::parse(&e.kind) == Some(EventKind::IncidentOpened))
                .count(),
            2
        );
    }

    #[test]
    fn an_incident_without_a_fingerprint_or_with_a_backwards_range_is_refused() {
        let mut w = World::new();
        let bad = |w: &mut World, command: Command| refusal(&w.send(command));
        assert_eq!(
            bad(&mut w, new_incident("  ", None)),
            RefusalCode::InvalidRequest
        );
        let backwards = ReplayRange {
            from_tick: 9,
            to_tick: 2,
        };
        assert_eq!(
            bad(&mut w, new_incident("x", Some(backwards))),
            RefusalCode::InvalidRequest
        );
        assert!(w.state.incidents().is_empty());
    }

    #[test]
    fn capturing_a_replay_range_fills_it_once_and_refuses_an_unknown_incident() {
        let mut w = World::new();
        let id = w.state.open_incident(
            IncidentKind::Invariant,
            "inv",
            "a check failed",
            vec![],
            w.now,
        );
        let range = ReplayRange {
            from_tick: 1,
            to_tick: 3,
        };
        let other = ReplayRange {
            from_tick: 5,
            to_tick: 6,
        };
        let capture = |incident, range| Command::CaptureReplay { incident, range };
        assert_eq!(w.send(capture(id, range)), Reply::Done);
        assert_eq!(w.send(capture(id, other)), Reply::Done);
        assert_eq!(w.state.incident(&id).unwrap().replay, Some(range));
        assert_eq!(
            refusal(&w.send(capture(IncidentId::new(50), range))),
            RefusalCode::UnknownIncident
        );
    }

    #[test]
    fn a_policy_is_validated_before_it_replaces_the_current_one() {
        let mut w = World::new();
        let mut bad = Policy::default();
        bad.escalation.park_at = 1;
        assert_eq!(
            refusal(&w.send(Command::SetPolicy(Box::new(bad)))),
            RefusalCode::InvalidPolicy
        );
        assert_eq!(w.state.policy(), &Policy::default());
        let mut good = Policy::default();
        good.limits.per_project = 3;
        assert_eq!(w.send(Command::SetPolicy(Box::new(good))), Reply::Done);
        assert_eq!(w.state.policy().limits.per_project, 3);
    }

    // ------------------------------------------------------------ changes and events

    #[test]
    fn take_changes_names_what_a_command_touched_and_drains() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        let changes = w.state.take_changes();
        assert!(changes.touched.contains(&EntityRef::Project(p.clone())));
        assert!(
            changes
                .events
                .iter()
                .any(|e| EventKind::parse(&e.kind) == Some(EventKind::ProjectAdded))
        );
        assert!(w.state.take_changes().touched.is_empty());
        let t = w.ticket(&p, "something");
        let changes = w.state.take_changes();
        assert!(changes.touched.contains(&EntityRef::Ticket(t)));
        assert!(
            changes.touched.contains(&EntityRef::Project(p)),
            "the project's ticket counter moved"
        );
    }

    #[test]
    fn the_state_round_trips_through_json_and_equals_itself() {
        let (mut w, p, r) = started();
        w.ticket(&p, "round trip");
        w.run_to_quiet(&r, 3);
        let json = serde_json::to_string(&w.state).unwrap();
        let back: State = serde_json::from_str(&json).unwrap();
        assert_eq!(back, w.state);
    }

    #[test]
    fn the_same_commands_make_the_same_state_and_the_same_ids() {
        let play = || {
            let (mut w, p, r) = started();
            w.ticket(&p, "determinism");
            w.run_to_quiet(&r, 20);
            w.state
        };
        assert_eq!(play(), play());
    }

    #[test]
    fn r01_two_hung_gates_are_ended_at_the_no_progress_timeout_and_everything_else_proceeds() {
        let mut policy = Policy::default();
        policy.limits.per_project = 8;
        policy.limits.max_parallel = 8;
        let mut w = World::with_policy(policy);
        let p = w.project("app", "APP", false);
        let r = w.runner("only", 4);
        let hung: Vec<TicketId> = (0..2)
            .map(|n| w.ticket(&p, &format!("hangs {n}")))
            .collect();
        // Get both to `verify` and let each gate hang with no output.
        let mut gates = Vec::new();
        for _ in 0..4 {
            w.tick();
            for a in w.claim(&r) {
                match a.work {
                    Work::Agent(_) => {
                        let ok = w.ok_report(&a.work, Money::ZERO);
                        w.report(&r, a.attempt, ok);
                    }
                    Work::Verify(_) => gates.push(a),
                    Work::Command(_) | Work::MergeCandidate(_) | Work::Probe(_) => {}
                }
            }
        }
        assert_eq!(gates.len(), 2, "both gates run");
        let others: Vec<TicketId> = (0..6)
            .map(|n| w.ticket(&p, &format!("waiting {n}")))
            .collect();
        w.tick();
        assert!(
            w.claim(&r).is_empty(),
            "the two hung gates hold all of the runner's capacity"
        );
        // Eleven minutes pass: the runner heartbeats the gates, which show no output.
        for _ in 0..44 {
            w.pass(Span::from_secs(15));
            let running: Vec<AttemptId> = gates.iter().map(|g| g.attempt).collect();
            let progress: Vec<_> = running.iter().map(|a| (*a, markers(0))).collect();
            w.heartbeat(&r, &running, &progress);
        }
        w.tick();
        for g in &gates {
            let attempt = w.state.attempt(&g.attempt).unwrap();
            assert_eq!(
                attempt.outcome(),
                Some(&Outcome::Environment(EnvDetail::TimeoutInfra))
            );
            assert!(attempt.cancel);
        }
        for t in &hung {
            assert_eq!(
                w.state.ticket(t).unwrap().work_failures(),
                0,
                "no ticket loses a work-failure count"
            );
        }
        w.tick();
        let after = w.claim(&r);
        assert!(!after.is_empty(), "capacity is back");
        assert!(
            after
                .iter()
                .any(|a| a.ticket.as_ref().is_some_and(|t| others.contains(t))),
            "the others proceed"
        );
    }

    fn failing_review(cost: Money) -> Report {
        let finding = crate::output::Finding {
            kind: crate::output::FindingKind::Defect,
            blocking: true,
            file: Some("src/a.rs".into()),
            line: Some(1),
            claim: "it breaks".into(),
            evidence: "cargo test: 1 failed".into(),
            class: None,
        };
        Report::Agent(Box::new(AgentReport {
            end: AgentEnd::Finished,
            result: Some(AgentOutput::Review(crate::output::ReviewOutput {
                findings: vec![finding],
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

    #[test]
    fn r06_a_change_that_always_fails_review_parks_at_the_cap_with_its_cost_under_the_ceiling() {
        let (mut w, p, r) = started();
        let t = w.ticket(&p, "never good enough");
        let cost = Money::from_micros(500_000);
        for _ in 0..40 {
            w.pass(Span::from_secs(10));
            w.tick();
            for a in w.claim(&r) {
                let report = match &a.work {
                    Work::Agent(agent) if agent.role == crate::types::Role::Review => {
                        failing_review(cost)
                    }
                    Work::Agent(_)
                    | Work::Command(_)
                    | Work::Verify(_)
                    | Work::MergeCandidate(_)
                    | Work::Probe(_) => w.ok_report(&a.work, cost),
                };
                w.report(&r, a.attempt, report);
            }
        }
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Parked);
        assert_eq!(ticket.work_failures(), 6, "it stopped at the cap");
        assert!(
            ticket.cost < w.state.policy().ceiling(Profile::Standard),
            "and cost less than its ceiling: {}",
            ticket.cost
        );
        assert!(
            w.state.eval_cases().iter().any(|c| c.ticket == t),
            "a parked ticket is kept as an evaluation case"
        );
    }
}
