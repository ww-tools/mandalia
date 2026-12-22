//! What the M1 review left open, closed: a manifest that drops a service or schedule removes
//! it, old rows are pruned without losing what live work needs, a default answer is the
//! system's, `main` never goes back on a late answer, and a step no runner can ever take is
//! reported instead of waiting in silence.

#[cfg(test)]
mod tests {
    use crate::command::{Command, NewKind, NewProject, NewTicket, Reply};
    use crate::manifest::Manifest;
    use crate::model::account::SpendRow;
    use crate::model::attempt::OutcomeClass;
    use crate::model::effect::{EffectKind, EffectState};
    use crate::model::event::{Actor, EventKind};
    use crate::model::gate::{GateKey, GateResult, Verdict};
    use crate::model::infra::IncidentKind;
    use crate::model::registry::{EvalCase, EvalOutcome};
    use crate::output::ReviewOutput;
    use crate::policy::{MAX_RETENTION, MIN_RETENTION, Policy};
    use crate::sim::event_kinds;
    use crate::sim::*;
    use crate::state::{EntityRef, State};
    use crate::time::{Money, Span, Time};
    use crate::types::{
        AccountId, AttemptId, CommitSha, ConfigHash, ForgeId, GateId, PatchId, ProjectId,
        ProjectKey, ServiceId, TicketId, TreeHash,
    };

    fn sha(n: u64) -> CommitSha {
        CommitSha::parse(&hex(n)).unwrap()
    }

    fn tree(n: u64) -> TreeHash {
        TreeHash::parse(&hex(n)).unwrap()
    }

    // ------------------------------------------------------ manifest drops services

    fn manifest(parts: &str) -> Manifest {
        let text = format!("schema = 1\nkey = \"APP\"\ndefault_branch = \"main\"\n{parts}");
        Manifest::parse(&text).unwrap()
    }

    const WEB: &str = r#"
[[service]]
id = "web"
run = "serve"
health = { http = "/up", interval_s = 10 }
restart = { max_per_hour = 2 }
auto_deploy = false
"#;

    const HOURLY: &str = r#"
[[pipeline]]
id = "scan"
  [[pipeline.step]]
  id = "run"
  executor = "command"
  run = "scan"

[[schedule]]
id = "hourly"
cron = "0 * * * *"
start = { pipeline = "scan" }
overlap = "skip"
catch_up = "none"
"#;

    fn add_project(w: &mut World, id: &str, key: &str, parts: &str) -> ProjectId {
        let project = ProjectId::parse(id).unwrap();
        let mut m = manifest(parts);
        m.key = ProjectKey::parse(key).unwrap();
        let reply = w.send(Command::AddProject(Box::new(NewProject {
            id: project.clone(),
            key: ProjectKey::parse(key).unwrap(),
            name: id.to_string(),
            forge: ForgeId::parse("local").unwrap(),
            remote: None,
            default_branch: None,
            kernel_project: false,
            folder: None,
            manifest: Some(m),
        })));
        assert_eq!(reply, Reply::Done);
        project
    }

    fn set_manifest(w: &mut World, p: &ProjectId, parts: &str) {
        let reply = w.send(Command::SetManifest {
            project: p.clone(),
            manifest: Box::new(manifest(parts)),
        });
        assert_eq!(reply, Reply::Done);
    }

    fn stop_effects(w: &World) -> usize {
        w.state
            .effects()
            .values()
            .filter(|e| matches!(e.kind, EffectKind::ServiceStop { .. }))
            .count()
    }

    #[test]
    fn a_service_and_a_schedule_the_manifest_no_longer_names_are_removed_and_a_running_service_is_stopped()
     {
        let mut w = World::new();
        let p = add_project(&mut w, "app", "APP", &format!("{WEB}{HOURLY}"));
        let web = ServiceId::parse("web").unwrap();
        w.send(Command::SetService {
            id: web.clone(),
            enabled: true,
        });
        w.tick();
        assert!(w.state.service(&web).unwrap().instance.is_some());
        assert_eq!(w.state.schedules().len(), 1);
        w.state.take_changes();

        set_manifest(&mut w, &p, "");

        assert!(w.state.service(&web).is_none(), "the service is gone");
        assert!(w.state.schedules().is_empty(), "the schedule is gone");
        assert_eq!(stop_effects(&w), 1, "the running instance is told to stop");
        let changes = w.state.take_changes();
        let kinds: Vec<&str> = changes.events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"service.removed"), "{kinds:?}");
        assert!(kinds.contains(&"schedule.removed"), "{kinds:?}");
        assert!(changes.removed.contains(&EntityRef::Service(web)));
        assert_eq!(changes.removed.len(), 2);
    }

    #[test]
    fn a_service_that_never_ran_is_removed_without_a_stop_and_other_projects_keep_theirs() {
        let mut w = World::new();
        let p = add_project(&mut w, "app", "APP", WEB);
        let other = add_project(&mut w, "other", "OTH", &WEB.replace("\"web\"", "\"db\""));
        set_manifest(&mut w, &p, "");
        assert!(w.state.service(&ServiceId::parse("web").unwrap()).is_none());
        assert_eq!(stop_effects(&w), 0, "nothing was running");
        let db = w.state.service(&ServiceId::parse("db").unwrap()).unwrap();
        assert_eq!(
            db.project.as_ref(),
            Some(&other),
            "another project's own is kept"
        );
    }

    #[test]
    fn a_service_that_stays_in_the_manifest_keeps_its_state() {
        let mut w = World::new();
        let p = add_project(&mut w, "app", "APP", WEB);
        let web = ServiceId::parse("web").unwrap();
        w.send(Command::SetService {
            id: web.clone(),
            enabled: true,
        });
        set_manifest(
            &mut w,
            &p,
            &WEB.replace("interval_s = 10", "interval_s = 20"),
        );
        let service = w.state.service(&web).unwrap();
        assert!(service.enabled, "still enabled");
        assert_eq!(
            service.def.health.as_ref().unwrap().interval,
            Span::from_secs(20)
        );
    }

    // ------------------------------------------------------------------ pruning

    /// A ticket played up to the end of its review: it has a change, a verdict and the gate
    /// results of `verify`, and nothing is running.
    fn reviewed(w: &mut World, runner: &crate::types::RunnerId, p: &ProjectId) -> TicketId {
        let t = w.ticket(p, "keep me");
        let a = w.play_until(runner, "review");
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(runner, a.attempt, report);
        t
    }

    fn old_gate(n: u64, at: Time) -> GateResult {
        GateResult {
            excused: false,
            key: GateKey {
                tree: tree(n),
                gate: GateId::parse("tests").unwrap(),
                config: ConfigHash::of(b"c"),
            },
            pass: true,
            failing_tests: Vec::new(),
            at,
            attempt: None,
        }
    }

    fn old_verdict(n: u64, at: Time) -> Verdict {
        Verdict::from_review(
            TicketId::parse("APP-1").unwrap(),
            tree(n),
            PatchId::parse(&hex(n)).unwrap(),
            &ReviewOutput {
                findings: Vec::new(),
            },
            None,
            at,
        )
    }

    fn spend_row(attempt: u64, ticket: Option<&TicketId>, p: &ProjectId, at: Time) -> SpendRow {
        SpendRow {
            attempt: AttemptId::new(attempt),
            ticket: ticket.cloned(),
            project: p.clone(),
            step_kind: "implement".into(),
            profile: None,
            account: Some(AccountId::scripted()),
            brief: String::new(),
            cost: Money::from_units(1),
            tokens_in: 1,
            tokens_out: 1,
            outcome: OutcomeClass::Ok,
            at,
            cost_known: true,
        }
    }

    fn eval_case(ticket: &TicketId, p: &ProjectId, at: Time) -> EvalCase {
        EvalCase {
            ticket: ticket.clone(),
            project: p.clone(),
            base: None,
            title: "t".into(),
            body: "b".into(),
            criteria: Vec::new(),
            findings: Vec::new(),
            outcome: EvalOutcome::Parked,
            at,
        }
    }

    fn prune(w: &mut World) {
        assert_eq!(w.send(Command::Prune), Reply::Done);
    }

    /// The reference of every row that a prune took out.
    fn removed(w: &mut World) -> Vec<EntityRef> {
        w.state.take_changes().removed
    }

    #[test]
    fn prune_removes_old_rows_but_keeps_what_an_open_ticket_still_needs() {
        let mut w = World::new();
        let r = w.runner("r1", 8);
        let p = w.gated_project("app", "APP");
        let open = reviewed(&mut w, &r, &p);
        let change = w.state.change(&open).unwrap().clone();
        let closed = w.ticket(&p, "gone");
        w.send(Command::CancelTicket {
            ticket: closed.clone(),
        });
        let long_ago = Time::EPOCH;
        w.state.put_gate_result(old_gate(7_001, long_ago));
        w.state.put_verdict(old_verdict(7_002, long_ago));
        w.state.push_spend(spend_row(7_003, None, &p, long_ago));
        w.state
            .push_spend(spend_row(7_004, Some(&closed), &p, long_ago));
        w.state
            .push_spend(spend_row(7_005, Some(&open), &p, long_ago));
        w.state.push_eval_case(eval_case(&closed, &p, long_ago));
        w.state.push_eval_case(eval_case(&open, &p, long_ago));
        let kept_gates = w.state.gate_results().len() - 1;
        let kept_verdicts = w.state.verdicts().len() - 1;
        w.state.take_changes();
        // Everything made so far is now older than every retention span.
        w.pass(Span::from_days(1_000));

        prune(&mut w);

        assert_eq!(
            w.state.gate_results().len(),
            kept_gates,
            "only the stray one went"
        );
        assert!(
            w.state
                .gate_results()
                .iter()
                .any(|g| g.key.tree == change.tree)
        );
        assert_eq!(w.state.verdicts().len(), kept_verdicts);
        assert!(
            w.state
                .verdicts()
                .iter()
                .any(|v| v.carries_to(&change.patch_id))
        );
        let spend: Vec<AttemptId> = w.state.spend().iter().map(|s| s.attempt).collect();
        assert!(
            spend.contains(&AttemptId::new(7_005)),
            "the open ticket's row stays"
        );
        assert!(!spend.contains(&AttemptId::new(7_003)));
        assert!(!spend.contains(&AttemptId::new(7_004)));
        let cases: Vec<&TicketId> = w.state.eval_cases().iter().map(|c| &c.ticket).collect();
        assert_eq!(cases, vec![&open]);
        let gone = removed(&mut w);
        assert!(gone.contains(&EntityRef::GateResult(old_gate(7_001, long_ago).key)));
        assert!(gone.contains(&EntityRef::Verdict(
            tree(7_002),
            PatchId::parse(&hex(7_002)).unwrap(),
            TicketId::parse("APP-1").unwrap(),
        )));
        assert!(gone.contains(&EntityRef::Spend(AttemptId::new(7_003))));
        assert!(gone.contains(&EntityRef::EvalCase(closed, long_ago)));
        assert_eq!(gone.len(), 5, "{gone:?}");
    }

    #[test]
    fn prune_reports_what_it_did_once_and_a_second_prune_changes_nothing() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        w.state.put_gate_result(old_gate(1, Time::EPOCH));
        w.state.take_changes();
        prune(&mut w);
        let first = w.state.take_changes();
        assert_eq!(first.removed.len(), 1);
        let event = first
            .events
            .iter()
            .find(|e| e.kind == "state.pruned")
            .unwrap();
        assert_eq!(event.actor, Actor::Kernel);
        assert_eq!(event.payload["gate_results"], 1);
        prune(&mut w);
        let second = w.state.take_changes();
        assert!(second.removed.is_empty() && second.events.is_empty() && second.touched.is_empty());
        drop(p);
    }

    #[test]
    fn prune_keeps_rows_younger_than_their_retention_and_the_budget_window_even_when_retention_is_shorter()
     {
        let mut policy = Policy::default();
        policy.retention.spend = MIN_RETENTION;
        let mut w = World::with_policy(policy);
        let p = w.project("app", "APP", false);
        w.pass(Span::from_days(30));
        let now = w.now;
        // The budget window is 7 days: a row 3 days old is still part of the open ledger
        // period, one 10 days old is not.
        w.state
            .push_spend(spend_row(1, None, &p, now.minus(Span::from_days(3))));
        w.state
            .push_spend(spend_row(2, None, &p, now.minus(Span::from_days(10))));
        w.state
            .put_gate_result(old_gate(1, now.minus(Span::from_days(29))));
        w.state
            .put_gate_result(old_gate(2, now.minus(Span::from_days(31))));
        prune(&mut w);
        let spend: Vec<AttemptId> = w.state.spend().iter().map(|s| s.attempt).collect();
        assert_eq!(spend, vec![AttemptId::new(1)]);
        let trees: Vec<&TreeHash> = w.state.gate_results().iter().map(|g| &g.key.tree).collect();
        assert_eq!(trees, vec![&tree(1)]);
    }

    #[test]
    fn prune_keeps_the_spend_of_a_run_that_has_not_ended() {
        let mut w = World::new();
        let r = w.runner("r1", 8);
        let p = w.project("app", "APP", false);
        w.ticket(&p, "busy");
        w.tick();
        let a = w.claim(&r).remove(0);
        // A row of the running attempt, with no ticket to keep it, ancient.
        w.state
            .push_spend(spend_row(a.attempt.number(), None, &p, Time::EPOCH));
        w.state.push_spend(spend_row(9_999, None, &p, Time::EPOCH));
        prune(&mut w);
        let spend: Vec<AttemptId> = w.state.spend().iter().map(|s| s.attempt).collect();
        assert_eq!(spend, vec![a.attempt]);
    }

    fn merge_ready_world() -> (World, TicketId, TreeHash) {
        let mut w = World::new();
        let r = w.runner("r1", 8);
        let p = w.gated_project("app", "APP");
        let t = w.ticket(&p, "merge me");
        let a = w.play_until(&r, "merge");
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, report);
        let tree = w
            .state
            .effects()
            .values()
            .find_map(|e| {
                if let EffectKind::ForgeMerge(m) = &e.kind {
                    Some(m.tree().clone())
                } else {
                    None
                }
            })
            .unwrap();
        (w, t, tree)
    }

    #[test]
    fn prune_keeps_the_evidence_of_a_merge_that_is_not_applied_yet_and_drops_it_after() {
        let (mut w, _t, tree) = merge_ready_world();
        w.pass(Span::from_days(1_000));
        prune(&mut w);
        assert!(w.state.gate_results().iter().any(|g| g.key.tree == tree));
        assert!(w.state.verdicts().iter().any(|v| v.tree == tree));
        // The invariant on merges still holds (World::send checked it), and now the forge
        // answers: the merge is applied and its evidence may go.
        w.settle_effects();
        w.settle_effects();
        assert!(
            w.state
                .effects()
                .values()
                .filter(|e| matches!(e.kind, EffectKind::ForgeMerge(_)))
                .all(|e| e.state == EffectState::Applied)
        );
        w.pass(Span::from_days(1_000));
        prune(&mut w);
        assert!(w.state.verdicts().iter().all(|v| v.tree != tree));
        // The merged tree is main now: its gate results are the base the next change is
        // compared with, so they stay until main moves on.
        let project = w.state.projects().keys().next().unwrap().clone();
        assert!(w.state.gate_results().iter().any(|g| g.key.tree == tree));
        move_main(&mut w, &project, 9_999);
        prune(&mut w);
        assert!(w.state.gate_results().iter().all(|g| g.key.tree != tree));
    }

    #[test]
    fn the_rows_prune_names_as_removed_are_exactly_the_difference_for_a_store() {
        let (mut w, _t, _tree) = merge_ready_world();
        w.settle_effects();
        w.state.take_changes();
        let before = w.state.clone();
        w.pass(Span::from_days(1_000));
        prune(&mut w);
        let changes = w.state.take_changes();
        let mut shadow = State::default();
        for what in before.entity_refs() {
            if let Some(row) = before.entity(&what) {
                shadow.restore(row);
            }
        }
        for gone in &changes.removed {
            shadow.forget(gone);
        }
        shadow.set_clock(w.state.clock());
        assert_eq!(shadow, w.state);
        assert!(!changes.removed.is_empty());
    }

    fn history() -> State {
        let (mut w, _t, _tree) = merge_ready_world();
        w.settle_effects();
        w.pass(Span::from_days(1_000));
        prune(&mut w);
        w.state
    }

    #[test]
    fn prune_gives_the_same_state_for_the_same_commands() {
        assert_eq!(
            serde_json::to_string(&history()).unwrap(),
            serde_json::to_string(&history()).unwrap()
        );
    }

    #[test]
    fn retention_spans_are_validated() {
        let ok = Policy::default();
        assert!(ok.validate().is_empty());
        let mut p = Policy::default();
        p.retention.verdicts = Span::from_hours(23);
        p.retention.gate_results = MAX_RETENTION.plus(Span::from_days(1));
        p.retention.eval_cases = Span::ZERO;
        let paths: Vec<String> = p.validate().into_iter().map(|x| x.path).collect();
        for path in [
            "retention.verdicts",
            "retention.gate_results",
            "retention.eval_cases",
        ] {
            assert!(paths.contains(&path.to_string()), "{paths:?}");
        }
        let mut p = Policy::default();
        p.retention.spend = p.budget.window.minus(Span::from_days(1));
        let found = p.validate();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].path, "retention.spend");
    }

    // ------------------------------------------------------------ the default answer

    #[test]
    fn a_default_answer_is_logged_with_the_system_as_actor_and_a_persons_answer_with_the_person() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        let asker = w.ticket(&p, "waits for the answer");
        let ask = |w: &mut World, deadline: Option<Time>| {
            let mut q =
                NewTicket::change(p.clone(), &format!("which {}", w.now.millis()), Vec::new());
            q.kind = NewKind::Question {
                options: vec!["a".into(), "b".into()],
                recommended: 0,
                deadline,
                reversible: true,
                asked_by: Some(asker.clone()),
            };
            w.create(q)
        };
        let deadline = w.now.plus(Span::from_hours(1));
        let by_default = ask(&mut w, Some(deadline));
        w.pass(Span::from_hours(2));
        w.state.take_changes();
        w.tick();
        let answered = |w: &mut World, q: &TicketId| -> Actor {
            let events = w.state.take_changes().events;
            events
                .into_iter()
                .find(|e| {
                    e.kind == EventKind::TicketAnswered.as_str()
                        && e.stream == format!("ticket/{q}")
                })
                .unwrap()
                .actor
        };
        assert_eq!(answered(&mut w, &by_default), Actor::Kernel);

        let by_person = ask(&mut w, None);
        w.state.take_changes();
        w.send(Command::AnswerQuestion {
            ticket: by_person.clone(),
            choice: 1,
            note: String::new(),
        });
        assert_eq!(answered(&mut w, &by_person), Actor::Person);
    }

    // ------------------------------------------------------------------ main moves

    fn main_of(w: &World, p: &ProjectId) -> Option<CommitSha> {
        w.state.project(p).unwrap().main.clone()
    }

    fn move_main(w: &mut World, p: &ProjectId, n: u64) {
        let reply = w.send(Command::MainMoved {
            project: p.clone(),
            sha: sha(n),
            tree: tree(n + 100),
        });
        assert_eq!(reply, Reply::Done);
    }

    #[test]
    fn main_does_not_go_back_to_a_commit_it_was_before_unless_the_forge_says_so_twice() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        for n in [1, 2, 3] {
            move_main(&mut w, &p, n);
        }
        w.state.take_changes();

        move_main(&mut w, &p, 1);
        assert_eq!(
            main_of(&w, &p),
            Some(sha(3)),
            "a late answer does not undo main"
        );
        assert!(event_kinds(&mut w).contains(&"project.main_stale".to_string()));

        move_main(&mut w, &p, 1);
        assert_eq!(
            main_of(&w, &p),
            Some(sha(1)),
            "said twice in a row: the forge is there"
        );
        assert_eq!(w.state.project(&p).unwrap().main_tree, Some(tree(101)));
    }

    #[test]
    fn a_new_commit_in_between_clears_the_doubt_and_the_same_commit_again_changes_nothing() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        for n in [1, 2] {
            move_main(&mut w, &p, n);
        }
        move_main(&mut w, &p, 1);
        move_main(&mut w, &p, 3);
        assert_eq!(main_of(&w, &p), Some(sha(3)));
        move_main(&mut w, &p, 1);
        assert_eq!(
            main_of(&w, &p),
            Some(sha(3)),
            "the earlier doubt did not carry over"
        );

        w.state.take_changes();
        move_main(&mut w, &p, 3);
        move_main(&mut w, &p, 3);
        let changes = w.state.take_changes();
        assert!(
            changes.touched.is_empty() || changes.touched == vec![EntityRef::Project(p.clone())],
            "{changes:?}"
        );
        assert_eq!(main_of(&w, &p), Some(sha(3)));
    }

    #[test]
    fn a_late_report_of_the_commit_before_our_own_merge_does_not_undo_the_merge() {
        let mut w = World::new();
        let r = w.runner("r1", 8);
        let p = w.gated_project("app", "APP");
        move_main(&mut w, &p, 1);
        let t = w.ticket(&p, "merge me");
        w.run_to_quiet(&r, 60);
        let merged = w.state.ticket(&t).unwrap().merged_commit.clone().unwrap();
        assert_eq!(main_of(&w, &p), Some(merged.clone()));
        move_main(&mut w, &p, 1);
        assert_eq!(
            main_of(&w, &p),
            Some(merged),
            "main stays where the merge put it"
        );
    }

    // --------------------------------------------------------- a step too heavy for all

    fn open_problems(w: &World) -> Vec<&crate::model::infra::Incident> {
        w.state
            .incidents()
            .values()
            .filter(|i| i.is_open() && i.kind == IncidentKind::Environment)
            .collect()
    }

    #[test]
    fn a_step_heavier_than_any_runner_can_take_opens_one_incident_in_plain_words() {
        let mut w = World::new();
        // An agent step weighs 2; this runner has room for 1, however idle.
        let small = w.runner("small", 1);
        let p = w.project("app", "APP", false);
        let t = w.ticket(&p, "too big for the worker");
        w.ticks(10);
        assert!(w.claim(&small).is_empty(), "it cannot be given to anyone");
        let found = open_problems(&w);
        assert_eq!(found.len(), 1, "one incident, however many ticks");
        let incident = found[0];
        assert!(
            incident.summary.contains("room for 2"),
            "{}",
            incident.summary
        );
        assert!(
            incident.summary.contains("room for 1"),
            "{}",
            incident.summary
        );
        assert!(
            incident.summary.contains(&t.to_string()),
            "{}",
            incident.summary
        );
        for banned in ["runner", "weight", "capacity", "step"] {
            assert!(!incident.summary.contains(banned), "{}", incident.summary);
        }
        assert_eq!(
            incident.count, 1,
            "an open incident is not bumped every tick"
        );

        // A bigger worker joins: the work goes out.
        let big = w.runner("big", 4);
        w.tick();
        assert_eq!(w.claim(&big).len(), 1);
    }

    #[test]
    fn a_step_that_fits_a_runner_or_has_no_runner_at_all_opens_no_such_incident() {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        w.ticket(&p, "nobody to run it");
        w.ticks(10);
        assert!(
            open_problems(&w).is_empty(),
            "no runner is a different problem"
        );
        w.runner("fits", 2);
        w.ticks(10);
        assert!(open_problems(&w).is_empty());
    }

    #[test]
    fn a_project_is_stopped_only_when_its_work_is_finished_and_comes_back_with_its_history() {
        let mut w = World::new();
        let p = add_project(&mut w, "app", "APP", &format!("{WEB}{HOURLY}"));
        let ticket = w.ticket(&p, "add a page");
        let remove = Command::RemoveProject { project: p.clone() };
        assert!(matches!(w.send(remove.clone()), Reply::Refused(_)));
        w.send(Command::CancelTicket {
            ticket: ticket.clone(),
        });
        assert_eq!(w.send(remove.clone()), Reply::Done);
        assert!(w.state.active_project(&p).is_none());
        assert!(w.state.services().is_empty() && w.state.schedules().is_empty());
        assert!(w.state.ticket(&ticket).is_some(), "the history stays");
        assert!(matches!(w.send(remove), Reply::Refused(_)));
        let new = NewTicket::change(p.clone(), "more", vec![]);
        assert!(matches!(
            w.send(Command::CreateTicket(Box::new(new))),
            Reply::Refused(_)
        ));
        add_project(&mut w, "app", "APP", "");
        assert!(w.state.active_project(&p).is_some());
        assert_ne!(w.ticket(&p, "after"), ticket);
    }
}
