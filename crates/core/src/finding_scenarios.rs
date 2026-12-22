//! Findings, diagnosis, questions and evaluation cases (spec 04 sections 5, 7 and 10).

#[cfg(test)]
mod tests {
    use crate::command::{AgentEnd, Report};
    use crate::model::effect::EffectState;
    use crate::model::ticket::{TicketKind, TicketState};
    use crate::output::{
        AgentClaim, AgentOutput, Criterion, DiagnoseOutput, DraftRequest, Finding, FindingKind,
        ImplementOutput, Question,
    };
    use crate::sim::rig;
    use crate::sim::*;
    use crate::time::{Money, Span};
    use crate::types::{Profile, ProjectId, RunnerId, TicketId};

    fn state_of(w: &World, t: &TicketId) -> TicketState {
        w.state.ticket(t).unwrap().state
    }

    fn proved(claim: &str, class: Option<&str>) -> Finding {
        Finding {
            class: class.map(str::to_string),
            ..finding(claim, "the failing run shows it")
        }
    }

    fn check_tickets(w: &World) -> Vec<TicketId> {
        let all = w.state.tickets().values();
        all.filter(|t| t.title.starts_with("Add a check for"))
            .map(|t| t.id.clone())
            .collect()
    }

    /// Runs one change whose first `reviews` reviews block with the findings given.
    fn reviewed(w: &mut World, p: &ProjectId, r: &RunnerId, title: &str, rounds: &[Finding]) {
        let t = w.ticket(p, title);
        let mut at = 0;
        w.drive(r, 100, |_, a| {
            if kind_of(a) == "review" && a.ticket.as_ref() == Some(&t) && at < rounds.len() {
                at += 1;
                return Some(review_report(vec![rounds[at - 1].clone()]));
            }
            None
        });
        assert_eq!(state_of(w, &t), TicketState::Done, "{title}");
    }

    #[test]
    fn l24_one_class_in_different_words_files_one_ticket_whose_test_must_fail_on_the_first_commit()
    {
        let (mut w, p, r) = rig();
        let slug = Some("lock-across-await");
        reviewed(
            &mut w,
            &p,
            &r,
            "one",
            &[proved("the guard lives over an await", slug)],
        );
        let first = w.state.finding_classes()[0].clone();
        reviewed(
            &mut w,
            &p,
            &r,
            "two",
            &[proved("a mutex is held while waiting", slug)],
        );
        assert_eq!(w.state.finding_classes().len(), 1);
        let checks = check_tickets(&w);
        assert_eq!(checks.len(), 1);
        let criteria = &w.state.ticket(&checks[0]).unwrap().criteria;
        let Some(Criterion::Test { fails_on, .. }) = criteria.first() else {
            panic!("no test criterion: {criteria:?}");
        };
        assert_eq!(fails_on.as_ref(), Some(&first.first_commit));
        let kept = w.state.effects().values().any(|e| {
            let text = format!("{:?}", e.kind);
            text.starts_with("KeepCommit") && text.contains(first.first_commit.as_str())
        });
        assert!(kept, "the first sighting's commit is kept");
        assert!(
            w.state
                .effects()
                .values()
                .all(|e| e.state != EffectState::Pending)
        );
    }

    #[test]
    fn l24_the_reviewer_is_given_the_known_classes_and_tools_send_words_not_hashes() {
        let (mut w, p, r) = rig();
        let slug = Some("lock-across-await");
        let claim = "the guard lives over an await";
        reviewed(&mut w, &p, &r, "one", &[proved(claim, slug)]);
        let t = w.ticket(&p, "two");
        let mut known = Vec::new();
        let mut decided = Vec::new();
        w.drive(&r, 60, |_, a| {
            if let crate::command::Work::Agent(agent) = &a.work
                && kind_of(a) == "review"
                && a.ticket.as_ref() == Some(&t)
            {
                known = agent.brief.known_classes.clone();
            }
            None
        });
        assert_eq!(known, vec![format!("lock-across-await: {claim}")]);
        reviewed(&mut w, &p, &r, "three", &[proved("again", slug)]);
        let last = w.ticket(&p, "four");
        w.drive(&r, 60, |_, a| {
            if let crate::command::Work::Agent(agent) = &a.work
                && kind_of(a) == "review"
                && a.ticket.as_ref() == Some(&last)
            {
                decided = agent.brief.decided_by_tools.clone();
            }
            None
        });
        assert_eq!(decided, vec![format!("lock-across-await: {claim}")]);
    }

    #[test]
    fn proof_is_a_file_with_a_line_or_a_command_with_its_output() {
        let base = proved("x", None);
        let bare = Finding {
            file: None,
            line: None,
            ..base.clone()
        };
        let command = Finding {
            evidence: "$ cargo test\nassertion failed".into(),
            ..bare.clone()
        };
        let no_output = Finding {
            evidence: "$ cargo test".into(),
            ..bare.clone()
        };
        assert!(base.blocks() && command.blocks());
        assert!(!bare.blocks() && !no_output.blocks());
    }

    #[test]
    fn a_downgrade_names_the_finding_and_is_counted_for_a_task_too() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "change");
        let task = reviewed_task(&mut w, &p, "task");
        let mut seen = Vec::new();
        w.drive(&r, 80, |_, a| {
            if kind_of(a) != "review" {
                return None;
            }
            seen.push(a.ticket.clone());
            let unproved = Finding {
                kind: FindingKind::Note,
                evidence: String::new(),
                ..proved("feels slow", None)
            };
            Some(review_report(vec![unproved]))
        });
        for id in [&t, &task] {
            let events = w.state.clone().take_changes().events;
            let named = events.iter().any(|e| {
                let text = format!("{e:?}");
                text.contains("downgrad")
                    && text.contains(&format!("ticket/{id}"))
                    && text.contains("feels slow")
            });
            assert!(named, "{id}: {seen:?} {events:?}");
        }
    }

    fn reviewed_task(w: &mut World, p: &ProjectId, title: &str) -> TicketId {
        let mut new = crate::command::NewTicket::change(p.clone(), title, Vec::new());
        new.kind = crate::command::NewKind::Task {
            artifact: "report".into(),
            review: true,
        };
        w.create(new)
    }

    #[test]
    fn a_tasks_second_review_is_given_the_first_ones_findings() {
        let (mut w, p, r) = rig();
        let t = reviewed_task(&mut w, &p, "report");
        let mut given = Vec::new();
        w.drive(&r, 80, |_, a| {
            let crate::command::Work::Agent(agent) = &a.work else {
                return None;
            };
            if kind_of(a) != "review" {
                return None;
            }
            given.push(agent.brief.previous_findings.len());
            (given.len() == 1).then(|| review_report(vec![proved("a figure is wrong", None)]))
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(given, vec![0, 1]);
    }

    #[test]
    fn l17_a_verdict_is_carried_only_within_its_own_ticket() {
        let (mut w, p, r) = rig();
        let mut reviewed = Vec::new();
        for title in ["mine", "yours"] {
            let t = w.ticket(&p, title);
            w.drive(&r, 60, |w, a| match kind_of(a) {
                // Both changes are the same patch.
                "implement" => {
                    let mut report = w.ok_report(&a.work, Money::ZERO);
                    if let Report::Agent(agent) = &mut report
                        && let Some(head) = &mut agent.head
                    {
                        head.patch_id = crate::types::PatchId::parse(&hex(4242)).unwrap();
                    }
                    Some(report)
                }
                "review" => {
                    reviewed.push(a.ticket.clone());
                    None
                }
                _ => None,
            });
            assert_eq!(state_of(&w, &t), TicketState::Done);
        }
        assert_eq!(reviewed.len(), 2, "{reviewed:?}");
    }

    #[test]
    fn a_step_keeps_the_summary_its_agent_gave() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "told");
        w.drive(&r, 3, |_, _| None);
        assert!(w.state.steps().values().any(|s| s.summary == "done"));
    }

    // ------------------------------------------------------------------- diagnosis

    fn diagnosed(w: &mut World, r: &RunnerId, answer: DiagnoseOutput) -> Vec<Profile> {
        let mut after = Vec::new();
        let mut told = false;
        w.drive(r, 40, |_, a| match (kind_of(a), &a.work) {
            ("implement", _) if !told => Some(crate::sim::ended(AgentEnd::Crashed)),
            ("implement", crate::command::Work::Agent(agent)) => {
                after.push(agent.profile);
                None
            }
            ("diagnose", _) if !told => {
                told = true;
                Some(diagnose_report(answer.clone()))
            }
            _ => None,
        });
        after
    }

    #[test]
    fn r17_a_rewrite_may_name_the_effort_of_the_work_that_follows() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "small after all");
        let after = diagnosed(
            &mut w,
            &r,
            DiagnoseOutput::Rewrite {
                why: "it is simple".into(),
                body: "a clear request".into(),
                criteria: command_criterion(),
                effort: Some(Profile::Small),
            },
        );
        assert_eq!(after, vec![Profile::Small]);
    }

    #[test]
    fn r17_a_park_keeps_the_question_with_its_options_and_recommendation() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "needs a person");
        let question = Question {
            text: "which one?".into(),
            options: vec!["a".into(), "b".into()],
            recommended: 1,
            reversible: true,
            effects: Vec::new(),
        };
        diagnosed(
            &mut w,
            &r,
            DiagnoseOutput::Park {
                why: "two approaches are possible".into(),
                question: question.clone(),
            },
        );
        let park = w.state.ticket(&t).unwrap().park.clone().unwrap();
        assert_eq!(park.question, Some(question));
    }

    fn split_in_two(w: &mut World, r: &RunnerId) {
        let child = |title: &str| DraftRequest {
            title: title.into(),
            body: "part".into(),
            criteria: command_criterion(),
            plain_summary: "a part".into(),
            profile: Profile::Small,
            after: Vec::new(),
        };
        let mut told = false;
        w.drive(r, 8, |_, a| match kind_of(a) {
            "implement" if !told => Some(crate::sim::ended(AgentEnd::Crashed)),
            "diagnose" => {
                told = true;
                Some(diagnose_report(DiagnoseOutput::Split {
                    why: "it is too large".into(),
                    children: vec![child("first half"), child("second half")],
                }))
            }
            // The children's agents never report: they stay at work.
            _ => Some(crate::command::Report::Infra(
                crate::model::attempt::EnvDetail::RunnerLost,
            )),
        });
    }

    #[test]
    fn r17_a_split_parent_waits_while_a_child_is_open_and_parks_when_one_is_parked() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "too big");
        split_in_two(&mut w, &r);
        let children = w.state.ticket(&t).unwrap().children.clone();
        assert_eq!(children.len(), 2);
        for _ in 0..4 {
            w.pass(Span::from_days(3));
            w.tick();
        }
        assert_eq!(state_of(&w, &t), TicketState::Open);
        // The first child's agents fail until it is parked; the second stays at work.
        w.drive(&r, 100, |_, a| {
            if a.ticket.as_ref() == Some(&children[0]) {
                Some(crate::sim::ended(AgentEnd::Crashed))
            } else {
                Some(crate::command::Report::Infra(
                    crate::model::attempt::EnvDetail::RunnerLost,
                ))
            }
        });
        assert_eq!(state_of(&w, &children[0]), TicketState::Parked);
        assert_eq!(state_of(&w, &t), TicketState::Parked);
    }

    // ------------------------------------------------------------------- questions

    fn asks(reversible: bool) -> Report {
        agent_report(
            Some(AgentOutput::Implement(ImplementOutput {
                claim: AgentClaim::Blocked,
                summary: "need an answer".into(),
                plain_summary: "need an answer".into(),
                evidence: Vec::new(),
                questions: vec![Question {
                    text: "which way?".into(),
                    options: vec!["left".into(), "right".into()],
                    recommended: 1,
                    reversible,
                    effects: Vec::new(),
                }],
                discovered: Vec::new(),
            })),
            None,
        )
    }

    fn questions(w: &World) -> Vec<TicketId> {
        let all = w.state.tickets().values();
        all.filter(|t| matches!(t.kind, TicketKind::Question(_)))
            .map(|t| t.id.clone())
            .collect()
    }

    fn ask_once(w: &mut World, r: &RunnerId, asker: &TicketId, reversible: bool) {
        let mut asked = false;
        w.drive(r, 4, |_, a| {
            if a.ticket.as_ref() == Some(asker) && kind_of(a) == "implement" && !asked {
                asked = true;
                return Some(asks(reversible));
            }
            None
        });
    }

    #[test]
    fn a_reversible_question_takes_its_recommended_answer_after_the_set_time() {
        for (hours, answered) in [(24, true), (48, false), (0, false)] {
            let (mut w, p, r) = rig();
            let mut policy = w.state.policy().clone();
            policy.question_default_after = Span::from_hours(hours);
            w.send(crate::command::Command::SetPolicy(Box::new(policy)));
            let t = w.ticket(&p, "asks");
            ask_once(&mut w, &r, &t, true);
            w.pass(Span::from_hours(25));
            w.tick();
            let q = &questions(&w)[0];
            assert_eq!(state_of(&w, q) == TicketState::Done, answered, "{hours}");
        }
    }

    #[test]
    fn a_question_answered_lately_is_answered_again_without_a_second_ticket() {
        let (mut w, p, r) = rig();
        let first = w.ticket(&p, "first asker");
        ask_once(&mut w, &r, &first, false);
        let q = questions(&w)[0].clone();
        w.send(crate::command::Command::AnswerQuestion {
            ticket: q.clone(),
            choice: 0,
            note: "keep left".into(),
        });
        let second = w.ticket(&p, "second asker");
        let mut briefs = Vec::new();
        let mut asked = false;
        w.drive(&r, 40, |_, a| {
            let crate::command::Work::Agent(agent) = &a.work else {
                return None;
            };
            if a.ticket.as_ref() != Some(&second) || kind_of(a) != "implement" {
                return None;
            }
            briefs.push(format!("{:?}", agent.brief.answers));
            let again = !asked;
            asked = true;
            again.then(|| asks(false))
        });
        assert_eq!(questions(&w).len(), 1);
        assert_eq!(state_of(&w, &second), TicketState::Done);
        assert!(briefs.last().unwrap().contains("keep left"), "{briefs:?}");
    }

    #[test]
    fn a_ticket_that_asks_again_after_its_answer_needs_a_person() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "asks for ever");
        ask_once(&mut w, &r, &t, false);
        let q = questions(&w)[0].clone();
        w.send(crate::command::Command::AnswerQuestion {
            ticket: q,
            choice: 0,
            note: "left".into(),
        });
        let mut runs = 0;
        w.drive(&r, 40, |_, a| {
            (kind_of(a) == "implement").then(|| {
                runs += 1;
                asks(false)
            })
        });
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        assert_eq!(runs, 1);
    }

    fn asks_between(options: [&str; 2], reversible: bool) -> Report {
        let mut report = asks(reversible);
        if let Report::Agent(agent) = &mut report
            && let Some(AgentOutput::Implement(o)) = &mut agent.result
        {
            o.questions[0].options = options.map(str::to_string).to_vec();
        }
        report
    }

    #[test]
    fn the_same_words_with_other_choices_or_no_way_back_are_another_question() {
        for (options, reversible) in [(["up", "down"], true), (["left", "right"], false)] {
            let (mut w, p, r) = rig();
            let first = w.ticket(&p, "first asker");
            ask_once(&mut w, &r, &first, true);
            // The recommended answer applies by itself.
            w.pass(Span::from_hours(25));
            w.tick();
            let second = w.ticket(&p, "second asker");
            let mut asked = false;
            w.drive(&r, 6, |_, a| {
                if a.ticket.as_ref() == Some(&second) && kind_of(a) == "implement" && !asked {
                    asked = true;
                    return Some(asks_between(options, reversible));
                }
                None
            });
            assert_eq!(questions(&w).len(), 2, "{options:?} {reversible}");
        }
    }

    #[test]
    fn l03_every_ticket_waiting_for_an_unanswered_question_parks() {
        let (mut w, p, r) = rig();
        let first = w.ticket(&p, "first asker");
        ask_once(&mut w, &r, &first, false);
        let second = w.ticket(&p, "second asker");
        ask_once(&mut w, &r, &second, false);
        assert_eq!(questions(&w).len(), 1);
        let wait = w.state.policy().timeouts.question_wait;
        w.pass(Span::from_millis(wait.millis() + 1));
        w.tick();
        assert_eq!(state_of(&w, &first), TicketState::Parked);
        assert_eq!(state_of(&w, &second), TicketState::Parked);
    }

    #[test]
    fn l24_a_rewrite_cannot_drop_the_commit_a_check_must_fail_on() {
        let (mut w, p, r) = rig();
        let slug = Some("lock-across-await");
        reviewed(&mut w, &p, &r, "one", &[proved("held", slug)]);
        let first = w.state.finding_classes()[0].first_commit.clone();
        let second = w.ticket(&p, "two");
        let rewrite = DiagnoseOutput::Rewrite {
            why: "unclear".into(),
            body: "a clear request".into(),
            criteria: vec![Criterion::Test {
                selector: "check_for_the_lock".into(),
                says: "It is caught.".into(),
                fails_on: None,
            }],
            effort: None,
        };
        let (mut blocked, mut told) = (false, false);
        w.drive(&r, 100, |w, a| {
            let ticket = a.ticket.clone()?;
            if ticket == second && kind_of(a) == "review" && !blocked {
                blocked = true;
                return Some(review_report(vec![proved("held again", slug)]));
            }
            if !check_tickets(w).contains(&ticket) {
                return None;
            }
            match kind_of(a) {
                "diagnose" => {
                    told = true;
                    Some(diagnose_report(rewrite.clone()))
                }
                _ if !told => Some(crate::sim::ended(AgentEnd::Crashed)),
                // Left at work, so that the ticket stays as the rewrite made it.
                _ => Some(Report::Infra(crate::model::attempt::EnvDetail::RunnerLost)),
            }
        });
        let check = check_tickets(&w)[0].clone();
        let criteria = &w.state.ticket(&check).unwrap().criteria;
        assert_eq!(criteria.len(), 1, "{criteria:?}");
        assert_eq!(criteria[0].fails_on(), Some(&first));
    }

    #[test]
    fn l24_a_known_class_is_one_short_line_in_the_reviewers_brief() {
        let (mut w, p, r) = rig();
        let claim = format!("the guard\n{}", "lives on ".repeat(200));
        reviewed(&mut w, &p, &r, "one", &[proved(&claim, Some("long"))]);
        let t = w.ticket(&p, "two");
        let mut known = Vec::new();
        w.drive(&r, 60, |_, a| {
            if let crate::command::Work::Agent(agent) = &a.work
                && kind_of(a) == "review"
                && a.ticket.as_ref() == Some(&t)
            {
                known = agent.brief.known_classes.clone();
            }
            None
        });
        assert!(
            known[0].starts_with("long: the guard lives on"),
            "{known:?}"
        );
        assert!(known[0].chars().count() <= 130, "{known:?}");
    }

    // ------------------------------------------------------------------- evaluation cases

    #[test]
    fn l24_an_evaluation_case_keeps_every_rounds_findings_also_after_a_rewrite() {
        let (mut w, p, r) = rig();
        reviewed(
            &mut w,
            &p,
            &r,
            "learned",
            &[proved("first fault", None), proved("second fault", None)],
        );
        let claims: Vec<&str> = w.state.eval_cases()[0]
            .findings
            .iter()
            .map(|f| f.claim.as_str())
            .collect();
        assert_eq!(claims, vec!["first fault", "second fault"]);
    }

    #[test]
    fn l24_a_parked_ticket_is_kept_with_its_findings() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "never");
        let mut reviews = 0;
        w.drive(&r, 200, |_, a| match kind_of(a) {
            "review" if a.ticket.as_ref() == Some(&t) => {
                reviews += 1;
                Some(review_report(vec![proved(
                    &format!("fault {reviews}"),
                    None,
                )]))
            }
            "diagnose" => Some(diagnose_report(DiagnoseOutput::Rewrite {
                why: "unclear".into(),
                body: "a clear request".into(),
                criteria: command_criterion(),
                effort: None,
            })),
            _ => None,
        });
        let case = w.state.eval_cases().iter().find(|c| c.ticket == t).unwrap();
        assert!(reviews > 2);
        assert_eq!(case.findings.len(), reviews);
    }
}
