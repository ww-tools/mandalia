//! Whole tickets driven through `apply`: the built-in `change` pipeline (spec 04 sections 2, 4,
//! 5, 6, 7 and 10, spec 12 section 4). Every command is followed by a check of all invariants
//! (`World::send`), so a scenario cannot pass with a broken state.

#[cfg(test)]
mod tests {
    use crate::command::{
        AgentEnd, AgentReport, Assignment, Command, Head, MergeReport, MergeWork, ProbeSubject,
        Report, Work,
    };
    use crate::model::attempt::EnvDetail;
    use crate::model::effect::EffectResult;
    use crate::model::infra::IncidentKind;
    use crate::model::run::{StepSpec, StepState};
    use crate::model::ticket::{TicketKind, TicketState};
    use crate::output::{
        AgentClaim, AgentOutput, DiagnoseOutput, DraftRequest, ImplementOutput, Question,
    };
    use crate::policy::{MergeMode, Policy};
    use crate::sim::*;
    use crate::time::{Money, Span};
    use crate::types::{
        AccountId, CommitSha, PatchId, Profile, ProjectId, Role, RunnerId, TicketId, TreeHash,
    };
    use crate::verify_plan::VerifyFacts;
    use proptest::prelude::*;

    fn rig() -> (World, ProjectId, RunnerId) {
        let mut w = World::new();
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 8);
        (w, p, r)
    }

    fn state_of(w: &World, t: &TicketId) -> TicketState {
        w.state.ticket(t).unwrap().state
    }

    fn ended(end: AgentEnd) -> Report {
        Report::Agent(Box::new(AgentReport {
            end,
            result: None,
            invalid: Vec::new(),
            head: None,
            cost: Money::ZERO,
            tokens_in: 0,
            tokens_out: 0,
            inputs_opened: Vec::new(),
            files: Vec::new(),
            usage: Vec::new(),
        }))
    }

    fn implemented(w: &mut World, a: &Assignment, tree: u64, patch: u64) -> Report {
        let Work::Agent(agent) = &a.work else {
            panic!("not an agent step");
        };
        let base = agent
            .workspace
            .as_ref()
            .map_or_else(CommitSha::zero, |x| x.base.clone());
        let n = w.next_counter();
        agent_report(
            Some(AgentOutput::Implement(ImplementOutput {
                claim: AgentClaim::Done,
                summary: "done".to_string(),
                plain_summary: "it works".to_string(),
                evidence: Vec::new(),
                questions: Vec::new(),
                discovered: Vec::new(),
            })),
            Some(Head {
                sha: CommitSha::parse(&hex(n)).unwrap(),
                tree: TreeHash::parse(&hex(tree)).unwrap(),
                patch_id: PatchId::parse(&hex(patch)).unwrap(),
                base,
            }),
        )
    }

    fn candidate(w: &mut World, m: &MergeWork, facts: VerifyFacts) -> Report {
        let n = w.next_counter();
        Report::MergeCandidate(MergeReport::Candidate {
            commit: CommitSha::parse(&hex(n + 3000)).unwrap(),
            tree: TreeHash::parse(&hex(n + 4000)).unwrap(),
            base: m.onto.clone(),
            facts: Box::new(facts),
        })
    }

    fn blocking(claim: &str) -> crate::output::Finding {
        finding(claim, "the failing run shows it")
    }

    fn kinds_seen(w: &mut World, r: &RunnerId, rounds: u32) -> Vec<&'static str> {
        let mut seen = Vec::new();
        w.drive(r, rounds, |_, a| {
            seen.push(kind_of(a));
            None
        });
        seen
    }

    fn open_questions(w: &World) -> usize {
        w.state
            .tickets()
            .values()
            .filter(|t| matches!(t.kind, TicketKind::Question(_)))
            .count()
    }

    // ------------------------------------------------------------------- the happy path

    #[test]
    fn a_change_runs_implement_verify_review_merge_and_is_done_with_its_commit() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "add a thing");
        let seen = kinds_seen(&mut w, &r, 20);
        assert_eq!(seen, vec!["implement", "verify", "review", "merge"]);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert!(ticket.merged_commit.is_some());
        let project = w.state.project(&p).unwrap();
        assert_eq!(project.main, ticket.merged_commit);
        assert!(project.merge_queue.is_empty());
    }

    #[test]
    fn a_merged_change_posts_a_status_and_opens_a_change_on_the_forge() {
        use crate::model::effect::EffectKind;
        let (mut w, p, r) = rig();
        w.ticket(&p, "add a thing");
        kinds_seen(&mut w, &r, 20);
        let kinds: Vec<_> = w.state.effects().values().map(|e| e.kind.clone()).collect();
        assert!(
            kinds
                .iter()
                .any(|k| matches!(k, EffectKind::ForgeOpenChange { .. }))
        );
        assert!(
            kinds
                .iter()
                .any(|k| matches!(k, EffectKind::ForgePostStatus { .. }))
        );
        assert_eq!(
            kinds
                .iter()
                .filter(|k| matches!(k, EffectKind::ForgeMerge(_)))
                .count(),
            1
        );
    }

    // ------------------------------------------------------------------- R2 and L15

    #[test]
    fn r02_state_reloaded_between_verify_passing_and_review_dispatch_loses_nothing() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "survive a restart");
        let verify = w.play_until(&r, "verify");
        let report = w.ok_report(&verify.work, Money::ZERO);
        w.report(&r, verify.attempt, report);
        // The review step exists and has not been handed to anyone.
        let steps: Vec<_> = w.state.steps().values().collect();
        assert!(
            steps
                .iter()
                .any(|s| matches!(s.spec, StepSpec::Review) && s.state == StepState::Ready)
        );
        assert!(w.state.attempts().values().all(|x| {
            x.step
                != steps
                    .iter()
                    .find(|s| s.spec == StepSpec::Review)
                    .unwrap()
                    .id
        }));
        // The state is written out and read back, as a restart would.
        let json = serde_json::to_string(&w.state).unwrap();
        w.state = serde_json::from_str(&json).unwrap();
        // The next tick dispatches the review.
        let next = w.next_work(&r);
        assert_eq!(kind_of(&next), "review");
        assert_eq!(next.ticket.as_ref(), Some(&t));
        let report = w.ok_report(&next.work, Money::ZERO);
        w.report(&r, next.attempt, report);
        w.drive(&r, 10, |_, _| None);
        assert_eq!(state_of(&w, &t), TicketState::Done);
    }

    #[test]
    fn l15_review_is_never_dispatched_on_a_tree_that_did_not_pass_verify() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "never passes");
        let mut kinds = Vec::new();
        w.drive(&r, 80, |_, a| {
            kinds.push(kind_of(a));
            match &a.work {
                Work::Verify(v) => Some(Report::Verify(failing_facts(
                    &v.input,
                    "tests",
                    &["suite::broken"],
                    false,
                    true,
                ))),
                Work::Agent(_) | Work::Command(_) | Work::MergeCandidate(_) => None,
            }
        });
        assert!(!kinds.contains(&"review"), "{kinds:?}");
        assert!(!kinds.contains(&"merge"));
        let ticket = w.state.ticket(&t).unwrap();
        assert!(ticket.work_failures() >= 1);
        assert_eq!(w.state.change(&t).map(|c| c.verified), Some(false));
        assert!(!ticket.rework.is_empty(), "the findings go to the rework");
    }

    #[test]
    fn l15_a_head_that_changes_must_pass_verify_again_before_review() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "reworked");
        let mut reviews = 0;
        w.drive(&r, 60, |_, a| match kind_of(a) {
            "review" => {
                reviews += 1;
                (reviews == 1).then(|| review_report(vec![blocking("a defect")]))
            }
            _ => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(reviews, 2);
    }

    // ------------------------------------------------------------------- verify sorting

    #[test]
    fn a_gate_that_fails_for_the_work_is_a_work_failure_with_findings_for_the_rework() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "broken tests");
        let mut failed = false;
        let mut handed = Vec::new();
        w.drive(&r, 40, |_, a| match &a.work {
            Work::Verify(v) if !failed => {
                failed = true;
                Some(Report::Verify(failing_facts(
                    &v.input,
                    "tests",
                    &["suite::broken"],
                    false,
                    true,
                )))
            }
            Work::Agent(agent) if agent.role == Role::Implement => {
                handed.push(agent.brief.previous_findings.len());
                None
            }
            Work::Agent(_) | Work::Command(_) | Work::Verify(_) | Work::MergeCandidate(_) => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(handed.len(), 2);
        assert_eq!(handed[0], 0);
        assert!(handed[1] >= 1, "the findings reach the next builder");
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
    }

    #[test]
    fn l17_gate_results_are_cached_by_tree_gate_and_config_and_handed_on_as_known_results() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "forge hiccup");
        let mut merges: Vec<(usize, usize)> = Vec::new();
        w.merge_script = vec![EffectResult::Failed("503".into())];
        w.drive(&r, 80, |_, a| {
            if let Work::MergeCandidate(m) = &a.work {
                merges.push((m.input.gates.len(), m.input.known.len()));
            }
            None
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(merges.len(), 2, "built again after the forge error");
        assert_eq!(merges[0].1, 0, "nothing is known at first");
        assert!(
            merges[1].1 >= 1,
            "the tree was already checked, so it is not run again"
        );
        // Every stored result is keyed by tree, gate and the manifest's config hash.
        let manifest = w.state.project(&p).unwrap().manifest.clone();
        assert!(!w.state.gate_results().is_empty());
        for g in w.state.gate_results() {
            assert_eq!(
                manifest.config_hash(&g.key.gate),
                Some(g.key.config.clone())
            );
        }
    }

    #[test]
    fn l17_a_verify_after_an_unchanged_head_reuses_the_known_results() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "known");
        let mut known = Vec::new();
        w.drive(&r, 40, |_, a| {
            if let Work::Verify(v) = &a.work {
                known.push(v.input.known.len());
            }
            None
        });
        assert_eq!(known.len(), 1);
        // The base tree's results are known only once something merged; a second change sees them.
        w.ticket(&p, "second");
        w.drive(&r, 40, |_, a| {
            if let Work::Verify(v) = &a.work {
                known.push(v.input.known.len());
            }
            None
        });
        assert_eq!(known.len(), 2);
    }

    #[test]
    fn l20_a_flaky_test_is_environment_not_work_and_a_ticket_is_filed_once_at_three_sightings() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "flaky");
        let mut sightings = 0;
        w.drive(&r, 200, |_, a| match &a.work {
            Work::Verify(v) if sightings < 5 => {
                sightings += 1;
                Some(Report::Verify(failing_facts(
                    &v.input,
                    "tests",
                    &["suite::sometimes"],
                    true,
                    true,
                )))
            }
            Work::Agent(_) | Work::Command(_) | Work::Verify(_) | Work::MergeCandidate(_) => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        let flake = w
            .state
            .flakes()
            .iter()
            .find(|f| f.test.as_str() == "suite::sometimes")
            .unwrap();
        assert_eq!(flake.sightings.len(), 5);
        let filed: Vec<_> = w
            .state
            .tickets()
            .values()
            .filter(|x| x.title.contains("suite::sometimes"))
            .collect();
        assert_eq!(filed.len(), 1, "once per test");
        assert_eq!(flake.ticket.as_ref(), Some(&filed[0].id));
    }

    #[test]
    fn l20_a_test_the_change_itself_added_is_not_a_flake() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "new test");
        let mut once = true;
        w.drive(&r, 100, |_, a| match &a.work {
            Work::Verify(v) if once => {
                once = false;
                let mut facts = failing_facts(&v.input, "tests", &["suite::mine"], true, true);
                facts.diff = facts_with(Vec::new(), &["suite::mine"]).diff;
                Some(Report::Verify(facts))
            }
            Work::Agent(_) | Work::Command(_) | Work::Verify(_) | Work::MergeCandidate(_) => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert!(
            w.state
                .flakes()
                .iter()
                .all(|f| f.test.as_str() != "suite::mine")
        );
    }

    #[test]
    fn l21_a_broken_base_stops_the_projects_change_work_and_files_one_p0_ticket_per_fingerprint() {
        let (mut w, p, r) = rig();
        let a = w.ticket(&p, "first");
        let b = w.ticket(&p, "second");
        let mut fix: Option<TicketId> = None;
        let mut broke_at = None;
        let mut dispatched_while_broken: Vec<Option<TicketId>> = Vec::new();
        w.drive(&r, 120, |w, asg| {
            let broken = w.state.project(&asg.project).unwrap().base_broken.clone();
            if let Some(f) = &broken {
                fix = Some(f.clone());
                let first = *broke_at.get_or_insert(w.now);
                if w.now > first {
                    dispatched_while_broken.push(asg.ticket.clone());
                }
            }
            match &asg.work {
                Work::Verify(v)
                    if asg.ticket != fix && fix.is_none()
                        || broken.is_some() && asg.ticket != broken =>
                {
                    Some(Report::Verify(failing_facts(
                        &v.input,
                        "tests",
                        &["suite::base"],
                        false,
                        false,
                    )))
                }
                Work::Agent(_) | Work::Command(_) | Work::Verify(_) | Work::MergeCandidate(_) => {
                    None
                }
            }
        });
        let fix = fix.expect("the base was marked broken");
        let fixes: Vec<_> = w
            .state
            .tickets()
            .values()
            .filter(|t| t.repair)
            .map(|t| t.id.clone())
            .collect();
        assert_eq!(fixes, vec![fix.clone()], "one ticket for the fingerprint");
        assert_eq!(
            w.state.ticket(&fix).unwrap().priority,
            crate::types::Priority::P0
        );
        assert!(
            dispatched_while_broken
                .iter()
                .all(|t| t.as_ref() == Some(&fix)),
            "only the fix runs while the base is broken: {dispatched_while_broken:?}"
        );
        assert!(
            w.state
                .incidents()
                .values()
                .any(|i| i.kind == IncidentKind::BaseBroken)
        );
        assert_eq!(state_of(&w, &fix), TicketState::Done);
        assert!(w.state.project(&p).unwrap().base_broken.is_none());
        assert_eq!(state_of(&w, &a), TicketState::Done);
        assert_eq!(state_of(&w, &b), TicketState::Done);
    }

    // ------------------------------------------------------------------- review

    #[test]
    fn l19_a_blocking_finding_needs_evidence_and_the_downgrades_are_counted() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "review it");
        let mut reviews = 0;
        w.drive(&r, 60, |_, a| {
            if kind_of(a) == "review" {
                reviews += 1;
                if reviews == 1 {
                    return Some(review_report(vec![finding("a hunch", "")]));
                }
            }
            None
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(reviews, 1, "no evidence, no block");
        let verdict = w.state.verdicts().first().unwrap();
        assert!(verdict.pass);
        assert_eq!(verdict.downgraded, 1);
    }

    #[test]
    fn l19_the_verdict_is_stored_against_tree_and_patch_id_and_carried_to_an_unchanged_patch() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "conflict once");
        let mut conflicted = false;
        let mut reviews = 0;
        let mut implements = 0;
        w.drive(&r, 100, |w, a| match &a.work {
            Work::Agent(agent) if agent.role == Role::Implement => {
                implements += 1;
                // The same patch each time, on a new tree.
                Some(implemented(w, a, 900 + implements, 700))
            }
            Work::Agent(agent) if agent.role == Role::Review => {
                reviews += 1;
                None
            }
            Work::MergeCandidate(_) if !conflicted => {
                conflicted = true;
                Some(Report::MergeCandidate(MergeReport::Conflict))
            }
            Work::Agent(_) | Work::Command(_) | Work::Verify(_) | Work::MergeCandidate(_) => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(implements, 2, "a conflict-resolution implement ran");
        assert_eq!(reviews, 1, "the verdict carried to the same patch");
        assert_eq!(
            w.state.ticket(&t).unwrap().work_failures(),
            0,
            "a conflict is not a work failure"
        );
        let patch = PatchId::parse(&hex(700)).unwrap();
        let trees: Vec<_> = w
            .state
            .verdicts()
            .iter()
            .filter(|v| v.patch_id == patch)
            .map(|v| v.tree.clone())
            .collect();
        assert!(trees.len() >= 2, "stored for more than one tree: {trees:?}");
    }

    #[test]
    fn l19_the_previous_blocking_findings_are_handed_to_the_next_review() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "second look");
        let mut reviews = 0;
        let mut handed = Vec::new();
        w.drive(&r, 80, |_, a| {
            let Work::Agent(agent) = &a.work else {
                return None;
            };
            if agent.role != Role::Review {
                return None;
            }
            reviews += 1;
            handed.push(agent.brief.previous_findings.len());
            (reviews == 1).then(|| review_report(vec![blocking("null is not handled")]))
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(handed, vec![0, 1]);
    }

    #[test]
    fn l22_the_second_sighting_of_a_finding_class_files_one_check_ticket_naming_the_first_tree() {
        let (mut w, p, r) = rig();
        let a = w.ticket(&p, "first change");
        let mut reviews = 0;
        w.drive(&r, 200, |_, asg| match kind_of(asg) {
            "review" if asg.ticket.as_ref() == Some(&a) => {
                reviews += 1;
                (reviews <= 2)
                    .then(|| review_report(vec![blocking("the lock is held across await")]))
            }
            _ => None,
        });
        assert_eq!(reviews, 3);
        assert_eq!(state_of(&w, &a), TicketState::Done);
        let checks: Vec<_> = w
            .state
            .tickets()
            .values()
            .filter(|t| t.title.starts_with("Add a check for"))
            .collect();
        assert_eq!(checks.len(), 1, "exactly one ticket per class");
        let class = &w.state.finding_classes()[0];
        assert_eq!(class.ticket.as_ref(), Some(&checks[0].id));
        assert!(
            checks[0]
                .criteria
                .iter()
                .any(|c| format!("{c:?}").contains(class.first_tree.as_str())),
            "the criteria name the first tree"
        );
        assert!(class.sightings.len() >= 2);
        // The check ticket ran as an ordinary change and closed: the class is decided by a tool.
        assert_eq!(state_of(&w, &checks[0].id), TicketState::Done);
        assert!(w.state.finding_classes()[0].decided_by_tool);
    }

    #[test]
    fn l22_one_sighting_files_nothing_and_a_sighting_outside_the_window_does_not_count() {
        let (mut w, p, r) = rig();
        let a = w.ticket(&p, "one");
        let mut reviews = 0;
        w.drive(&r, 60, |_, asg| {
            if kind_of(asg) == "review" {
                reviews += 1;
                if reviews == 1 {
                    return Some(review_report(vec![blocking("an old habit")]));
                }
            }
            None
        });
        assert_eq!(state_of(&w, &a), TicketState::Done);
        assert!(
            w.state
                .tickets()
                .values()
                .all(|t| !t.title.starts_with("Add a check for"))
        );
        // 31 days later the same class is seen again: it is the first sighting of a new window.
        w.pass(Span::from_days(31));
        let b = w.ticket(&p, "later");
        let mut later = 0;
        w.drive(&r, 100, |_, asg| {
            if kind_of(asg) == "review" && asg.ticket.as_ref() == Some(&b) {
                later += 1;
                if later == 1 {
                    return Some(review_report(vec![blocking("an old habit")]));
                }
            }
            None
        });
        assert_eq!(state_of(&w, &b), TicketState::Done);
        assert!(
            w.state
                .tickets()
                .values()
                .all(|t| !t.title.starts_with("Add a check for"))
        );
    }

    #[test]
    fn l22_a_change_that_failed_review_and_then_passed_is_kept_as_an_evaluation_case() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "learned");
        let mut reviews = 0;
        w.drive(&r, 80, |_, asg| {
            if kind_of(asg) == "review" {
                reviews += 1;
                if reviews == 1 {
                    return Some(review_report(vec![blocking("a wrong boundary")]));
                }
            }
            None
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        let cases = w.state.eval_cases();
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].ticket, t);
        assert_eq!(cases[0].findings.len(), 1);
    }

    // ------------------------------------------------------------------- escalation

    #[test]
    fn r17_the_diagnosis_rewrite_is_applied_by_code_and_no_question_is_asked() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "unclear");
        let mut diagnosed = false;
        w.drive(&r, 100, |_, a| match kind_of(a) {
            "implement" if !diagnosed => Some(ended(AgentEnd::Crashed)),
            "diagnose" => {
                diagnosed = true;
                Some(diagnose_report(DiagnoseOutput::Rewrite {
                    why: "the request was unclear".into(),
                    body: "a clear request".into(),
                    criteria: command_criterion(),
                }))
            }
            _ => None,
        });
        assert!(diagnosed);
        assert_eq!(open_questions(&w), 0);
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.body, "a clear request");
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.diagnoses, 1);
    }

    #[test]
    fn r17_the_diagnose_step_runs_at_the_large_profile_after_the_second_failure() {
        let (mut w, p, r) = rig();
        w.ticket(&p, "hard");
        let mut profiles = Vec::new();
        w.drive(&r, 100, |_, a| {
            if let Work::Agent(agent) = &a.work {
                profiles.push((agent.role, agent.profile));
            }
            (kind_of(a) == "implement").then(|| ended(AgentEnd::Crashed))
        });
        let at = profiles
            .iter()
            .position(|(role, _)| *role == Role::Diagnose)
            .unwrap();
        assert_eq!(profiles[at].1, Profile::Large);
        assert_eq!(profiles[at - 1].1, Profile::Large, "raised before it");
    }

    #[test]
    fn r17_a_diagnosis_that_splits_makes_child_tickets_and_the_parent_finishes_with_them() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "too big");
        let mut diagnosed = false;
        w.drive(&r, 300, |_, a| match kind_of(a) {
            "implement" if !diagnosed && a.ticket.as_ref() == Some(&t) => {
                Some(ended(AgentEnd::Crashed))
            }
            "diagnose" => {
                diagnosed = true;
                let part = |title: &str, after: Vec<usize>| DraftRequest {
                    title: title.into(),
                    plain_summary: format!("{title} in plain words"),
                    body: format!("{title}, as one piece"),
                    criteria: command_criterion(),
                    profile: Profile::Standard,
                    after,
                };
                Some(diagnose_report(DiagnoseOutput::Split {
                    why: "two separate pieces".into(),
                    children: vec![
                        part("first piece", Vec::new()),
                        part("second piece", vec![0]),
                    ],
                }))
            }
            _ => None,
        });
        let parent = w.state.ticket(&t).unwrap();
        assert_eq!(parent.children.len(), 2);
        assert_eq!(open_questions(&w), 0);
        for child in &parent.children {
            assert_eq!(state_of(&w, child), TicketState::Done);
        }
        assert_eq!(parent.state, TicketState::Done);
    }

    #[test]
    fn r17_a_diagnosis_that_cancels_cancels_the_ticket() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "pointless");
        w.drive(&r, 100, |_, a| match kind_of(a) {
            "implement" => Some(ended(AgentEnd::Crashed)),
            "diagnose" => Some(diagnose_report(DiagnoseOutput::Cancel {
                why: "it is already done elsewhere".into(),
            })),
            _ => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Cancelled);
        assert_eq!(open_questions(&w), 0);
    }

    #[test]
    fn r17_a_diagnosis_that_names_the_environment_opens_an_incident_and_work_failures_reset() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "blame the machine");
        let mut said = false;
        w.drive(&r, 150, |_, a| match kind_of(a) {
            "implement" if !said => Some(ended(AgentEnd::Crashed)),
            "diagnose" => {
                said = true;
                Some(diagnose_report(DiagnoseOutput::Environment {
                    what: "the disk is full".into(),
                }))
            }
            _ => None,
        });
        assert!(
            w.state
                .incidents()
                .values()
                .any(|i| i.kind == IncidentKind::Environment)
        );
        assert_eq!(open_questions(&w), 0);
        assert_eq!(state_of(&w, &t), TicketState::Done);
    }

    #[test]
    fn r17_only_a_diagnosis_that_parks_reaches_the_human_queue_and_still_no_question_is_made() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "needs a person");
        w.drive(&r, 100, |_, a| match kind_of(a) {
            "implement" => Some(ended(AgentEnd::Crashed)),
            "diagnose" => Some(diagnose_report(DiagnoseOutput::Park {
                why: "two approaches are possible".into(),
                question: Question {
                    text: "which one?".into(),
                    options: vec!["a".into(), "b".into()],
                    recommended: 0,
                    reversible: true,
                },
            })),
            _ => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        assert!(w.state.needs_human(&t));
        assert_eq!(open_questions(&w), 0);
    }

    #[test]
    fn r17_an_invalid_diagnosis_is_retried_once_and_then_the_ticket_parks() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "no answer");
        let mut diagnoses = 0;
        w.drive(&r, 200, |_, a| match kind_of(a) {
            "implement" => Some(ended(AgentEnd::Crashed)),
            "diagnose" => {
                diagnoses += 1;
                Some(agent_report(None, None))
            }
            _ => None,
        });
        assert_eq!(state_of(&w, &t), TicketState::Parked);
        assert_eq!(w.state.ticket(&t).unwrap().diagnoses, 2, "one retry");
        assert!(diagnoses >= 2);
        assert_eq!(open_questions(&w), 0);
        assert!(w.state.needs_human(&t));
    }

    // ------------------------------------------------------------------- blocked and refused

    #[test]
    fn a_blocked_result_asks_a_question_that_blocks_only_the_asking_ticket() {
        let (mut w, p, r) = rig();
        let asker = w.ticket(&p, "asks");
        let other = w.ticket(&p, "does not");
        let mut asked = false;
        w.drive(&r, 6, |_, a| {
            if a.ticket.as_ref() == Some(&asker) && kind_of(a) == "implement" && !asked {
                asked = true;
                return Some(agent_report(
                    Some(AgentOutput::Implement(ImplementOutput {
                        claim: AgentClaim::Blocked,
                        summary: "need an answer".into(),
                        plain_summary: "need an answer".into(),
                        evidence: Vec::new(),
                        questions: vec![Question {
                            text: "which way?".into(),
                            options: vec!["left".into(), "right".into()],
                            recommended: 0,
                            reversible: false,
                        }],
                        discovered: Vec::new(),
                    })),
                    None,
                ));
            }
            None
        });
        assert_eq!(open_questions(&w), 1);
        assert_eq!(state_of(&w, &other), TicketState::Done);
        assert_ne!(state_of(&w, &asker), TicketState::Done);
        assert_eq!(w.state.ticket(&asker).unwrap().work_failures(), 0);
    }

    #[test]
    fn a_refused_result_is_handed_back_once_and_then_counted_as_no_result() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "silent");
        let mut notes = Vec::new();
        let mut asked = 0;
        w.drive(&r, 6, |_, a| {
            let Work::Agent(agent) = &a.work else {
                return None;
            };
            notes.push(agent.brief.notes.clone());
            asked += 1;
            (asked <= 2).then(|| agent_report(None, None))
        });
        assert!(notes[0].is_empty());
        assert!(notes[1].contains("refused"), "{notes:?}");
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 1);
    }

    #[test]
    fn discovered_work_becomes_one_ticket_even_when_the_same_thing_is_found_twice() {
        use crate::output::{Discovered, WorkKind};
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "finds things");
        let found = || Discovered {
            kind: WorkKind::Change,
            title: "tidy the logs".into(),
            body: "the logs are noisy".into(),
        };
        let mut done = false;
        w.drive(&r, 4, |w, a| {
            if kind_of(a) == "implement" && !done {
                done = true;
                let mut report = implemented(w, a, 11, 12);
                if let Report::Agent(rep) = &mut report
                    && let Some(AgentOutput::Implement(out)) = &mut rep.result
                {
                    out.discovered = vec![found(), found()];
                }
                return Some(report);
            }
            None
        });
        let tidy: Vec<_> = w
            .state
            .tickets()
            .values()
            .filter(|x| x.title == "tidy the logs")
            .collect();
        assert_eq!(tidy.len(), 1);
        assert_eq!(tidy[0].discovered_from.as_ref(), Some(&t));
    }

    // ------------------------------------------------------------------- merge queue

    #[test]
    fn r08_merges_are_serial_per_project_and_each_needs_a_permit() {
        let (mut w, p, r) = rig();
        let ids: Vec<_> = (0..3)
            .map(|n| w.ticket(&p, &format!("change {n}")))
            .collect();
        let mut most = 0;
        w.drive(&r, 120, |w, _| {
            let live = w
                .state
                .steps()
                .values()
                .filter(|s| s.spec == StepSpec::Merge && !s.state.is_terminal())
                .count();
            let queued = w
                .state
                .effects()
                .values()
                .filter(|e| {
                    matches!(e.kind, crate::model::effect::EffectKind::ForgeMerge(_))
                        && e.state == crate::model::effect::EffectState::Pending
                })
                .count();
            most = most.max(live + queued);
            None
        });
        assert!(most <= 1, "{most} merges at once");
        for id in &ids {
            assert_eq!(state_of(&w, id), TicketState::Done);
        }
        assert!(w.state.project(&p).unwrap().merge_queue.is_empty());
    }

    #[test]
    fn r15_two_changes_that_pass_alone_and_fail_together_the_second_returns_to_rework() {
        let (mut w, p, r) = rig();
        let ids = [w.ticket(&p, "first"), w.ticket(&p, "second")];
        let mut failed: Option<TicketId> = None;
        let mut implements: Vec<TicketId> = Vec::new();
        w.drive(&r, 200, |w, a| match &a.work {
            Work::Agent(agent) if agent.role == Role::Implement => {
                implements.extend(a.ticket.clone());
                None
            }
            Work::MergeCandidate(m)
                if failed.is_none() && w.state.project(&a.project).unwrap().main.is_some() =>
            {
                failed = a.ticket.clone();
                let facts =
                    failing_facts(&m.input, "integration", &["suite::together"], false, true);
                Some(candidate(w, m, facts))
            }
            Work::Agent(_) | Work::Command(_) | Work::Verify(_) | Work::MergeCandidate(_) => None,
        });
        let failed = failed.expect("the second change met the first one's main");
        assert_eq!(
            implements.iter().filter(|t| **t == failed).count(),
            2,
            "it went back to rework"
        );
        for id in &ids {
            assert_eq!(state_of(&w, id), TicketState::Done);
        }
        assert_eq!(w.state.ticket(&failed).unwrap().work_failures(), 1);
        // Main only ever pointed at a tree that passed its gates.
        let project = w.state.project(&p).unwrap();
        let tree = project.main_tree.clone().unwrap();
        assert!(
            w.state
                .gate_results()
                .iter()
                .any(|g| g.key.tree == tree && g.pass)
        );
        assert!(w.state.gate_results().iter().any(|g| !g.pass));
    }

    #[test]
    fn r15_a_forge_that_moves_main_underneath_a_merge_rebuilds_the_candidate() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "racing");
        w.merge_script = vec![EffectResult::BaseMoved];
        let mut onto = Vec::new();
        w.drive(&r, 60, |_, a| {
            if let Work::MergeCandidate(m) = &a.work {
                onto.push(m.onto.clone());
            }
            None
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(onto.len(), 2);
        assert_ne!(onto[0], onto[1], "rebuilt on the new main");
    }

    #[test]
    fn r16_a_base_that_moves_three_times_is_rebuilt_each_time_and_merged() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "persistent");
        w.merge_script = vec![EffectResult::BaseMoved; 3];
        let mut builds = 0;
        w.drive(&r, 120, |_, a| {
            if kind_of(a) == "merge" {
                builds += 1;
            }
            None
        });
        assert_eq!(builds, 4);
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert!(
            !w.state
                .incidents()
                .values()
                .any(|i| i.kind == IncidentKind::MergeRounds)
        );
        assert_eq!(w.state.project(&p).unwrap().merge_rounds, 0);
    }

    #[test]
    fn r16_past_the_bound_there_is_an_incident_and_a_bounded_wait_that_ends_in_a_park() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "never lands");
        w.merge_script = vec![EffectResult::BaseMoved; 20];
        let mut builds = 0;
        w.drive(&r, 60, |_, a| {
            if kind_of(a) == "merge" {
                builds += 1;
            }
            None
        });
        let max = w.state.policy().merge_rounds_max;
        assert_eq!(builds, max, "bounded");
        assert!(
            w.state
                .incidents()
                .values()
                .any(|i| i.kind == IncidentKind::MergeRounds)
        );
        assert_ne!(state_of(&w, &t), TicketState::Done);
        assert!(w.state.project(&p).unwrap().merge_queue.is_empty());
        let wait = w.state.waits().values().next().unwrap();
        assert!(wait.deadline() > w.now, "a bounded wait");
        w.pass(w.state.policy().timeouts.incident_wait);
        w.pass(Span::from_secs(1));
        w.tick();
        assert_eq!(state_of(&w, &t), TicketState::Parked);
    }

    #[test]
    fn a_forge_failure_is_environment_not_work_and_is_retried_with_backoff() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "forge down");
        w.merge_script = vec![
            EffectResult::Failed("503".into()),
            EffectResult::Failed("503".into()),
        ];
        let mut stamps = Vec::new();
        w.drive(&r, 120, |w, a| {
            if kind_of(a) == "merge" {
                stamps.push(w.now);
            }
            None
        });
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(stamps.len(), 3);
        assert!(stamps[2].millis() - stamps[1].millis() >= stamps[1].millis() - stamps[0].millis());
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        let _ = EnvDetail::ForgeError;
    }

    #[test]
    fn with_merge_approval_a_person_decides_before_the_merge() {
        let policy = Policy {
            merge: MergeMode::Approval,
            ..Policy::default()
        };
        let mut w = World::with_policy(policy);
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 8);
        let t = w.ticket(&p, "needs a nod");
        let seen = kinds_seen(&mut w, &r, 10);
        assert!(!seen.contains(&"merge"));
        let approval = w
            .state
            .steps()
            .values()
            .find(|s| matches!(s.spec, StepSpec::Approval { .. }))
            .unwrap()
            .id;
        assert_eq!(state_of(&w, &t), TicketState::Active);
        w.send(Command::Approve {
            step: approval,
            approved: true,
        });
        let seen = kinds_seen(&mut w, &r, 20);
        assert!(seen.contains(&"merge"));
        assert_eq!(state_of(&w, &t), TicketState::Done);
    }

    // ------------------------------------------------------------------- credentials

    #[test]
    fn r24_a_rejected_credential_holds_only_that_account_with_one_incident_and_no_work_failure() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "key expired");
        let mut rejected = false;
        let mut reviews_while_held = 0;
        w.drive(&r, 20, |_, a| {
            if kind_of(a) == "review" {
                if !rejected {
                    rejected = true;
                    return Some(ended(AgentEnd::CredentialRejected));
                }
                reviews_while_held += 1;
            }
            None
        });
        assert!(rejected);
        assert_eq!(reviews_while_held, 0, "nothing runs on the held account");
        assert_ne!(state_of(&w, &t), TicketState::Done);
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
        let credential: Vec<_> = w
            .state
            .incidents()
            .values()
            .filter(|i| i.kind == IncidentKind::Credential)
            .collect();
        assert_eq!(credential.len(), 1);
        assert!(
            !w.state
                .account(&AccountId::scripted())
                .unwrap()
                .usage
                .credential_ok
        );
        // A passing probe lets the work resume where it was.
        w.send(Command::CredentialProbe {
            subject: ProbeSubject::Account(AccountId::scripted()),
            ok: true,
        });
        w.drive(&r, 30, |_, _| None);
        assert_eq!(state_of(&w, &t), TicketState::Done);
        assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
    }

    // ------------------------------------------------------------------- cost and the cap

    #[test]
    fn r06_a_stubborn_change_parks_at_the_cap_and_the_human_is_told_what_was_tried() {
        let (mut w, p, r) = rig();
        let t = w.ticket(&p, "never works");
        w.drive(&r, 300, |_, a| match &a.work {
            Work::Verify(v) => Some(Report::Verify(failing_facts(
                &v.input,
                "tests",
                &["suite::broken"],
                false,
                true,
            ))),
            Work::Agent(agent) if agent.role == Role::Diagnose => {
                Some(diagnose_report(DiagnoseOutput::Rewrite {
                    why: "tried again".into(),
                    body: "same thing".into(),
                    criteria: command_criterion(),
                }))
            }
            Work::Agent(_) | Work::Command(_) | Work::MergeCandidate(_) => None,
        });
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Parked);
        assert!(ticket.work_failures() <= w.state.policy().escalation.park_at);
        assert!(w.state.needs_human(&t));
        assert_eq!(open_questions(&w), 0);
    }

    // ------------------------------------------------------------------- inv6

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn inv6_no_merge_is_queued_for_a_tree_without_passing_gates_and_a_passing_verdict(
            script in prop::collection::vec(0u8..10, 1..60),
            tickets in 1usize..4,
        ) {
            let (mut w, p, r) = rig();
            for n in 0..tickets {
                w.ticket(&p, &format!("change {n}"));
            }
            let mut at = 0usize;
            let mut pick = move || {
                let v = script[at % script.len()];
                at += 1;
                v
            };
            w.drive(&r, 150, |w, a| {
                let roll = pick();
                match &a.work {
                    Work::Verify(v) => match roll {
                        0 | 1 => Some(Report::Verify(failing_facts(&v.input, "tests", &["t::a"], false, true))),
                        2 => Some(Report::Verify(failing_facts(&v.input, "tests", &["t::b"], true, true))),
                        _ => None,
                    },
                    Work::MergeCandidate(m) => match roll {
                        0 => Some(Report::MergeCandidate(MergeReport::Conflict)),
                        1 | 2 => {
                            let facts = failing_facts(&m.input, "integration", &["t::c"], false, true);
                            Some(candidate(w, m, facts))
                        }
                        _ => None,
                    },
                    Work::Agent(agent) if agent.role == Role::Review => match roll {
                        0 | 1 => Some(review_report(vec![blocking("a defect")])),
                        2 => Some(review_report(vec![finding("a hunch", "")])),
                        _ => None,
                    },
                    Work::Agent(_) | Work::Command(_) => None,
                }
            });
            // The invariant held after every command (World::send); say it again from outside.
            for effect in w.state.effects().values() {
                if let crate::model::effect::EffectKind::ForgeMerge(request) = &effect.kind {
                    prop_assert!(w.state.gate_results().iter().any(|g| &g.key.tree == request.tree() && g.pass));
                    prop_assert!(w.state.verdicts().iter().any(|v| &v.tree == request.tree()
                        && v.pass
                        && v.patch_id == *request.patch_id()));
                }
            }
        }
    }

    #[test]
    fn a_ticket_with_blocked_deps_is_not_started_before_its_dependency_merges() {
        let (mut w, p, r) = rig();
        let first = w.ticket(&p, "first");
        let mut new = crate::command::NewTicket::change(p.clone(), "second", command_criterion());
        new.deps = vec![first.clone()];
        let second = w.create(new);
        let mut order = Vec::new();
        w.drive(&r, 80, |_, a| {
            if kind_of(a) == "implement" {
                order.extend(a.ticket.clone());
            }
            None
        });
        assert_eq!(order, vec![first, second.clone()]);
        assert_eq!(state_of(&w, &second), TicketState::Done);
    }
}
