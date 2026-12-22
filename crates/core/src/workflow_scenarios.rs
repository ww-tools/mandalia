//! The other first-class workflows on the same engine (spec 04 sections 2, 10, 11, 12; spec 03
//! section 6): the task pipeline, project pipelines with approvals and artifacts, schedules,
//! services, workspace garbage collection and the backlog import. Every command is followed
//! by a check of all invariants (`World::send`).

#[cfg(test)]
mod tests {
    use crate::command::{
        Assignment, Command, NewKind, NewProject, NewTicket, OutputFile, PROBE_COMMANDS,
        PROBE_LINES, ProbeAnswer, ProbeRow, Refusal, RefusalCode, Reply, Report, Work,
    };
    use crate::manifest::Manifest;
    use crate::model::effect::{EffectKind, EffectResult};
    use crate::model::infra::IncidentKind;
    use crate::model::run::{RunState, StepState, Trigger};
    use crate::model::service::ServiceHealth;
    use crate::model::ticket::TicketState;
    use crate::output::{AgentClaim, AgentOutput, PerformOutput};
    use crate::policy::Policy;
    use crate::sim::event_kinds;
    use crate::sim::*;
    use crate::time::{Money, Span};
    use crate::types::{
        BlobHash, CommitSha, ForgeId, PipelineRef, ProjectId, ProjectKey, RunId, RunnerId,
        ScheduleId, ServiceId, StepId, TicketId, TreeHash,
    };

    const PIPELINES: &str = r#"
schema = 1
key = "APP"
default_branch = "main"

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
"#;

    fn schedule_manifest(cron: &str, overlap: &str, catch_up: &str, start: &str) -> String {
        format!(
            r#"
schema = 1
key = "APP"
default_branch = "main"

[[pipeline]]
id = "scan"

  [[pipeline.step]]
  id = "run"
  executor = "command"
  run = "scan"

[[schedule]]
id = "hourly"
cron = "{cron}"
start = {start}
overlap = "{overlap}"
catch_up = "{catch_up}"
"#
        )
    }

    const SERVICE: &str = r#"
schema = 1
key = "APP"
default_branch = "main"

[[service]]
id = "web"
run = "serve"
health = { http = "/up", interval_s = 10 }
restart = { max_per_hour = 2 }
auto_deploy = AUTO
"#;

    fn project_with(w: &mut World, toml: &str) -> ProjectId {
        let project = ProjectId::parse("app").unwrap();
        let reply = w.send(Command::AddProject(Box::new(NewProject {
            id: project.clone(),
            key: ProjectKey::parse("APP").unwrap(),
            name: "app".to_string(),
            forge: ForgeId::parse("local").unwrap(),
            remote: None,
            default_branch: None,
            kernel_project: false,
            folder: None,
            manifest: Some(Manifest::parse(toml).unwrap()),
        })));
        assert_eq!(reply, Reply::Done);
        project
    }

    fn refusal(reply: &Reply) -> RefusalCode {
        let Reply::Refused(Refusal { code, .. }) = reply else {
            panic!("expected a refusal, got {reply:?}");
        };
        *code
    }

    fn tick_at(w: &mut World, span: Span) {
        w.pass(span);
        w.send(Command::Tick);
    }

    fn runs_of(w: &World) -> Vec<RunId> {
        w.state.runs().keys().copied().collect()
    }

    fn effects(w: &World) -> Vec<EffectKind> {
        w.state.effects().values().map(|e| e.kind.clone()).collect()
    }

    fn step_named(w: &World, run: &RunId, name: &str) -> StepId {
        let run = w.state.run(run).unwrap();
        *run.steps
            .iter()
            .find(|s| w.state.step(s).unwrap().name.as_str() == name)
            .unwrap()
    }

    fn command_ok(outputs: Vec<OutputFile>) -> Report {
        Report::Command {
            exit_code: 0,
            outputs,
        }
    }

    fn start_pipeline(w: &mut World, project: &ProjectId, id: &str) -> RunId {
        let reply = w.send(Command::StartRun {
            project: project.clone(),
            pipeline: PipelineRef::parse(id).unwrap(),
        });
        let Reply::RunStarted(run) = reply else {
            panic!("expected a run, got {reply:?}");
        };
        run
    }

    // ------------------------------------------------------------------ pipelines

    #[test]
    fn m8_a_three_step_pipeline_waits_for_its_approval_and_hands_an_artifact_on() {
        let mut w = World::new();
        let r = w.runner("r1", 4);
        let p = project_with(&mut w, PIPELINES);
        let run = start_pipeline(&mut w, &p, "release");
        let (make, sign, file) = (
            step_named(&w, &run, "make"),
            step_named(&w, &run, "sign"),
            step_named(&w, &run, "file"),
        );
        assert_eq!(w.state.step(&make).unwrap().state, StepState::Ready);
        assert_eq!(w.state.step(&sign).unwrap().state, StepState::Pending);
        assert_eq!(w.state.step(&file).unwrap().state, StepState::Pending);
        // The file step needs the producer of its input as well as `sign`.
        assert!(w.state.step(&file).unwrap().needs.contains(&make));

        let first = w.next_work(&r);
        assert_eq!(kind_of(&first), "command");
        let blob = BlobHash::of(b"the report");
        let outputs = vec![OutputFile {
            name: "report.txt".to_string(),
            blob: blob.clone(),
        }];
        w.report(&r, first.attempt, command_ok(outputs));
        assert_eq!(w.state.step(&make).unwrap().state, StepState::Succeeded);
        w.tick();
        assert_eq!(
            w.state.step(&sign).unwrap().state,
            StepState::Running,
            "the approval waits for a person"
        );
        assert!(w.claim(&r).is_empty(), "nothing runs before the approval");
        assert_eq!(w.state.step(&file).unwrap().state, StepState::Pending);

        assert_eq!(
            w.send(Command::Approve {
                step: sign,
                approved: true
            }),
            Reply::Done
        );
        assert_eq!(w.state.step(&file).unwrap().state, StepState::Ready);
        let last = w.next_work(&r);
        let Work::Agent(agent) = &last.work else {
            panic!("an agent step was expected");
        };
        assert_eq!(
            agent.brief.inputs,
            vec![OutputFile {
                name: "report.txt".to_string(),
                blob
            }],
            "the artifact is handed on by name"
        );
        let report = w.ok_report(&last.work, Money::ZERO);
        w.report(&r, last.attempt, report);
        assert_eq!(w.state.run(&run).unwrap().state, RunState::Succeeded);
    }

    #[test]
    fn m8_an_approval_nobody_answers_applies_its_default_at_the_deadline() {
        for (default, expected) in [(true, RunState::Succeeded), (false, RunState::Failed)] {
            let toml = format!(
                "schema = 1\nkey = \"APP\"\n[[pipeline]]\nid = \"gate\"\n  [[pipeline.step]]\n  id = \"ask\"\n  executor = \"approval\"\n  default_approved = {default}\n  deadline_hours = 2\n"
            );
            let mut w = World::new();
            let p = project_with(&mut w, &toml);
            let run = start_pipeline(&mut w, &p, "gate");
            w.tick();
            let ask = step_named(&w, &run, "ask");
            assert_eq!(w.state.step(&ask).unwrap().state, StepState::Running);
            tick_at(&mut w, Span::from_hours(1));
            assert_eq!(w.state.run(&run).unwrap().state, RunState::Running);
            tick_at(&mut w, Span::from_hours(1));
            assert_eq!(w.state.run(&run).unwrap().state, expected);
        }
    }

    #[test]
    fn m8_a_step_that_fails_after_its_retries_fails_the_run_and_skips_what_waits_for_it() {
        let mut w = World::new();
        let r = w.runner("r1", 4);
        let p = project_with(&mut w, PIPELINES);
        let run = start_pipeline(&mut w, &p, "lonely");
        let park_at = w.state.policy().escalation.park_at;
        for _ in 0..park_at {
            let a = w.next_work(&r);
            w.report(
                &r,
                a.attempt,
                Report::Command {
                    exit_code: 1,
                    outputs: Vec::new(),
                },
            );
        }
        let (first, second) = (
            step_named(&w, &run, "first"),
            step_named(&w, &run, "second"),
        );
        assert_eq!(w.state.step(&first).unwrap().state, StepState::Failed);
        assert_eq!(w.state.step(&second).unwrap().state, StepState::Skipped);
        assert_eq!(w.state.run(&run).unwrap().state, RunState::Failed);
        assert_eq!(
            w.state.step(&first).unwrap().attempts.len(),
            park_at as usize
        );
    }

    #[test]
    fn m8_a_step_is_not_ready_before_the_step_that_produces_its_input_succeeded() {
        let mut w = World::new();
        let r = w.runner("r1", 4);
        let p = project_with(&mut w, PIPELINES);
        let run = start_pipeline(&mut w, &p, "release");
        let a = w.next_work(&r);
        // A failed attempt of the producer does not make the consumer ready.
        w.report(
            &r,
            a.attempt,
            Report::Command {
                exit_code: 2,
                outputs: Vec::new(),
            },
        );
        let file = step_named(&w, &run, "file");
        assert_eq!(w.state.step(&file).unwrap().state, StepState::Pending);
        assert_eq!(
            w.state.step(&step_named(&w, &run, "make")).unwrap().state,
            StepState::Ready,
            "the producer is tried again"
        );
    }

    // ------------------------------------------------------------------ tasks

    fn task_with(w: &mut World, p: &ProjectId, artifact: &str, review: bool) -> TicketId {
        let mut new = NewTicket::change(p.clone(), "look into it", Vec::new());
        new.kind = NewKind::Task {
            artifact: artifact.to_string(),
            review,
        };
        w.create(new)
    }

    #[test]
    fn inv5_a_task_is_done_only_with_a_published_artifact() {
        let mut w = World::new();
        let r = w.runner("r1", 4);
        let p = w.project("app", "APP", false);
        let t = task_with(&mut w, &p, "notes.md", false);

        // A result that names no file is refused and the task is not done.
        let a = w.next_work(&r);
        assert_eq!(kind_of(&a), "perform");
        let empty = PerformOutput {
            claim: AgentClaim::Done,
            summary: "done".into(),
            plain_summary: "done".into(),
            artifacts: Vec::new(),
            questions: Vec::new(),
            discovered: Vec::new(),
        };
        w.report(
            &r,
            a.attempt,
            agent_report(Some(AgentOutput::Perform(empty.clone())), None),
        );
        assert_ne!(w.state.ticket(&t).unwrap().state, TicketState::Done);
        assert!(w.state.ticket(&t).unwrap().artifacts.is_empty());

        // A file named but never stored is refused as well.
        let a = w.next_work(&r);
        let unstored = PerformOutput {
            artifacts: vec!["notes.md".to_string()],
            ..empty
        };
        w.report(
            &r,
            a.attempt,
            agent_report(Some(AgentOutput::Perform(unstored)), None),
        );
        assert_ne!(w.state.ticket(&t).unwrap().state, TicketState::Done);

        // A stored file is published, and only then is the ticket done.
        let a = w.next_work(&r);
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, report);
        assert_ne!(
            w.state.ticket(&t).unwrap().state,
            TicketState::Done,
            "the publish step runs on the next tick"
        );
        w.tick();
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.artifacts, vec!["notes.md".to_string()]);
        assert_eq!(w.state.artifacts().len(), 1);
    }

    #[test]
    fn inv5_a_reviewed_task_is_read_by_a_reviewer_and_redone_on_a_blocking_finding() {
        let mut w = World::new();
        let r = w.runner("r1", 4);
        let p = w.project("app", "APP", false);
        let t = task_with(&mut w, &p, "notes.md", true);

        let a = w.next_work(&r);
        assert_eq!(kind_of(&a), "perform");
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, report);
        let a = w.next_work(&r);
        assert_eq!(kind_of(&a), "review");
        let Work::Agent(review) = &a.work else {
            panic!("a reviewer was expected");
        };
        assert!(review.workspace.is_none(), "a task has no branch to read");
        assert_eq!(review.brief.inputs.len(), 1, "the reviewer reads the file");
        w.report(
            &r,
            a.attempt,
            review_report(vec![finding(
                "the notes miss the second option",
                "see notes.md",
            )]),
        );
        assert_ne!(w.state.ticket(&t).unwrap().state, TicketState::Done);

        let a = w.next_work(&r);
        assert_eq!(kind_of(&a), "perform", "the worker does the task again");
        let Work::Agent(again) = &a.work else {
            panic!("an agent step was expected");
        };
        assert_eq!(again.brief.previous_findings.len(), 1);
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(&r, a.attempt, report);
        let a = w.next_work(&r);
        assert_eq!(kind_of(&a), "review");
        w.report(&r, a.attempt, review_report(Vec::new()));
        w.tick();
        let ticket = w.state.ticket(&t).unwrap();
        assert_eq!(ticket.state, TicketState::Done);
        assert_eq!(ticket.artifacts, vec!["notes.md".to_string()]);
    }

    // ------------------------------------------------------------------ schedules

    const HOURLY: &str = "0 * * * *";

    fn scheduled(w: &mut World, overlap: &str, catch_up: &str) -> (ProjectId, RunnerId) {
        let r = w.runner("r1", 4);
        let toml = schedule_manifest(HOURLY, overlap, catch_up, "{ pipeline = \"scan\" }");
        (project_with(w, &toml), r)
    }

    fn finish_all(w: &mut World, r: &RunnerId) {
        for a in w.claim(r) {
            let report = w.ok_report(&a.work, Money::ZERO);
            w.report(r, a.attempt, report);
        }
    }

    #[test]
    fn m8_a_schedule_fires_skips_an_overlap_and_catches_up_one_missed_run() {
        let mut w = World::new();
        let (_, r) = scheduled(&mut w, "skip", "one");
        w.state.take_changes();
        tick_at(&mut w, Span::from_hours(1));
        assert_eq!(runs_of(&w).len(), 1, "it fires on the hour");
        let run = w.state.run(&runs_of(&w)[0]).unwrap();
        assert_eq!(
            run.trigger,
            Trigger::Schedule(ScheduleId::parse("hourly").unwrap())
        );
        assert!(event_kinds(&mut w).contains(&"schedule.fired".to_string()));

        // The run still goes when the next hour comes: that firing is skipped.
        tick_at(&mut w, Span::from_hours(1));
        assert_eq!(runs_of(&w).len(), 1);
        assert!(event_kinds(&mut w).contains(&"schedule.skipped".to_string()));

        finish_all(&mut w, &r);
        assert!(
            w.state
                .runs()
                .values()
                .all(|r| r.state == RunState::Succeeded)
        );

        // The kernel was away for three and a half hours: three firings were missed, and
        // one run stands for all of them.
        tick_at(&mut w, Span::from_minutes(210));
        assert_eq!(runs_of(&w).len(), 2);
        assert!(event_kinds(&mut w).contains(&"schedule.caught_up".to_string()));
        let schedule = w
            .state
            .schedule(&ScheduleId::parse("hourly").unwrap())
            .unwrap();
        assert!(
            schedule.next_due.unwrap() > w.now,
            "the next firing is in the future"
        );
        tick_at(&mut w, Span::from_minutes(1));
        assert_eq!(runs_of(&w).len(), 2, "nothing more is owed");
    }

    #[test]
    fn m8_catch_up_none_drops_the_firings_missed_while_the_kernel_was_down() {
        let mut w = World::new();
        scheduled(&mut w, "skip", "none");
        tick_at(&mut w, Span::from_minutes(210));
        assert!(runs_of(&w).is_empty());
        // The next firing on time still fires.
        tick_at(&mut w, Span::from_minutes(30));
        assert_eq!(runs_of(&w).len(), 1);
    }

    #[test]
    fn m8_overlap_queue_starts_one_run_when_the_last_one_ends() {
        let mut w = World::new();
        let (_, r) = scheduled(&mut w, "queue", "none");
        tick_at(&mut w, Span::from_hours(1));
        tick_at(&mut w, Span::from_hours(1));
        tick_at(&mut w, Span::from_hours(1));
        assert_eq!(
            runs_of(&w).len(),
            1,
            "two firings wait behind the first run"
        );
        finish_all(&mut w, &r);
        w.tick();
        assert_eq!(runs_of(&w).len(), 2, "one queued firing starts, not two");
        finish_all(&mut w, &r);
        w.tick();
        assert_eq!(runs_of(&w).len(), 2);
    }

    #[test]
    fn m8_a_disabled_schedule_does_not_fire_and_enabling_it_does_not_catch_up() {
        let mut w = World::new();
        scheduled(&mut w, "skip", "one");
        let id = ScheduleId::parse("hourly").unwrap();
        assert_eq!(
            w.send(Command::SetSchedule {
                id: id.clone(),
                enabled: false
            }),
            Reply::Done
        );
        tick_at(&mut w, Span::from_hours(5));
        assert!(runs_of(&w).is_empty());
        w.send(Command::SetSchedule { id, enabled: true });
        w.tick();
        assert!(runs_of(&w).is_empty(), "the hours it was off are not owed");
        tick_at(&mut w, Span::from_hours(1));
        assert_eq!(runs_of(&w).len(), 1);
        assert_eq!(
            refusal(&w.send(Command::SetSchedule {
                id: ScheduleId::parse("nope").unwrap(),
                enabled: true
            })),
            RefusalCode::UnknownSchedule
        );
    }

    #[test]
    fn m8_a_schedule_can_file_a_ticket_and_does_not_file_it_twice() {
        let mut w = World::new();
        w.runner("r1", 4);
        let start = "{ ticket = { title = \"Rotate the logs\", body = \"Do it.\", commands = [\"true\"] } }";
        let toml = schedule_manifest(HOURLY, "skip", "none", start);
        project_with(&mut w, &toml);
        tick_at(&mut w, Span::from_hours(1));
        assert_eq!(w.state.tickets().len(), 1);
        tick_at(&mut w, Span::from_hours(1));
        assert_eq!(w.state.tickets().len(), 1, "the open ticket is still there");
    }

    // ------------------------------------------------------------------ services

    fn service_world(auto_deploy: bool) -> (World, ServiceId, ProjectId) {
        let mut w = World::new();
        let p = project_with(&mut w, &SERVICE.replace("AUTO", &auto_deploy.to_string()));
        (w, ServiceId::parse("web").unwrap(), p)
    }

    fn observe(w: &mut World, id: &ServiceId, healthy: bool, commit: Option<CommitSha>) {
        assert_eq!(
            w.send(Command::ServiceObserved {
                service: id.clone(),
                healthy,
                commit
            }),
            Reply::Done
        );
    }

    fn enable(w: &mut World, id: &ServiceId) {
        w.send(Command::SetService {
            id: id.clone(),
            enabled: true,
        });
    }

    fn starts(w: &World) -> usize {
        effects(w)
            .iter()
            .filter(|e| matches!(e, EffectKind::ServiceStart { .. }))
            .count()
    }

    fn stops(w: &World) -> Vec<Option<CommitSha>> {
        effects(w)
            .into_iter()
            .filter_map(|e| {
                if let EffectKind::ServiceStop { commit, .. } = e {
                    Some(commit)
                } else {
                    None
                }
            })
            .collect()
    }

    fn broken_incidents(w: &World) -> usize {
        w.state
            .incidents()
            .values()
            .filter(|i| i.kind == IncidentKind::ServiceBroken)
            .count()
    }

    #[test]
    fn m8_a_service_is_started_killed_restarted_within_its_cap_then_broken_with_one_incident() {
        let (mut w, id, _) = service_world(false);
        w.ticks(3);
        assert_eq!(starts(&w), 0, "a service nobody enabled is never started");
        enable(&mut w, &id);
        w.tick();
        assert_eq!(starts(&w), 1);
        w.tick();
        assert_eq!(starts(&w), 1, "one instance is enough");
        observe(&mut w, &id, true, None);
        assert_eq!(w.state.service(&id).unwrap().health, ServiceHealth::Healthy);

        // Killed: two unhealthy checks in a row restart it, twice an hour at most.
        for restart in 1..=2 {
            observe(&mut w, &id, false, None);
            w.tick();
            assert_eq!(starts(&w), restart, "one bad check is not enough");
            observe(&mut w, &id, false, None);
            w.tick();
            assert_eq!(starts(&w), 1 + restart);
            assert_eq!(
                w.state.service(&id).unwrap().health,
                ServiceHealth::Starting
            );
        }
        assert_eq!(broken_incidents(&w), 0);
        observe(&mut w, &id, false, None);
        observe(&mut w, &id, false, None);
        w.tick();
        assert_eq!(w.state.service(&id).unwrap().health, ServiceHealth::Broken);
        assert_eq!(starts(&w), 3, "past the cap nothing restarts");
        assert_eq!(broken_incidents(&w), 1);
        assert_eq!(stops(&w), vec![None]);
        w.ticks(5);
        assert_eq!(starts(&w), 3);
        assert_eq!(broken_incidents(&w), 1, "one incident, not one per tick");

        // A person enabling it again gives it a fresh start.
        enable(&mut w, &id);
        w.tick();
        assert_eq!(starts(&w), 4);
    }

    #[test]
    fn m8_restarts_older_than_an_hour_do_not_count_against_the_cap() {
        let (mut w, id, _) = service_world(false);
        enable(&mut w, &id);
        w.tick();
        for _ in 0..4 {
            observe(&mut w, &id, false, None);
            observe(&mut w, &id, false, None);
            w.tick();
            tick_at(&mut w, Span::from_minutes(40));
        }
        assert_eq!(starts(&w), 5, "four restarts, two an hour");
        assert_eq!(broken_incidents(&w), 0);
    }

    #[test]
    fn m8_disabling_a_service_stops_its_instances() {
        let (mut w, id, _) = service_world(false);
        enable(&mut w, &id);
        w.tick();
        w.send(Command::SetService {
            id: id.clone(),
            enabled: false,
        });
        w.tick();
        assert_eq!(stops(&w), vec![None]);
        assert_eq!(w.state.service(&id).unwrap().health, ServiceHealth::Stopped);
        w.ticks(3);
        assert_eq!(starts(&w), 1);
        assert_eq!(stops(&w).len(), 1);
    }

    fn sha(n: u64) -> CommitSha {
        CommitSha::parse(&hex(n)).unwrap()
    }

    fn move_main(w: &mut World, p: &ProjectId, n: u64) {
        w.send(Command::MainMoved {
            project: p.clone(),
            sha: sha(n),
            tree: TreeHash::parse(&hex(n + 100)).unwrap(),
        });
    }

    #[test]
    fn m8_auto_deploy_stops_the_old_instance_only_once_the_new_one_is_healthy() {
        let (mut w, id, p) = service_world(true);
        move_main(&mut w, &p, 1);
        enable(&mut w, &id);
        w.tick();
        observe(&mut w, &id, true, None);
        move_main(&mut w, &p, 2);
        w.tick();
        assert_eq!(starts(&w), 2, "the new version starts beside the old one");
        assert!(stops(&w).is_empty(), "the old one runs on");
        observe(&mut w, &id, false, Some(sha(2)));
        w.tick();
        assert!(
            stops(&w).is_empty(),
            "one bad check of the new one is not enough"
        );
        observe(&mut w, &id, true, Some(sha(2)));
        assert_eq!(stops(&w), vec![Some(sha(1))], "now the old one stops");
        let service = w.state.service(&id).unwrap();
        assert_eq!(service.instance.as_ref().unwrap().commit, Some(sha(2)));
        assert!(service.next.is_none());
    }

    #[test]
    fn m8_a_new_version_that_never_gets_healthy_is_stopped_and_not_tried_again() {
        let (mut w, id, p) = service_world(true);
        move_main(&mut w, &p, 1);
        enable(&mut w, &id);
        w.tick();
        observe(&mut w, &id, true, None);
        move_main(&mut w, &p, 2);
        w.tick();
        observe(&mut w, &id, false, Some(sha(2)));
        observe(&mut w, &id, false, Some(sha(2)));
        w.tick();
        assert_eq!(
            stops(&w),
            vec![Some(sha(2))],
            "the new one goes, the old one stays"
        );
        assert_eq!(broken_incidents(&w), 1);
        w.ticks(3);
        assert_eq!(starts(&w), 2, "the same commit is not deployed again");
        move_main(&mut w, &p, 3);
        w.tick();
        assert_eq!(starts(&w), 3, "a newer one is tried");
        // The old instance never stopped being the current one.
        let service = w.state.service(&id).unwrap();
        assert_eq!(service.instance.as_ref().unwrap().commit, Some(sha(1)));
    }

    #[test]
    fn m8_a_start_the_adapter_could_not_make_counts_as_an_unhealthy_check() {
        let (mut w, id, _) = service_world(false);
        enable(&mut w, &id);
        w.tick();
        let effect = *w.state.effects().keys().next().unwrap();
        w.send(Command::EffectDone {
            effect,
            result: EffectResult::Failed("no such image".to_string()),
        });
        assert_eq!(
            w.state
                .service(&id)
                .unwrap()
                .instance
                .as_ref()
                .unwrap()
                .failed_checks,
            1
        );
    }

    // ------------------------------------------------------------------ garbage

    fn removals(w: &World) -> Vec<(TicketId, bool)> {
        effects(w)
            .into_iter()
            .filter_map(|e| {
                if let EffectKind::WorkspaceRemove {
                    ticket, salvage, ..
                } = e
                {
                    Some((ticket, salvage))
                } else {
                    None
                }
            })
            .collect()
    }

    /// A ticket whose builder committed and whose verify step is now running.
    fn mid_attempt(w: &mut World, p: &ProjectId, r: &RunnerId, title: &str) -> TicketId {
        let t = w.ticket(p, title);
        let a = w.next_work(r);
        let report = w.ok_report(&a.work, Money::ZERO);
        w.report(r, a.attempt, report);
        let verify = w.next_work(r);
        assert_eq!(kind_of(&verify), "verify");
        t
    }

    #[test]
    fn r10_cancelling_mid_attempt_removes_the_workspace_after_the_grace_period_with_salvage() {
        let mut w = World::new();
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 4);
        let t = mid_attempt(&mut w, &p, &r, "has commits");
        // A second ticket is cancelled while its builder runs: nothing was reported, so only
        // the folder itself knows whether it holds commits.
        let bare = w.ticket(&p, "nothing reported");
        let lease = w.next_work(&r);
        assert_eq!(lease.ticket.as_ref(), Some(&bare));
        w.send(Command::CancelTicket { ticket: t.clone() });
        w.send(Command::CancelTicket {
            ticket: bare.clone(),
        });
        assert!(w.state.attempts().values().all(|a| !a.is_live()));

        let grace = w.state.policy().workspace_grace;
        w.ticks(3);
        tick_at(&mut w, grace.minus(Span::from_minutes(5)));
        assert!(
            removals(&w).is_empty(),
            "nothing is removed before the grace period ends"
        );
        tick_at(&mut w, Span::from_minutes(10));
        let mut found = removals(&w);
        found.sort();
        let mut expected = vec![(t.clone(), true), (bare, true)];
        expected.sort();
        assert_eq!(
            found, expected,
            "every unfinished folder is looked through for commits"
        );
        w.ticks(3);
        assert_eq!(removals(&w).len(), 2, "one removal each");

        // The runner could not remove one: it is asked again after the backoff, and a
        // removal that worked is forgotten.
        let failing = *w
            .state
            .effects()
            .iter()
            .find(|(_, e)| {
                matches!(&e.kind, EffectKind::WorkspaceRemove { ticket, .. } if ticket == &t)
            })
            .unwrap()
            .0;
        w.send(Command::EffectDone {
            effect: failing,
            result: EffectResult::Failed("busy".to_string()),
        });
        w.tick();
        assert_eq!(removals(&w).len(), 2, "not at once");
        let backoff = w.state.policy().backoff.base;
        tick_at(&mut w, backoff);
        assert_eq!(removals(&w).len(), 3);
        w.settle_effects();
        assert!(w.state.meta().workspaces.is_empty());
        w.ticks(3);
        assert_eq!(removals(&w).len(), 3);
    }

    #[test]
    fn r10_a_workspace_of_a_ticket_that_is_still_wanted_is_kept() {
        let mut w = World::new();
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 4);
        let t = mid_attempt(&mut w, &p, &r, "still going");
        tick_at(&mut w, Span::from_hours(3));
        assert!(removals(&w).is_empty());
        assert!(crate::apply::wanted_workspaces(&w.state).contains(&t));
    }

    #[test]
    fn r11_cancelling_one_of_four_running_tickets_stops_exactly_one_attempt() {
        let mut policy = Policy::default();
        policy.limits.per_project = 8;
        policy.limits.max_parallel = 8;
        let mut w = World::with_policy(policy);
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 8);
        let tickets: Vec<TicketId> = (0..4)
            .map(|i| w.ticket(&p, &format!("job number {i}")))
            .collect();
        w.tick();
        let list = w.claim(&r);
        assert_eq!(list.len(), 4);
        let running: Vec<_> = list.iter().map(|a| a.attempt).collect();
        let victim: &Assignment = list
            .iter()
            .find(|a| a.ticket.as_ref() == Some(&tickets[1]))
            .unwrap();
        w.send(Command::CancelTicket {
            ticket: tickets[1].clone(),
        });
        let reply = w.heartbeat(&r, &running, &[]);
        assert_eq!(reply, Reply::Cancellations(vec![victim.attempt]));
        let live: Vec<_> = w
            .state
            .attempts()
            .values()
            .filter(|a| a.is_live())
            .collect();
        assert_eq!(live.len(), 3, "the other three keep running");
        assert!(live.iter().all(|a| a.ticket.as_ref() != Some(&tickets[1])));
    }

    #[test]
    fn inv9_a_cancelled_ticket_has_no_running_attempt_and_no_open_change_request_after_two_ticks() {
        let mut w = World::new();
        let p = w.gated_project("app", "APP");
        let r = w.runner("r1", 4);
        let t = mid_attempt(&mut w, &p, &r, "cancel me");
        w.send(Command::CancelTicket { ticket: t.clone() });
        w.ticks(3);
        assert!(
            w.state
                .attempts()
                .values()
                .all(|a| !a.is_live() || a.ticket.as_ref() != Some(&t))
        );
        assert!(
            effects(&w)
                .iter()
                .any(|e| matches!(e, EffectKind::ForgeCloseChange { ticket, .. } if ticket == &t))
        );
        assert!(crate::invariants::check(&w.state).is_empty());
    }

    // ------------------------------------------------------------------ backlog import

    #[test]
    fn m8_importing_the_backlog_is_idempotent_and_only_for_the_kernel_project() {
        let mut w = World::new();
        let kernel = w.project("mandalia", "MND", true);
        let other = w.project("app", "APP", false);
        let backlog = |p: &ProjectId| {
            vec![
                NewTicket::change(p.clone(), "Add a thing", command_criterion()),
                NewTicket::change(p.clone(), "Fix another thing", command_criterion()),
            ]
        };
        let Reply::Imported {
            created,
            duplicates,
        } = w.send(Command::ImportBacklog {
            project: kernel.clone(),
            tickets: backlog(&kernel),
        })
        else {
            panic!("expected an import");
        };
        assert_eq!((created.len(), duplicates.len()), (2, 0));
        let Reply::Imported {
            created,
            duplicates,
        } = w.send(Command::ImportBacklog {
            project: kernel.clone(),
            tickets: backlog(&kernel),
        })
        else {
            panic!("expected an import");
        };
        assert_eq!(
            (created.len(), duplicates.len()),
            (0, 2),
            "the same fingerprints"
        );
        assert_eq!(w.state.tickets().len(), 2);
        assert!(
            w.state
                .tickets()
                .values()
                .all(|t| w.state.project(&t.project).unwrap().kernel_project)
        );
        assert_eq!(
            refusal(&w.send(Command::ImportBacklog {
                project: other.clone(),
                tickets: backlog(&other)
            })),
            RefusalCode::InvalidRequest
        );
    }

    #[test]
    fn m8_an_infrastructure_failure_of_a_command_step_is_retried_not_failed() {
        let mut w = World::new();
        let r = w.runner("r1", 4);
        let p = project_with(&mut w, PIPELINES);
        let run = start_pipeline(&mut w, &p, "lonely");
        let a = w.next_work(&r);
        w.report(
            &r,
            a.attempt,
            Report::Infra(crate::model::attempt::EnvDetail::ImageError),
        );
        let first = step_named(&w, &run, "first");
        assert_ne!(w.state.step(&first).unwrap().state, StepState::Failed);
    }

    fn probe(w: &mut World, p: &ProjectId, checks: &[&str]) -> Reply {
        w.send(Command::StartProbe {
            project: p.clone(),
            env: Box::new(Manifest::default_for(&ProjectKey::parse("APP").unwrap()).env),
            checks: checks.iter().map(ToString::to_string).collect(),
        })
    }

    fn row(run: &str, answer: ProbeAnswer) -> ProbeRow {
        ProbeRow {
            run: run.to_string(),
            setup: false,
            answer,
        }
    }

    #[test]
    fn a_probe_needs_no_request_and_keeps_an_answer_for_each_command() {
        let mut w = World::new();
        let r = w.runner("r1", 4);
        let p = project_with(&mut w, PIPELINES);
        let main = CommitSha::parse(&"a".repeat(40)).unwrap();
        w.send(Command::MainMoved {
            project: p.clone(),
            sha: main.clone(),
            tree: TreeHash::parse(&"b".repeat(40)).unwrap(),
        });
        assert_eq!(
            refusal(&probe(&mut w, &p, &[])),
            RefusalCode::InvalidRequest
        );
        let many = vec!["true"; PROBE_COMMANDS + 1];
        assert_eq!(
            refusal(&probe(&mut w, &p, &many)),
            RefusalCode::InvalidRequest
        );
        let Reply::RunStarted(run) = probe(&mut w, &p, &["make test", "nothing"]) else {
            panic!("no run");
        };
        let lost = w.next_work(&r);
        let Work::Probe(work) = &lost.work else {
            panic!("{lost:?}");
        };
        assert_eq!((&work.at, lost.ticket.clone()), (&main, None));
        // A worker that stopped in the middle: the probe is given out again.
        w.report(
            &r,
            lost.attempt,
            Report::Infra(crate::model::attempt::EnvDetail::EngineError),
        );
        w.pass(Span::from_hours(1));
        let again = w.next_work(&r);
        assert_eq!(again.work, lost.work);
        let long = "x".repeat(PROBE_LINES * 2);
        // Every command is answered, in order: fewer or other rows are not a result.
        for wrong in [
            Vec::new(),
            vec![row("make test", ProbeAnswer::Passed)],
            vec![row("make test", ProbeAnswer::Passed); 3],
        ] {
            let reply = w.report(&r, again.attempt, Report::Probe(wrong));
            assert_eq!(refusal(&reply), RefusalCode::ReportMismatch);
        }
        let reply = w.report(
            &r,
            again.attempt,
            Report::Probe(vec![
                row("make test", ProbeAnswer::Failed { last_lines: long }),
                row(
                    "nothing",
                    ProbeAnswer::CouldNotRun {
                        reason: "it is not there".into(),
                    },
                ),
            ]),
        );
        assert_eq!(reply, Reply::Done);
        let step = step_named(&w, &run, "probe");
        let step = w.state.step(&step).unwrap();
        assert_eq!(step.state, StepState::Succeeded);
        assert_eq!(step.probed.len(), 2);
        let ProbeAnswer::Failed { last_lines } = &step.probed[0].answer else {
            panic!("{:?}", step.probed);
        };
        assert_eq!(last_lines.len(), PROBE_LINES);
        assert_eq!(w.state.run(&run).unwrap().state, RunState::Succeeded);
    }
}
