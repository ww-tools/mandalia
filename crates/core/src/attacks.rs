//! Attacks on the engine (review of the domain crate): inputs a runner, a person or a clock
//! could produce that the happy-path scenarios never do. Every one must end in a typed
//! refusal, a classed outcome or an incident, never a panic, never a broken invariant
//! (`World::send` checks all of them after every command, and that a refusal changes
//! nothing), and never a ticket that can make no progress without a recorded, bounded wait
//! or a place in the needs-you queue (L3, checked by invariant 11).

#[cfg(test)]
mod tests {
    use crate::apply::apply;
    use crate::command::AccountReading;
    use crate::command::{
        AgentEnd, AgentReport, Command, MergeReport, NewKind, NewTicket, ProbeOutcome,
        ProbeSubject, RefusalCode, Reply, Report, Work,
    };
    use crate::invariants;
    use crate::manifest::Manifest;
    use crate::model::account::{Reading, UsageWindow};
    use crate::model::attempt::{EnvDetail, Markers, Outcome, WorkDetail};
    use crate::model::effect::{EffectKind, EffectResult, EffectState};
    use crate::model::run::{RunState, StepSpec, StepState};
    use crate::model::ticket::{TicketKind, TicketState};
    use crate::model::wait::{OnTimeout, WaitSubject};
    use crate::output::{DiagnoseOutput, DraftRequest};
    use crate::policy::{MergeMode, Policy};
    use crate::sim::{
        World, command_criterion, diagnose_report, failing_facts, gated_manifest, kind_of, refusal,
        rig,
    };
    use crate::state::State;
    use crate::time::{Money, Span, Time};
    use crate::types::AccountId;
    use crate::types::{ForgeId, PipelineRef, Profile, ProjectId, RunnerId, TicketId};
    use std::collections::BTreeSet;

    fn state_of(w: &World, t: &TicketId) -> TicketState {
        w.state.ticket(t).unwrap().state
    }

    fn crashed(cost: Money) -> Report {
        Report::Agent(Box::new(AgentReport {
            end: AgentEnd::Crashed,
            result: None,
            invalid: Vec::new(),
            head: None,
            cost,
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

    // ------------------------------------------------------------ the empty state

    fn kind_name(command: &Command) -> &'static str {
        match command {
            Command::AddProject(_) => "AddProject",
            Command::RemoveProject { .. } => "RemoveProject",
            Command::SetManifest { .. } => "SetManifest",
            Command::ManifestRead { .. } => "ManifestRead",
            Command::CreateTicket(_) => "CreateTicket",
            Command::CancelTicket { .. } => "CancelTicket",
            Command::AnswerQuestion { .. } => "AnswerQuestion",
            Command::RestartTicket { .. } => "RestartTicket",
            Command::Approve { .. } => "Approve",
            Command::Pause => "Pause",
            Command::Resume => "Resume",
            Command::StartRun { .. } => "StartRun",
            Command::StartProbe { .. } => "StartProbe",
            Command::CreateDraft { .. } => "CreateDraft",
            Command::ReviseDraft { .. } => "ReviseDraft",
            Command::StartDraft { .. } => "StartDraft",
            Command::DropDraft { .. } => "DropDraft",
            Command::StartOnboard { .. } => "StartOnboard",
            Command::AcceptOnboard { .. } => "AcceptOnboard",
            Command::SetService { .. } => "SetService",
            Command::SetSchedule { .. } => "SetSchedule",
            Command::SetPolicy(_) => "SetPolicy",
            Command::ClearIncident { .. } => "ClearIncident",
            Command::EndIncident { .. } => "EndIncident",
            Command::RecordIncident(_) => "RecordIncident",
            Command::CaptureReplay { .. } => "CaptureReplay",
            Command::ImportBacklog { .. } => "ImportBacklog",
            Command::RunnerRegister(_) => "RunnerRegister",
            Command::RunnerClaim { .. } => "RunnerClaim",
            Command::RunnerHeartbeat { .. } => "RunnerHeartbeat",
            Command::RunnerReport { .. } => "RunnerReport",
            Command::EffectDone { .. } => "EffectDone",
            Command::MainMoved { .. } => "MainMoved",
            Command::UsageReading(_) => "UsageReading",
            Command::CredentialProbe { .. } => "CredentialProbe",
            Command::CredentialSet(_) => "CredentialSet",
            Command::CredentialRemoved { .. } => "CredentialRemoved",
            Command::AcceptTerms { .. } => "AcceptTerms",
            Command::InstallProgram { .. } => "InstallProgram",
            Command::ServiceObserved { .. } => "ServiceObserved",
            Command::Tick => "Tick",
            Command::Prune => "Prune",
            Command::InjectStuckHold { .. } => "InjectStuckHold",
        }
    }

    #[test]
    fn every_command_against_an_empty_state_is_refused_or_harmless_and_never_breaks_a_rule() {
        let commands = crate::command::tests::commands();
        // Every variant is in the list: adding one to `Command` stops this match compiling,
        // and the list below then has to grow with it.
        let kinds: BTreeSet<&str> = commands.iter().map(kind_name).collect();
        assert_eq!(
            kinds.len(),
            43,
            "a command variant is missing from the list: {kinds:?}"
        );
        for command in &commands {
            let mut state = State::new(Policy::default());
            let before = state.clone();
            let reply = apply(&mut state, command.clone(), Time::from_millis(5));
            if matches!(reply, Reply::Refused(_)) {
                assert_eq!(state, before, "a refusal changed the state: {command:?}");
            }
            assert!(invariants::check(&state).is_empty(), "{command:?}");
        }
        // And all of them in a row against one state, whatever the earlier ones did.
        let mut state = State::new(Policy::default());
        for (n, command) in commands.into_iter().enumerate() {
            apply(&mut state, command, Time::from_millis(1_000 * n as i64));
            assert!(invariants::check(&state).is_empty());
        }
    }

    #[test]
    fn bad_ids_in_stored_or_sent_input_are_refused_when_they_are_read() {
        for bad in [
            "",
            "UPPER",
            "has space",
            "../up",
            "trailing-",
            "-leading",
            "ünï",
            &"x".repeat(200),
        ] {
            assert!(ProjectId::parse(bad).is_err(), "{bad:?}");
            let json = format!(r#"{{"RunnerClaim":{{"runner":{bad:?}}}}}"#);
            assert!(serde_json::from_str::<Command>(&json).is_err(), "{bad:?}");
        }
        assert!(serde_json::from_str::<Command>(r#"{"CancelTicket":{"ticket":"nope"}}"#).is_err());
        assert!(
            serde_json::from_str::<Command>(
                r#"{"MainMoved":{"project":"app","sha":"abc","tree":"def"}}"#
            )
            .is_err()
        );
    }

    // ----------------------------------------------------- reports and heartbeats

    #[test]
    fn a_second_report_for_the_same_attempt_is_refused_and_the_first_stands() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "race");
        let a = w.next_work(&r);
        let report = w.ok_report(&a.work, Money::ZERO);
        assert_eq!(w.report(&r, a.attempt, report.clone()), Reply::Done);
        let after_first = w.state.clone();
        let again = w.report(&r, a.attempt, report);
        assert_eq!(refusal(&again), RefusalCode::AttemptFinished);
        assert_eq!(w.state, after_first, "exactly once");
        // A different report for the same finished attempt (the race loser says it failed).
        let crash = w.report(&r, a.attempt, crashed(Money::ZERO));
        assert_eq!(refusal(&crash), RefusalCode::AttemptFinished);
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
    }

    #[test]
    fn a_report_from_a_runner_that_does_not_hold_the_attempt_is_refused_and_the_attempt_lives() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "mine");
        let other = w.runner("r2", 8);
        let a = w.next_work(&r);
        let report = w.ok_report(&a.work, Money::ZERO);
        let reply = w.report(&other, a.attempt, report);
        assert_eq!(refusal(&reply), RefusalCode::WrongRunner);
        assert!(w.state.attempt(&a.attempt).unwrap().is_live());
        // The wrong runner's heartbeat does not renew it, and is told to drop it.
        let renewed_until = w.state.attempt(&a.attempt).unwrap().lease_expires();
        w.pass(Span::from_secs(10));
        let beat = w.heartbeat(&other, &[a.attempt], &[]);
        assert_eq!(beat, Reply::Cancellations(vec![a.attempt]));
        assert_eq!(
            w.state.attempt(&a.attempt).unwrap().lease_expires(),
            renewed_until
        );
    }

    #[test]
    fn r01_a_heartbeat_that_only_renews_its_lease_cannot_hold_a_step_for_ever() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "hung");
        let a = w.next_work(&r);
        let mut ended = false;
        for _ in 0..100 {
            w.pass(Span::from_secs(15));
            w.heartbeat(&r, &[a.attempt], &[]);
            w.send(Command::Tick);
            if !w.state.attempt(&a.attempt).unwrap().is_live() {
                ended = true;
                break;
            }
        }
        assert!(ended, "ten minutes without progress end the attempt");
        let attempt = w.state.attempt(&a.attempt).unwrap();
        assert_eq!(
            attempt.outcome(),
            Some(&Outcome::Environment(EnvDetail::TimeoutInfra))
        );
        assert!(attempt.cancel, "the runner is asked to stop it");
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        let told = w.heartbeat(&r, &[a.attempt], &[]);
        assert_eq!(told, Reply::Cancellations(vec![a.attempt]));
    }

    #[test]
    fn l30_markers_that_never_change_are_not_progress_and_ones_that_change_are() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "chatty");
        let a = w.next_work(&r);
        // Progress every heartbeat for 40 minutes: it is not stuck.
        for n in 0..160_u64 {
            w.pass(Span::from_secs(15));
            let markers = Markers {
                log_bytes: n * 10,
                workspace_changed: None,
                ..Markers::default()
            };
            w.heartbeat(&r, &[a.attempt], &[(a.attempt, markers)]);
            w.send(Command::Tick);
        }
        assert!(w.state.attempt(&a.attempt).unwrap().is_live());
        // The same markers over and over: stuck after the no-progress timeout.
        let same = Markers {
            log_bytes: 1_590,
            workspace_changed: None,
            ..Markers::default()
        };
        for _ in 0..60 {
            w.pass(Span::from_secs(15));
            w.heartbeat(&r, &[a.attempt], &[(a.attempt, same)]);
            w.send(Command::Tick);
        }
        let attempt = w.state.attempt(&a.attempt).unwrap();
        assert_eq!(
            attempt.outcome(),
            Some(&Outcome::Environment(EnvDetail::TimeoutInfra))
        );
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
    }

    #[test]
    fn an_agent_that_makes_progress_to_the_hard_timeout_ends_as_a_work_failure() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "endless");
        let a = w.next_work(&r);
        for n in 0..300_u64 {
            w.pass(Span::from_secs(15));
            let markers = Markers {
                log_bytes: n,
                workspace_changed: None,
                ..Markers::default()
            };
            w.heartbeat(&r, &[a.attempt], &[(a.attempt, markers)]);
            w.send(Command::Tick);
            if !w.state.attempt(&a.attempt).unwrap().is_live() {
                break;
            }
        }
        let attempt = w.state.attempt(&a.attempt).unwrap();
        assert_eq!(
            attempt.outcome(),
            Some(&Outcome::Work(WorkDetail::NoResult))
        );
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
    }

    #[test]
    fn a_clock_that_jumps_back_does_not_shorten_a_lease_or_run_a_deadline_early() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "clock");
        let a = w.next_work(&r);
        let before = w.state.clock();
        let lease = w
            .state
            .attempt(&a.attempt)
            .unwrap()
            .lease_expires()
            .unwrap();
        w.now = w.now.minus(Span::from_hours(2));
        w.heartbeat(&r, &[a.attempt], &[]);
        assert_eq!(w.state.clock(), before, "the clock never goes back");
        assert!(
            w.state
                .attempt(&a.attempt)
                .unwrap()
                .lease_expires()
                .unwrap()
                >= lease,
            "a heartbeat that arrives 'earlier' does not shorten the lease"
        );
        w.send(Command::Tick);
        assert!(w.state.attempt(&a.attempt).unwrap().is_live());
        // Time catching up again is the normal case.
        w.now = before.plus(Span::from_secs(20));
        w.heartbeat(&r, &[a.attempt], &[]);
        w.send(Command::Tick);
        assert!(w.state.attempt(&a.attempt).unwrap().is_live());
    }

    // ------------------------------------------------------------------- waits

    #[test]
    fn l03_a_wait_whose_deadline_is_already_past_is_applied_at_the_next_tick() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "late wait");
        w.next_work(&r);
        let past = w.now.minus(Span::from_hours(5));
        w.state.add_wait(
            WaitSubject::Ticket(t.clone()),
            "an old promise",
            past,
            OnTimeout::Park,
        );
        w.send(Command::Tick);
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        assert!(w.state.waits().is_empty());
        assert!(
            w.state.attempts().values().all(|a| !a.is_live()),
            "parking stops what ran"
        );
    }

    #[test]
    fn a_question_answered_after_its_default_was_applied_is_refused_and_changes_nothing() {
        let (mut w, p, _r) = rig();
        let asker = w.ticket(&p, "asks");
        let mut question = NewTicket::change(p.clone(), "tabs or spaces?", Vec::new());
        question.kind = NewKind::Question {
            options: vec!["spaces".into(), "tabs".into()],
            recommended: 0,
            deadline: Some(w.now.plus(Span::from_hours(1))),
            reversible: true,
            asked_by: Some(asker.clone()),
        };
        let q = w.create(question);
        w.pass(Span::from_hours(2));
        w.tick();
        let TicketKind::Question(data) = &w.state.ticket(&q).unwrap().kind else {
            panic!("not a question");
        };
        assert!(data.answer.as_ref().unwrap().by_default);
        let late = w.send(Command::AnswerQuestion {
            ticket: q.clone(),
            choice: 1,
            note: "too late".into(),
        });
        assert_eq!(refusal(&late), RefusalCode::WrongState);
        let TicketKind::Question(data) = &w.state.ticket(&q).unwrap().kind else {
            panic!("not a question");
        };
        assert_eq!(data.answer.as_ref().unwrap().choice, 0);
    }

    #[test]
    fn a_question_nobody_answers_before_a_person_does_not_leave_its_asker_blocked_for_ever() {
        let (mut w, p, _r) = rig();
        let asker = w.ticket(&p, "asks");
        let mut question = NewTicket::change(p.clone(), "which colour?", Vec::new());
        question.kind = NewKind::Question {
            options: vec!["red".into(), "blue".into()],
            recommended: 0,
            deadline: None,
            reversible: false,
            asked_by: Some(asker.clone()),
        };
        w.create(question);
        w.pass(Span::from_days(8));
        w.tick();
        assert_eq!(state_of(&w, &asker), TicketState::Parked);
        assert!(w.state.waits().is_empty());
    }

    #[test]
    fn a_question_for_a_ticket_that_is_already_over_is_refused() {
        let (mut w, p, _r) = rig();
        let asker = w.ticket(&p, "done soon");
        w.send(Command::CancelTicket {
            ticket: asker.clone(),
        });
        let mut question = NewTicket::change(p.clone(), "anyone?", Vec::new());
        question.kind = NewKind::Question {
            options: vec!["a".into(), "b".into()],
            recommended: 0,
            deadline: None,
            reversible: true,
            asked_by: Some(asker),
        };
        let reply = w.send(Command::CreateTicket(Box::new(question)));
        assert_eq!(refusal(&reply), RefusalCode::WrongState);
    }

    // --------------------------------------------------------------- dependencies

    #[test]
    fn l03_cancelling_a_ticket_parks_the_tickets_that_wait_for_it() {
        let (mut w, p, _r) = rig();
        let first = w.ticket(&p, "first");
        let mut second = NewTicket::change(p.clone(), "second", command_criterion());
        second.deps = vec![first.clone()];
        let second = w.create(second);
        w.send(Command::CancelTicket {
            ticket: first.clone(),
        });
        assert_eq!(state_of(&w, &second), TicketState::Parked);
        // It cannot be restarted while it would wait for the cancelled one.
        let reply = w.send(Command::RestartTicket {
            ticket: second,
            body: None,
            criteria: None,
        });
        assert_eq!(refusal(&reply), RefusalCode::NotReady);
        // And a new ticket cannot be made to wait for it either.
        let mut third = NewTicket::change(p.clone(), "third", command_criterion());
        third.deps = vec![first];
        let reply = w.send(Command::CreateTicket(Box::new(third)));
        assert_eq!(refusal(&reply), RefusalCode::NotReady);
    }

    #[test]
    fn a_cancelled_question_does_not_leave_its_asker_unrestartable() {
        let (mut w, p, r) = rig();
        let asker = w.ticket(&p, "asks");
        w.tick();
        let a = w.claim(&r).remove(0);
        let report = crate::sim::agent_report(
            Some(crate::output::AgentOutput::Implement(
                crate::output::ImplementOutput {
                    claim: crate::output::AgentClaim::Blocked,
                    summary: "stuck".into(),
                    plain_summary: "stuck".into(),
                    evidence: Vec::new(),
                    questions: vec![crate::output::Question {
                        text: "which one?".into(),
                        options: vec!["a".into(), "b".into()],
                        recommended: 0,
                        reversible: false,
                        effects: Vec::new(),
                    }],
                    discovered: Vec::new(),
                },
            )),
            None,
        );
        w.report(&r, a.attempt, report);
        let question = w
            .state
            .tickets()
            .values()
            .find(|t| matches!(t.kind, TicketKind::Question(_)))
            .map(|t| t.id.clone())
            .unwrap();
        w.send(Command::CancelTicket { ticket: question });
        assert_eq!(state_of(&w, &asker), TicketState::Parked);
        let reply = w.send(Command::RestartTicket {
            ticket: asker.clone(),
            body: None,
            criteria: None,
        });
        assert_eq!(reply, Reply::Done);
        w.ticks(2);
        assert_eq!(state_of(&w, &asker), TicketState::Active);
    }

    // ------------------------------------------------------------------ cancelling

    #[test]
    fn a_ticket_cancelled_in_every_step_state_holds_nothing_afterwards() {
        for stop in ["implement", "verify", "review", "merge"] {
            // Leased: handed out, not yet reported running.
            let (mut w, p, r) = rig();
            let t = w.ticket(&p, "cancel me");
            let a = w.play_until(&r, stop);
            w.send(Command::CancelTicket { ticket: t.clone() });
            assert_cancelled_clean(&mut w, &t, &r, &a);
            // Running: the runner has said so in a heartbeat.
            let (mut w, p, r) = rig();
            let t = w.ticket(&p, "cancel me running");
            let a = w.play_until(&r, stop);
            w.heartbeat(&r, &[a.attempt], &[]);
            w.send(Command::CancelTicket { ticket: t.clone() });
            assert_cancelled_clean(&mut w, &t, &r, &a);
        }
    }

    fn assert_cancelled_clean(
        w: &mut World,
        t: &TicketId,
        r: &RunnerId,
        a: &crate::command::Assignment,
    ) {
        assert_eq!(state_of(w, t), TicketState::Cancelled);
        assert!(w.state.ticket(t).unwrap().run.is_none());
        assert!(
            w.state
                .attempts()
                .values()
                .all(|x| !x.is_live() || x.ticket.as_ref() != Some(t))
        );
        assert!(w.state.runs().values().all(|run| run.state.is_terminal()));
        let told = w.heartbeat(r, &[a.attempt], &[]);
        assert_eq!(told, Reply::Cancellations(vec![a.attempt]));
        // The late report of an agent is refused, but what it says was spent is taken, once.
        let late = w.report(r, a.attempt, crashed(Money::ZERO));
        let agent = w.state.attempt(&a.attempt).unwrap().account.is_some();
        let why = if agent {
            let Reply::Late(why) = &late else {
                panic!("an agent's late report is taken for its spend, got {late:?}");
            };
            why.code
        } else {
            refusal(&late)
        };
        assert_eq!(why, RefusalCode::AttemptFinished);
        let again = w.report(r, a.attempt, crashed(Money::ZERO));
        assert_eq!(refusal(&again), RefusalCode::AttemptFinished);
        w.ticks(4);
        w.pass(Span::from_hours(1));
        w.ticks(2);
        assert!(w.state.ticket(t).unwrap().work_failures() == 0);
    }

    #[test]
    fn a_ticket_cancelled_before_it_started_and_one_waiting_in_a_pending_state_are_clean() {
        let (mut w, p, _r) = rig();
        let t = w.ticket(&p, "never started");
        w.send(Command::CancelTicket { ticket: t.clone() });
        w.ticks(3);
        assert_eq!(state_of(&w, &t), TicketState::Cancelled);
        assert!(w.state.runs().is_empty());
        // A cancelled ticket cannot be cancelled again, answered or restarted.
        let again = w.send(Command::CancelTicket { ticket: t.clone() });
        assert_eq!(refusal(&again), RefusalCode::WrongState);
        let restart = w.send(Command::RestartTicket {
            ticket: t,
            body: None,
            criteria: None,
        });
        assert_eq!(refusal(&restart), RefusalCode::WrongState);
    }

    #[test]
    fn a_ticket_cancelled_while_its_approval_waits_ends_the_wait() {
        let policy = Policy {
            merge: MergeMode::Approval,
            ..Policy::default()
        };
        let mut w = World::with_policy(policy);
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 8);
        let t = w.ticket(&p, "needs approval");
        let mut waiting = false;
        for _ in 0..80 {
            w.pass(Span::from_secs(30));
            w.send(Command::Tick);
            for a in w.claim(&r) {
                let report = w.ok_report(&a.work, Money::ZERO);
                w.report(&r, a.attempt, report);
            }
            if w.state.steps().values().any(|s| {
                matches!(s.spec, StepSpec::Approval { .. }) && s.state == StepState::Running
            }) {
                waiting = true;
                break;
            }
        }
        assert!(waiting, "the change reached its approval");
        assert!(!w.state.waits().is_empty());
        w.send(Command::CancelTicket { ticket: t.clone() });
        assert!(
            w.state.waits().is_empty(),
            "nothing waits for a cancelled ticket"
        );
        assert_eq!(state_of(&w, &t), TicketState::Cancelled);
    }

    // ------------------------------------------------------------- merge and effects

    /// A world in which a change's merge effect has been queued and not answered.
    fn merge_in_flight() -> (World, ProjectId, RunnerId, TicketId, crate::types::EffectId) {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "merging");
        let a = w.play_until(&r, "merge");
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, report);
        let effect = w
            .state
            .effects()
            .values()
            .find(|e| {
                matches!(e.kind, EffectKind::ForgeMerge(_)) && e.state == EffectState::Pending
            })
            .map(|e| e.id)
            .unwrap();
        (w, p, r, t, effect)
    }

    /// A worker is not trusted to have run every check: the permit asks for each one itself.
    #[test]
    fn inv6_a_candidate_with_a_merge_check_missing_is_never_offered_to_the_forge() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "a check left out");
        let a = w.play_until(&r, "merge");
        let mut report = w.ok_report(&a.work, Money::ZERO);
        let Report::MergeCandidate(MergeReport::Candidate { facts, .. }) = &mut report else {
            panic!("a candidate");
        };
        facts.gates.clear();
        w.report(&r, a.attempt, report);
        let offered = w
            .state
            .effects()
            .values()
            .any(|e| matches!(e.kind, EffectKind::ForgeMerge(_)));
        assert!(!offered);
    }

    #[test]
    fn r16_a_moved_base_spends_no_round_for_a_change_that_is_being_held() {
        let (mut w, p, _r, _t, effect) = merge_in_flight();
        let repair = w.ticket(&p, "repair the base");
        w.state.project_mut(&p).unwrap().base_broken = Some(repair);
        w.send(Command::EffectDone {
            effect,
            result: EffectResult::BaseMoved,
        });
        assert_eq!(w.state.project(&p).unwrap().merge_rounds, 0);
    }

    #[test]
    fn a_merge_result_that_arrives_twice_is_applied_once() {
        let (mut w, p, _r, t, effect) = merge_in_flight();
        let done = w.send(Command::EffectDone {
            effect,
            result: EffectResult::Merged,
        });
        assert_eq!(done, Reply::Done);
        assert_eq!(state_of(&w, &t), TicketState::Done);
        let main = w.state.project(&p).unwrap().main.clone();
        let again = w.send(Command::EffectDone {
            effect,
            result: EffectResult::Merged,
        });
        assert_eq!(refusal(&again), RefusalCode::WrongState);
        // Even a contradicting second answer changes nothing.
        let other = w.send(Command::EffectDone {
            effect,
            result: EffectResult::BaseMoved,
        });
        assert_eq!(refusal(&other), RefusalCode::WrongState);
        assert_eq!(w.state.project(&p).unwrap().main, main);
    }

    #[test]
    fn an_effect_result_for_an_effect_nobody_queued_is_refused() {
        let (mut w, ..) = rig();
        let reply = w.send(Command::EffectDone {
            effect: crate::types::EffectId::new(999),
            result: EffectResult::Done,
        });
        assert_eq!(refusal(&reply), RefusalCode::UnknownEffect);
    }

    #[test]
    fn a_ticket_cancelled_while_its_merge_is_in_flight_still_sees_main_move_truthfully() {
        let (mut w, p, _r, t, effect) = merge_in_flight();
        w.send(Command::CancelTicket { ticket: t.clone() });
        let EffectKind::ForgeMerge(request) = &w.state.effect(&effect).unwrap().kind else {
            panic!("not a merge");
        };
        let candidate = request.candidate().clone();
        w.send(Command::EffectDone {
            effect,
            result: EffectResult::Merged,
        });
        // The forge did merge it, so main is where the forge says; the ticket stays cancelled.
        assert_eq!(w.state.project(&p).unwrap().main, Some(candidate));
        assert_eq!(state_of(&w, &t), TicketState::Cancelled);
        w.ticks(5);
    }

    #[test]
    fn a_failed_merge_result_for_a_ticket_that_is_gone_changes_only_the_effect() {
        let (mut w, _p, _r, t, effect) = merge_in_flight();
        w.send(Command::CancelTicket { ticket: t.clone() });
        let reply = w.send(Command::EffectDone {
            effect,
            result: EffectResult::Failed("the forge is down".into()),
        });
        assert_eq!(reply, Reply::Done);
        assert_eq!(state_of(&w, &t), TicketState::Cancelled);
        w.ticks(3);
    }

    // ---------------------------------------------------------------- diagnosis

    fn split_part(title: &str, after: Vec<usize>) -> DraftRequest {
        DraftRequest {
            title: title.into(),
            plain_summary: format!("{title} in plain words"),
            body: format!("{title}, as one piece"),
            criteria: command_criterion(),
            profile: Profile::Standard,
            after,
        }
    }

    /// Drives a ticket into its diagnosis (three crashes) and answers it with `answer`.
    fn diagnosed_with(w: &mut World, r: &RunnerId, answer: DiagnoseOutput, rounds: u32) {
        let mut given = Some(answer);
        w.drive(r, rounds, |_, a| match kind_of(a) {
            "implement" => Some(crashed(Money::ZERO)),
            "diagnose" => given.take().map(diagnose_report),
            _ => None,
        });
    }

    #[test]
    fn a_split_whose_child_is_cancelled_parks_the_parent_and_the_children_waiting_on_it() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "too big");
        // Stop playing as soon as the children exist.
        let split = DiagnoseOutput::Split {
            why: "two pieces".into(),
            children: vec![
                split_part("one piece", vec![]),
                split_part("other piece", vec![0]),
            ],
        };
        let mut given = Some(split);
        for _ in 0..60 {
            w.drive(&r, 1, |_, a| match kind_of(a) {
                "implement" if a.ticket.as_ref() == Some(&t) => Some(crashed(Money::ZERO)),
                "diagnose" => given.take().map(diagnose_report),
                _ => Some(crashed(Money::ZERO)),
            });
            if !w.state.ticket(&t).unwrap().children.is_empty() {
                break;
            }
        }
        let children = w.state.ticket(&t).unwrap().children.clone();
        assert_eq!(children.len(), 2);
        w.send(Command::CancelTicket {
            ticket: children[0].clone(),
        });
        w.ticks(2);
        assert_eq!(state_of(&w, &t), TicketState::Parked, "the parent");
        assert_eq!(
            state_of(&w, &children[1]),
            TicketState::Parked,
            "its sibling"
        );
        assert!(
            w.state
                .waits()
                .iter()
                .all(|(_, wait)| wait.subject() != &WaitSubject::Ticket(t.clone()))
        );
    }

    #[test]
    fn a_split_with_a_child_that_duplicates_the_parent_is_an_invalid_diagnosis() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "same title");
        let split = DiagnoseOutput::Split {
            why: "pieces".into(),
            children: vec![
                split_part("same title", vec![]),
                split_part("another", vec![0]),
            ],
        };
        diagnosed_with(&mut w, &r, split, 12);
        let ticket = w.state.ticket(&t).unwrap();
        assert!(
            !ticket.children.contains(&t) && !ticket.deps.contains(&t),
            "a ticket never waits for itself"
        );
    }

    #[test]
    fn cost_crossing_the_ceiling_in_the_middle_of_a_diagnosis_parks_the_ticket() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "expensive");
        let over = w
            .state
            .policy()
            .ceiling(Profile::Large)
            .plus(Money::from_units(1));
        let rewrite = DiagnoseOutput::Rewrite {
            why: "unclear".into(),
            body: "clearer".into(),
            criteria: command_criterion(),
            effort: None,
        };
        let mut given = Some(rewrite);
        w.drive(&r, 40, |_, a| match kind_of(a) {
            "implement" => Some(crashed(Money::ZERO)),
            "diagnose" => given.take().map(|d| {
                let mut report = diagnose_report(d);
                if let Report::Agent(agent) = &mut report {
                    agent.cost = over;
                }
                report
            }),
            _ => None,
        });
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Parked);
        assert!(w.state.attempts().values().all(|a| !a.is_live()));
        assert!(w.state.runs().values().all(|run| run.state.is_terminal()));
    }

    // ------------------------------------------------------------------ base broken

    #[test]
    fn l03_a_broken_base_whose_repair_is_cancelled_never_holds_the_project_for_ever() {
        let (mut w, p, r) = rig();
        let mut seen_fixes: BTreeSet<TicketId> = BTreeSet::new();
        for cycle in 0..4 {
            w.ticket(&p, &format!("victim {cycle}"));
            let mut fix = None;
            for _ in 0..80 {
                let known: Option<TicketId> = w.state.project(&p).unwrap().base_broken.clone();
                if known.is_some() {
                    fix = known;
                    break;
                }
                w.drive(&r, 1, |_, a| match &a.work {
                    Work::Verify(v) => Some(Report::Verify(failing_facts(
                        &v.input,
                        "tests",
                        &["suite::base"],
                        false,
                        false,
                    ))),
                    Work::Agent(_)
                    | Work::Command(_)
                    | Work::MergeCandidate(_)
                    | Work::Probe(_) => None,
                });
            }
            let fix = fix.expect("the base was marked broken");
            assert!(
                seen_fixes.insert(fix.clone()),
                "a new repair ticket each time: {fix}"
            );
            assert!(!w.state.ticket(&fix).unwrap().state.is_closed());
            w.send(Command::CancelTicket { ticket: fix });
            w.ticks(2);
            assert!(
                w.state.project(&p).unwrap().base_broken.is_none(),
                "a cancelled repair no longer holds the project"
            );
        }
    }

    #[test]
    fn a_stale_base_broken_mark_that_names_a_closed_ticket_is_cleared_by_the_next_tick() {
        let (mut w, p, _r) = rig();
        let t = w.ticket(&p, "repair");
        w.send(Command::CancelTicket { ticket: t.clone() });
        w.state.project_mut(&p).unwrap().base_broken = Some(t);
        w.send(Command::Tick);
        assert!(w.state.project(&p).unwrap().base_broken.is_none());
    }

    // ---------------------------------------------------------------------- budget

    #[test]
    fn usage_readings_that_go_backwards_never_shorten_a_hold_in_force_or_panic() {
        let (mut w, p, _r) = rig();
        w.ticket(&p, "budget");
        let two_hours = w.now.plus(Span::from_hours(2));
        w.usage("scripted", 95, two_hours);
        let account = crate::types::AccountId::scripted();
        let held = w.state.account(&account).unwrap().usage.hold_until;
        assert_eq!(held, Some(two_hours));
        // The meter now says 10% with a later reset: the hold already in force stays.
        w.usage("scripted", 10, w.now.plus(Span::from_hours(5)));
        assert_eq!(w.state.account(&account).unwrap().usage.hold_until, held);
        // A reading whose reset is already in the past holds nothing new.
        w.usage("scripted", 100, w.now.minus(Span::from_hours(1)));
        w.pass(Span::from_hours(3));
        w.tick();
        assert!(
            w.state
                .account(&account)
                .unwrap()
                .usage
                .hold_until
                .is_none()
        );
    }

    // ------------------------------------------------------------ unbuildable steps

    const NEEDS_GATES: &str = r#"
schema = 1
key = "SITE"

[[pipeline]]
id = "lint"
  [[pipeline.step]]
  id = "check"
  executor = "gates"
  stage = "fast"
"#;

    #[test]
    fn l03_a_step_that_cannot_be_given_to_a_runner_fails_with_an_incident_and_blocks_nothing() {
        let (mut w, p, r) = rig();
        let mut manifest = gated_manifest("APP");
        manifest.pipelines = Manifest::parse(NEEDS_GATES).unwrap().pipelines;
        w.send(Command::SetManifest {
            project: p.clone(),
            manifest: Box::new(manifest),
        });
        let started = w.send(Command::StartRun {
            project: p.clone(),
            pipeline: PipelineRef::parse("lint").unwrap(),
        });
        let Reply::RunStarted(run) = started else {
            panic!("no run: {started:?}");
        };
        let t = w.ticket(&p, "real work behind it");
        w.tick();
        let list = w.claim(&r);
        assert!(
            list.iter().any(|a| a.ticket.as_ref() == Some(&t)),
            "the unbuildable step does not head the queue for ever"
        );
        assert_eq!(w.state.run(&run).unwrap().state, RunState::Failed);
        assert!(
            w.state
                .incidents()
                .values()
                .any(|i| i.fingerprint.starts_with("unbuildable:"))
        );
    }

    // -------------------------------------------------------------------- pipelines

    const SLOW_THEN_ASK: &str = r#"
schema = 1
key = "SITE"

[[pipeline]]
id = "release"
  [[pipeline.step]]
  id = "make"
  executor = "command"
  run = "make"
  timeout_minutes = 300
  [[pipeline.step]]
  id = "sign"
  executor = "approval"
  needs = ["make"]
  deadline_hours = 1
"#;

    #[test]
    fn an_approvals_deadline_counts_from_when_it_is_asked_not_from_when_the_run_began() {
        let (mut w, p, r) = rig();
        let mut manifest = gated_manifest("APP");
        manifest.pipelines = Manifest::parse(SLOW_THEN_ASK).unwrap().pipelines;
        w.send(Command::SetManifest {
            project: p.clone(),
            manifest: Box::new(manifest),
        });
        w.send(Command::StartRun {
            project: p,
            pipeline: PipelineRef::parse("release").unwrap(),
        });
        w.tick();
        let a = w.claim(&r).remove(0);
        // The command runs for two hours, with output all the time.
        for n in 0..240_u64 {
            w.pass(Span::from_secs(30));
            let markers = Markers {
                log_bytes: n,
                workspace_changed: None,
                ..Markers::default()
            };
            w.heartbeat(&r, &[a.attempt], &[(a.attempt, markers)]);
            w.send(Command::Tick);
        }
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, report);
        w.ticks(2);
        let approval = w
            .state
            .steps()
            .values()
            .find(|s| matches!(s.spec, StepSpec::Approval { .. }))
            .unwrap();
        assert_eq!(
            approval.state,
            StepState::Running,
            "still waiting for a person"
        );
        let wait = w
            .state
            .wait_for(&WaitSubject::Approval(approval.id))
            .expect("it waits");
        assert!(wait.deadline() > w.now, "its hour has not already run out");
    }

    #[test]
    fn a_rejected_approval_skips_the_steps_behind_it_and_ends_the_run() {
        let (mut w, p, _r) = rig();
        let manifest_text = r#"
schema = 1
key = "SITE"

[[pipeline]]
id = "ask"
  [[pipeline.step]]
  id = "sign"
  executor = "approval"
  [[pipeline.step]]
  id = "after"
  executor = "command"
  needs = ["sign"]
  run = "true"
"#;
        let mut manifest = gated_manifest("APP");
        manifest.pipelines = Manifest::parse(manifest_text).unwrap().pipelines;
        w.send(Command::SetManifest {
            project: p.clone(),
            manifest: Box::new(manifest),
        });
        let Reply::RunStarted(run) = w.send(Command::StartRun {
            project: p,
            pipeline: PipelineRef::parse("ask").unwrap(),
        }) else {
            panic!("no run");
        };
        w.tick();
        let sign = w.state.run(&run).unwrap().steps[0];
        w.send(Command::Approve {
            step: sign,
            approved: false,
        });
        assert_eq!(w.state.run(&run).unwrap().state, RunState::Failed);
        let after = w.state.run(&run).unwrap().steps[1];
        assert_eq!(w.state.step(&after).unwrap().state, StepState::Skipped);
    }

    // ----------------------------------------------------------------------- policy

    #[test]
    fn a_policy_with_a_zero_or_endless_timeout_is_refused() {
        let (mut w, ..) = rig();
        type Break = Box<dyn Fn(&mut Policy)>;
        let bad: Vec<Break> = vec![
            Box::new(|p| p.timeouts.incident_wait = Span::ZERO),
            Box::new(|p| p.timeouts.question_wait = Span::from_days(5_000)),
            Box::new(|p| p.timeouts.no_progress_agent = Span::ZERO),
            Box::new(|p| p.timeouts.approval_wait = Span::from_hours(-1)),
            Box::new(|p| p.profiles.standard.timeout = Span::ZERO),
            Box::new(|p| p.weights.agent = 0),
            Box::new(|p| p.budget.ticket_cost_ceiling.small = Money::ZERO),
            Box::new(|p| p.unhealthy_checks = 0),
        ];
        for change in bad {
            let mut policy = Policy::default();
            change(&mut policy);
            let reply = w.send(Command::SetPolicy(Box::new(policy)));
            assert_eq!(refusal(&reply), RefusalCode::InvalidPolicy);
        }
        assert_eq!(w.send(Command::SetPolicy(Box::default())), Reply::Done);
    }

    #[test]
    fn a_manifest_deadline_that_no_wait_could_reach_is_refused_where_it_is_written() {
        let text = r#"
schema = 1
key = "SITE"

[[pipeline]]
id = "ask"
  [[pipeline.step]]
  id = "sign"
  executor = "approval"
  deadline_hours = 100000000
"#;
        let problems = Manifest::parse(text).unwrap_err();
        assert!(problems.iter().any(|p| p.path.contains("deadline_hours")));
    }

    // ----------------------------------------------------------------------- import

    #[test]
    fn a_backlog_import_that_fails_part_way_leaves_nothing_behind() {
        let mut w = World::new();
        let k = w.project("factory", "FAC", true);
        let good = NewTicket::change(k.clone(), "first item", command_criterion());
        let mut bad = NewTicket::change(k.clone(), "second item", command_criterion());
        bad.deps = vec![TicketId::new(
            crate::types::ProjectKey::parse("FAC").unwrap(),
            99,
        )];
        let reply = w.send(Command::ImportBacklog {
            project: k,
            tickets: vec![good, bad],
        });
        assert_eq!(refusal(&reply), RefusalCode::UnknownTicket);
        assert!(w.state.tickets().is_empty(), "all or nothing");
    }

    // ------------------------------------------------------------------ quarantine

    #[test]
    fn a_quarantined_test_is_excused_unless_the_change_touched_it() {
        use crate::sim::{facts_with, failing_gate, test_name};
        let mut facts = facts_with(
            vec![failing_gate(
                "tests",
                &["a::flaky"],
                Some(true),
                Some(false),
            )],
            &[],
        );
        facts.excuse(&[test_name("a::flaky")]);
        assert!(
            facts.gates[0].first.pass,
            "only the quarantined test failed"
        );
        // The change's own test is never excused, quarantined or not.
        let mut own = facts_with(
            vec![failing_gate(
                "tests",
                &["a::flaky"],
                Some(true),
                Some(false),
            )],
            &["a::flaky"],
        );
        own.excuse(&[test_name("a::flaky")]);
        assert!(!own.gates[0].first.pass);
        // A second failing test that is not quarantined keeps the gate red.
        let mut mixed = facts_with(
            vec![failing_gate(
                "tests",
                &["a::flaky", "b::real"],
                Some(true),
                Some(false),
            )],
            &[],
        );
        mixed.excuse(&[test_name("a::flaky")]);
        assert!(!mixed.gates[0].first.pass);
    }

    #[test]
    fn a_test_quarantined_in_one_project_is_not_excused_in_another() {
        use crate::sim::test_name;
        let (mut w, p, r) = rig();
        let other = w.project("elsewhere", "ELSE", false);
        w.state
            .flake_entry(&other, &test_name("suite::flaky"))
            .quarantined = true;
        let t = w.ticket(&p, "its own failure");
        let mut failed_once = false;
        w.drive(&r, 100, |_, a| match &a.work {
            Work::Verify(v) if !failed_once => {
                failed_once = true;
                Some(Report::Verify(failing_facts(
                    &v.input,
                    "tests",
                    &["suite::flaky"],
                    false,
                    true,
                )))
            }
            Work::Agent(_)
            | Work::Command(_)
            | Work::Verify(_)
            | Work::MergeCandidate(_)
            | Work::Probe(_) => None,
        });
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
    }

    #[test]
    fn a_change_whose_only_failure_is_a_quarantined_test_goes_on_to_merge() {
        use crate::sim::test_name;
        let (mut w, p, r) = rig();
        w.state
            .flake_entry(&p, &test_name("suite::flaky"))
            .quarantined = true;
        let t = w.ticket(&p, "behind a flake");
        let mut failed_once = false;
        w.drive(&r, 100, |_, a| match &a.work {
            Work::Verify(v) if !failed_once => {
                failed_once = true;
                Some(Report::Verify(failing_facts(
                    &v.input,
                    "tests",
                    &["suite::flaky"],
                    true,
                    false,
                )))
            }
            Work::Agent(_)
            | Work::Command(_)
            | Work::Verify(_)
            | Work::MergeCandidate(_)
            | Work::Probe(_) => None,
        });
        assert!(failed_once);
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
    }

    // ------------------------------------------------------------ spend and connections

    fn spent(cost: i64, cost_known: bool) -> Markers {
        Markers {
            tokens_in: 100,
            tokens_out: 50,
            cost: Money::from_units(cost),
            cost_known,
            ..Markers::default()
        }
    }

    fn charged(w: &World, t: &TicketId) -> (Money, u32) {
        let ticket = w.state.ticket(t).unwrap();
        (ticket.cost, ticket.cost_unknown)
    }

    #[test]
    fn l27_an_attempt_without_a_report_is_charged_what_was_seen_and_a_late_one_counts_once() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "spend that stays");
        let a = w.play_until(&r, "implement");
        w.heartbeat(&r, &[a.attempt], &[(a.attempt, spent(2, false))]);
        // A runner that reports less later does not lower what was seen.
        w.heartbeat(&r, &[a.attempt], &[(a.attempt, spent(1, false))]);
        w.send(Command::CancelTicket { ticket: t.clone() });
        assert_eq!(charged(&w, &t), (Money::from_units(2), 1));
        let row = w.state.spend().last().unwrap().clone();
        assert_eq!(
            (row.cost, row.tokens_in, row.cost_known),
            (Money::from_units(2), 100, false)
        );

        let late = w.report(&r, a.attempt, crashed(Money::from_units(3)));
        assert!(matches!(late, Reply::Late(_)), "{late:?}");
        assert_eq!(charged(&w, &t), (Money::from_units(3), 0));
        let rows: Vec<_> = w
            .state
            .spend()
            .iter()
            .filter(|s| s.attempt == a.attempt)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].cost, rows[0].cost_known),
            (Money::from_units(3), true)
        );
        assert_eq!(state_of(&w, &t), TicketState::Cancelled);

        let again = w.report(&r, a.attempt, crashed(Money::from_units(9)));
        assert_eq!(refusal(&again), RefusalCode::AttemptFinished);
        assert_eq!(charged(&w, &t), (Money::from_units(3), 0));
    }

    #[test]
    fn l27_the_ceiling_parks_a_ticket_at_a_heartbeat() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "too dear");
        let a = w.play_until(&r, "implement");
        let ceiling = w.state.policy().ceiling(Profile::Standard);
        let Work::Agent(work) = &a.work else {
            panic!("an agent step");
        };
        assert_eq!(work.cost_cap, ceiling);
        let under = w.heartbeat(&r, &[a.attempt], &[(a.attempt, spent(1, false))]);
        assert_eq!(under, Reply::Cancellations(vec![]));
        let mut over = spent(0, false);
        over.cost = ceiling;
        let told = w.heartbeat(&r, &[a.attempt], &[(a.attempt, over)]);
        assert_eq!(told, Reply::Cancellations(vec![a.attempt]));
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        assert_eq!(charged(&w, &t), (ceiling, 1));
        let tried = &w.state.ticket(&t).unwrap().park.as_ref().unwrap().tried;
        assert!(
            tried.iter().any(|l| l.starts_with("spent at least")),
            "{tried:?}"
        );
    }

    #[test]
    fn l27_an_attempt_may_spend_what_is_left_of_the_ceiling() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "second try");
        let a = w.play_until(&r, "implement");
        w.report(&r, a.attempt, crashed(Money::from_units(4)));
        let next = w.next_work(&r);
        let Work::Agent(work) = &next.work else {
            panic!("an agent step");
        };
        let ceiling = w.state.policy().ceiling(Profile::Standard);
        assert_eq!(work.cost_cap, ceiling.minus(Money::from_units(4)));
        assert_eq!(charged(&w, &t), (Money::from_units(4), 0));
    }

    #[test]
    fn l27_late_spend_past_the_ceiling_parks_the_ticket_at_once() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "dear and late");
        let a = w.play_until(&r, "implement");
        w.report(&r, a.attempt, Report::Infra(EnvDetail::RunnerLost));
        assert_eq!(state_of(&w, &t), TicketState::Active);
        let ceiling = w.state.policy().ceiling(Profile::Standard);
        let late = w.report(&r, a.attempt, crashed(ceiling));
        assert!(matches!(late, Reply::Late(_)), "{late:?}");
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        assert_eq!(charged(&w, &t), (ceiling, 0));
    }

    #[test]
    fn l27_spend_reported_late_from_before_a_restart_does_not_use_up_the_new_budget() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "restarted and then billed");
        let a = w.play_until(&r, "implement");
        let ceiling = w.state.policy().ceiling(Profile::Standard);
        let mut over = spent(0, false);
        over.cost = ceiling;
        w.heartbeat(&r, &[a.attempt], &[(a.attempt, over)]);
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        w.send(Command::RestartTicket {
            ticket: t.clone(),
            body: None,
            criteria: None,
        });
        let late = w.report(&r, a.attempt, crashed(ceiling.plus(ceiling)));
        assert!(matches!(late, Reply::Late(_)), "{late:?}");
        assert_ne!(state_of(&w, &t), TicketState::Parked);
        // The money was spent all the same.
        assert_eq!(charged(&w, &t).0, ceiling.plus(ceiling));
        let next = w.next_work(&r);
        let Work::Agent(work) = &next.work else {
            panic!("an agent step");
        };
        assert_eq!(work.cost_cap, ceiling);
    }

    #[test]
    fn a_refused_connection_is_held_with_one_incident_until_a_probe_passes() {
        let (mut w, _p, _r) = rig();
        let forge = || ProbeSubject::Forge(ForgeId::parse("local").unwrap());
        w.probe(forge(), ProbeOutcome::Rejected);
        w.probe(forge(), ProbeOutcome::Rejected);
        assert!(w.state.is_refused(&forge()));
        assert_eq!(w.state.incidents().len(), 1);
        let mut accounts = w.state.accounts().keys();
        assert!(accounts.all(|id| !w.state.is_refused(&ProbeSubject::Account(id.clone()))));
        // The wait is renewed, not dropped, while no probe passes.
        w.pass(Span::from_days(2));
        w.ticks(2);
        assert!(w.state.is_refused(&forge()));
        w.probe(forge(), ProbeOutcome::Passed);
        assert!(!w.state.is_refused(&forge()));
    }

    #[test]
    fn l27_a_report_that_could_not_say_its_cost_keeps_what_was_seen_where_it_is_more() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "died early");
        let a = w.play_until(&r, "implement");
        w.heartbeat(&r, &[a.attempt], &[(a.attempt, spent(2, false))]);
        let Report::Agent(mut report) = crashed(Money::from_units(1)) else {
            panic!("an agent report");
        };
        report.cost_known = false;
        w.report(&r, a.attempt, Report::Agent(report));
        assert_eq!(charged(&w, &t), (Money::from_units(2), 1));
    }

    /// An agent's report for a step the computer ended, or that ended any other way.
    fn ended(end: AgentEnd, cost: Money, usage: Vec<AccountReading>) -> Report {
        let Report::Agent(mut report) = crashed(cost) else {
            unreachable!("a crash is an agent's report");
        };
        report.end = end;
        report.usage = usage;
        Report::Agent(report)
    }

    fn reading(percent: u32, resets: Time) -> AccountReading {
        let windows = vec![UsageWindow {
            name: "5h".to_string(),
            percent,
            resets,
        }];
        AccountReading {
            account: AccountId::scripted(),
            reading: Reading::Windows(windows),
        }
    }

    #[test]
    fn l27_an_agent_the_computer_keeps_ending_reaches_the_ceiling_of_its_ticket() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "killed again and again");
        let cut = AgentEnd::CutOff(EnvDetail::EngineError);
        for n in 1..=4 {
            let a = w.play_until(&r, "implement");
            assert_eq!(state_of(&w, &t), TicketState::Active, "before attempt {n}");
            let report = ended(cut, Money::from_units(3), Vec::new());
            assert_eq!(w.report(&r, a.attempt, report.clone()), Reply::Done);
            assert_eq!(
                refusal(&w.report(&r, a.attempt, report)),
                RefusalCode::AttemptFinished
            );
            assert_eq!(
                w.state.attempt(&a.attempt).unwrap().outcome(),
                Some(&Outcome::Environment(EnvDetail::EngineError))
            );
            assert_eq!(charged(&w, &t), (Money::from_units(3 * n), 0));
        }
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        let rows: Vec<_> = w.state.spend().iter().map(|row| row.cost).collect();
        assert_eq!(rows, vec![Money::from_units(3); 4]);
    }

    #[test]
    fn l27_the_readings_and_the_limit_of_a_late_report_hold_the_account() {
        for end in [AgentEnd::Crashed, AgentEnd::UsageLimited { resets: None }] {
            let (mut w, p, r) = rig();
            w.ticket(&p, "late");
            let a = w.play_until(&r, "implement");
            w.report(&r, a.attempt, Report::Infra(EnvDetail::RunnerLost));
            let resets = w.now.plus(Span::from_hours(3));
            let usage = if end == AgentEnd::Crashed {
                vec![reading(99, resets)]
            } else {
                Vec::new()
            };
            let late = w.report(&r, a.attempt, ended(end, Money::ZERO, usage));
            assert!(matches!(late, Reply::Late(_)), "{late:?}");
            let held = w.state.accounts()[&AccountId::scripted()].usage.hold_until;
            assert!(held.is_some_and(|t| t > w.now), "{end:?}: {held:?}");
        }
    }

    #[test]
    fn l27_the_reading_of_a_late_report_does_not_replace_a_newer_one() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "late and old");
        let a = w.play_until(&r, "implement");
        w.report(&r, a.attempt, Report::Infra(EnvDetail::RunnerLost));
        w.pass(Span::from_minutes(1));
        let resets = w.now.plus(Span::from_hours(3));
        w.send(Command::UsageReading(reading(10, resets)));
        let newer = w.state.accounts()[&AccountId::scripted()].usage.clone();
        let old = vec![reading(99, resets)];
        w.report(&r, a.attempt, ended(AgentEnd::Crashed, Money::ZERO, old));
        let usage = &w.state.accounts()[&AccountId::scripted()].usage;
        assert_eq!(
            (&usage.reading, usage.read_at),
            (&newer.reading, newer.read_at)
        );
        assert_eq!(usage.hold_until, Some(resets), "the old one still holds");
    }

    #[test]
    fn l27_a_late_limit_that_names_no_reset_holds_no_longer_than_a_timely_one() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "very late");
        let a = w.play_until(&r, "implement");
        w.report(&r, a.attempt, Report::Infra(EnvDetail::RunnerLost));
        w.pass(Span::from_days(1));
        let end = AgentEnd::UsageLimited { resets: None };
        let late = w.report(&r, a.attempt, ended(end, Money::ZERO, Vec::new()));
        assert!(matches!(late, Reply::Late(_)), "{late:?}");
        let account = w.state.accounts().get(&AccountId::scripted()).cloned();
        let held = account.and_then(|a| a.usage.hold_until);
        assert!(held.is_none_or(|t| t <= w.now), "{held:?}");
    }
}
