//! The built-in `task` pipeline on its own (spec 04 section 2): perform, an optional review,
//! publish. A task has no branch, no gates and no merge, and is done only with a published
//! artifact. Every command is followed by a check of all invariants (`World::send`).

#[cfg(test)]
mod tests {
    use crate::command::{
        AgentEnd, AgentReport, Command, NewKind, NewTicket, OutputFile, Reply, Report,
    };
    use crate::model::effect::EffectKind;
    use crate::model::run::{RunState, StepSpec};
    use crate::model::ticket::{TicketKind, TicketState};
    use crate::output::{
        AgentClaim, AgentOutput, DiagnoseOutput, Finding, PerformOutput, Question,
    };
    use crate::sim::event_kinds;
    use crate::sim::*;
    use crate::time::Money;
    use crate::types::{BlobHash, ProjectId, RunnerId, TicketId};

    fn world() -> (World, RunnerId, ProjectId) {
        let mut w = World::new();
        let r = w.runner("r1", 8);
        let p = w.project("app", "APP", false);
        (w, r, p)
    }

    fn reviewed_task(w: &mut World, p: &ProjectId) -> TicketId {
        let mut new = NewTicket::change(p.clone(), "look into it", Vec::new());
        new.kind = NewKind::Task {
            artifact: "notes.md".to_string(),
            review: true,
        };
        w.create(new)
    }

    fn perform(claim: AgentClaim, artifacts: &[&str], questions: Vec<Question>) -> AgentOutput {
        AgentOutput::Perform(PerformOutput {
            claim,
            summary: "s".to_string(),
            plain_summary: "s".to_string(),
            artifacts: artifacts.iter().map(|a| a.to_string()).collect(),
            questions,
            discovered: Vec::new(),
        })
    }

    fn with_files(result: AgentOutput, names: &[&str], cost: Money) -> Report {
        Report::Agent(Box::new(AgentReport {
            end: AgentEnd::Finished,
            result: Some(result),
            invalid: Vec::new(),
            head: None,
            cost,
            tokens_in: 1,
            tokens_out: 1,
            inputs_opened: Vec::new(),
            inputs_offered: Vec::new(),
            notes_cut: false,
            files: names
                .iter()
                .map(|n| OutputFile {
                    name: n.to_string(),
                    blob: BlobHash::of(n.as_bytes()),
                })
                .collect(),
            usage: Vec::new(),
            cost_known: true,
        }))
    }

    #[test]
    fn a_task_never_has_a_branch_gates_or_a_merge() {
        let (mut w, r, p) = world();
        let t = reviewed_task(&mut w, &p);
        w.run_to_quiet(&r, 40);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.merged_commit, None);
        assert!(w.state.change(&t).is_none(), "no change row");
        assert!(w.state.project(&p).unwrap().merge_queue.is_empty());
        let specs: Vec<&StepSpec> = w.state.steps().values().map(|s| &s.spec).collect();
        assert!(
            specs
                .iter()
                .all(|s| !matches!(s, StepSpec::Gates { .. } | StepSpec::Merge)),
            "{specs:?}"
        );
        assert!(w.state.effects().values().all(|e| !matches!(
            e.kind,
            EffectKind::ForgeMerge(_) | EffectKind::ForgeOpenChange { .. }
        )));
        assert!(
            w.state.verdicts().is_empty(),
            "a task has no tree for a verdict"
        );
    }

    #[test]
    fn a_task_publishes_only_the_files_the_worker_named() {
        let (mut w, r, p) = world();
        w.send(Command::MainMoved {
            project: p.clone(),
            sha: crate::types::CommitSha::parse(&"7".repeat(40)).unwrap(),
            tree: crate::types::TreeHash::parse(&"8".repeat(40)).unwrap(),
        });
        let t = w.task(&p, "look into it", "notes.md");
        let a = w.next_work(&r);
        let crate::command::Work::Agent(agent) = &a.work else {
            panic!("not an agent step");
        };
        // The worker is told what to produce and reads main, on no branch.
        assert_eq!(agent.brief.artifact.as_deref(), Some("notes.md"));
        assert!(agent.workspace.as_ref().is_some_and(|w| w.branch.is_none()));
        let report = with_files(
            perform(AgentClaim::Done, &["notes.md"], Vec::new()),
            &["notes.md", "scratch.txt"],
            Money::ZERO,
        );
        w.report(&r, a.attempt, report);
        w.tick();
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.artifacts, vec!["notes.md".to_string()]);
        let kept: Vec<&str> = w
            .state
            .artifacts()
            .values()
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(kept, vec!["notes.md"], "the scratch file was never kept");
    }

    #[test]
    fn inv5_a_task_whose_worker_publishes_another_file_than_the_ticket_named_is_a_work_failure() {
        let (mut w, r, p) = world();
        let t = w.task(&p, "look into it", "notes.md");
        // The first refusal is handed back with its reasons and is not counted; the second is.
        for round in 0..2 {
            let a = w.next_work(&r);
            let report = with_files(
                perform(AgentClaim::Done, &["other.md"], Vec::new()),
                &["other.md"],
                Money::ZERO,
            );
            w.report(&r, a.attempt, report);
            w.tick();
            let ticket = w.state.ticket(&t).unwrap();
            assert_ne!(ticket.state, TicketState::Done, "round {round}");
            assert!(ticket.artifacts.is_empty(), "round {round}");
            assert_eq!(ticket.work_failures(), round, "round {round}");
        }
        assert!(
            w.state.artifacts().values().all(|a| a.name != "other.md"),
            "the wrong file was never kept"
        );
        let step = w
            .state
            .steps()
            .values()
            .find(|s| !s.handed_back.is_empty())
            .unwrap();
        assert!(
            step.handed_back
                .iter()
                .any(|why| why.contains("asked for the file notes.md")),
            "{:?}",
            step.handed_back
        );
        // The right name is accepted.
        let a = w.next_work(&r);
        let report = with_files(
            perform(AgentClaim::Done, &["notes.md"], Vec::new()),
            &["notes.md"],
            Money::ZERO,
        );
        w.report(&r, a.attempt, report);
        w.run_to_quiet(&r, 20);
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Done);
    }

    #[test]
    fn a_task_whose_worker_keeps_failing_is_raised_diagnosed_then_parked_and_can_be_restarted() {
        let (mut w, r, p) = world();
        let t = w.task(&p, "look into it", "notes.md");
        let mut seen = Vec::new();
        for _ in 0..40 {
            if w.state.ticket(&t).unwrap().state == TicketState::Parked {
                break;
            }
            let a = w.next_work(&r);
            let report = match kind_of(&a) {
                "diagnose" => diagnose_report(DiagnoseOutput::Rewrite {
                    why: "unclear".to_string(),
                    body: "clearer".to_string(),
                    criteria: command_criterion(),
                    effort: None,
                }),
                _ => with_files(
                    perform(AgentClaim::Failed, &[], Vec::new()),
                    &[],
                    Money::ZERO,
                ),
            };
            w.report(&r, a.attempt, report);
            seen.extend(event_kinds(&mut w));
        }
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Parked);
        assert!(ticket.park.as_ref().unwrap().why.contains("failed"));
        assert!(ticket.artifacts.is_empty());
        for kind in ["ticket.profile_raised", "ticket.diagnosed", "ticket.parked"] {
            assert!(
                seen.contains(&kind.to_string()),
                "{kind} missing in {seen:?}"
            );
        }
        assert!(w.state.needs_human(&t));

        // A person restarts it, and this time the worker succeeds.
        assert_eq!(
            w.send(Command::RestartTicket {
                ticket: t.clone(),
                body: Some("try the other source".to_string()),
                criteria: None,
            }),
            Reply::Done
        );
        w.run_to_quiet(&r, 40);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.artifacts, vec!["notes.md".to_string()]);
    }

    #[test]
    fn cancelling_a_task_in_flight_stops_its_attempt_and_leaves_no_artifact_or_change_request() {
        let (mut w, r, p) = world();
        let t = w.task(&p, "look into it", "notes.md");
        let a = w.next_work(&r);
        assert_eq!(
            w.send(Command::CancelTicket { ticket: t.clone() }),
            Reply::Done
        );
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Cancelled);
        assert!(
            w.state.attempt(&a.attempt).unwrap().cancel,
            "the runner is told to stop"
        );
        let Reply::Cancellations(stop) = w.heartbeat(&r, &[a.attempt], &[]) else {
            panic!("a heartbeat answers with the attempts to stop");
        };
        assert_eq!(stop, vec![a.attempt]);
        // The report that was already on its way is refused or harmless: nothing is published.
        let late = with_files(
            perform(AgentClaim::Done, &["notes.md"], Vec::new()),
            &["notes.md"],
            Money::ZERO,
        );
        w.report(&r, a.attempt, late);
        w.ticks(5);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Cancelled);
        assert!(ticket.artifacts.is_empty());
        assert!(w.state.artifacts().is_empty());
        assert!(w.state.effects().values().all(|e| !matches!(
            e.kind,
            EffectKind::ForgeCloseChange { .. } | EffectKind::ForgeOpenChange { .. }
        )));
        assert!(
            w.state
                .runs()
                .values()
                .all(|run| run.state == RunState::Cancelled)
        );
    }

    #[test]
    fn a_task_that_costs_more_than_its_ceiling_is_parked_not_published() {
        let (mut w, r, p) = world();
        let t = w.task(&p, "look into it", "notes.md");
        let a = w.next_work(&r);
        // The standard ceiling is 10 units.
        let report = with_files(
            perform(AgentClaim::Done, &["notes.md"], Vec::new()),
            &["notes.md"],
            Money::from_units(11),
        );
        w.report(&r, a.attempt, report);
        w.ticks(3);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Parked);
        assert!(ticket.artifacts.is_empty());
    }

    #[test]
    fn a_blocked_task_asks_its_question_and_goes_on_with_the_answer() {
        let (mut w, r, p) = world();
        let t = w.task(&p, "look into it", "notes.md");
        let a = w.next_work(&r);
        let question = Question {
            text: "which source?".to_string(),
            options: vec!["a".to_string(), "b".to_string()],
            recommended: 0,
            reversible: true,
            effects: Vec::new(),
        };
        w.report(
            &r,
            a.attempt,
            with_files(
                perform(AgentClaim::Blocked, &[], vec![question]),
                &[],
                Money::ZERO,
            ),
        );
        let asked = w
            .state
            .tickets()
            .values()
            .find(|q| matches!(q.kind, TicketKind::Question(_)))
            .map(|q| q.id.clone())
            .unwrap();
        assert!(
            w.state.is_blocked(w.state.ticket(&t).unwrap()),
            "the task waits"
        );
        assert_eq!(
            w.state.ticket(&t).unwrap().work_failures(),
            0,
            "asking is not failing"
        );
        w.send(Command::AnswerQuestion {
            ticket: asked,
            choice: 1,
            note: String::new(),
        });
        w.run_to_quiet(&r, 40);
        assert_eq!(w.state.ticket(&t).unwrap().state, TicketState::Done);
    }

    #[test]
    fn a_reviewer_that_leaves_only_notes_lets_a_reviewed_task_through() {
        let (mut w, r, p) = world();
        let t = reviewed_task(&mut w, &p);
        let a = w.play_until(&r, "review");
        let note = Finding {
            blocking: false,
            ..finding("could mention the date", "notes.md")
        };
        w.report(&r, a.attempt, review_report(vec![note]));
        w.tick();
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.artifacts, vec!["notes.md".to_string()]);
    }

    #[test]
    fn a_reviewed_task_that_is_blocked_every_time_is_parked_and_never_published() {
        let (mut w, r, p) = world();
        let t = reviewed_task(&mut w, &p);
        for _ in 0..60 {
            if w.state.ticket(&t).unwrap().state == TicketState::Parked {
                break;
            }
            let a = w.next_work(&r);
            let report = match kind_of(&a) {
                "review" => review_report(vec![finding("wrong source", "see notes.md")]),
                "diagnose" => diagnose_report(DiagnoseOutput::Rewrite {
                    why: "unclear".to_string(),
                    body: "clearer".to_string(),
                    criteria: command_criterion(),
                    effort: None,
                }),
                _ => w.ok_report(&a.work, Money::ZERO),
            };
            w.report(&r, a.attempt, report);
        }
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Parked);
        assert!(ticket.artifacts.is_empty(), "nothing was published");
        assert!(w.state.verdicts().is_empty());
    }
}
