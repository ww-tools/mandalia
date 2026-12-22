//! Drafts and project setup from start to end: what a person typed becomes tickets, a
//! repository becomes a saved setup file, and both end however they are disturbed. The
//! planner's and the setup role's answers are the recorded ones of `crates/agents`.

use crate::command::{
    AgentEnd, AgentWork, Assignment, Command, ProbeAnswer, ProbeOutcome, ProbeRow, ProbeSubject,
    RefusalCode, Reply, Report, Work,
};
use crate::manifest::Manifest;
use crate::model::attempt::EnvDetail;
use crate::model::draft::{DraftState, Drafted, OnboardState, Proposal};
use crate::model::run::{RunState, StepSpec};
use crate::output::{AgentOutput, Criterion};
use crate::sim::{World, agent_report, hex};
use crate::state::{HoldReason, State};
use crate::time::{Span, Time};
use crate::types::{AccountId, CommitSha, DraftId, ProjectId, Role, RunnerId, TicketId, TreeHash};

const CLEAR: &str = include_str!("../../agents/examples/recorded/intake.clear.json");
const VAGUE: &str = include_str!("../../agents/examples/recorded/intake.vague.json");
const OVERSIZED: &str = include_str!("../../agents/examples/recorded/intake.oversized.json");
const DUPLICATE: &str = include_str!("../../agents/examples/recorded/intake.duplicate.json");
const TESTED: &str = include_str!("../../agents/examples/recorded/onboard.tests.json");
const UNTESTED: &str = include_str!("../../agents/examples/recorded/onboard.no_tests.json");
const MISSING_TOOL: &str = include_str!("../../agents/examples/recorded/onboard.missing_tool.json");

fn planner(text: &str) -> Report {
    let output = AgentOutput::Intake(serde_json::from_str(text).unwrap());
    agent_report(Some(output), None)
}

fn setup_role(text: &str) -> Report {
    let output = AgentOutput::Onboard(serde_json::from_str(text).unwrap());
    agent_report(Some(output), None)
}

struct Flow {
    w: World,
    r: RunnerId,
    p: ProjectId,
}

impl Flow {
    fn new() -> Flow {
        let mut w = World::new();
        let p = w.project("app", "APP", false);
        let r = w.runner("r1", 8);
        let mut flow = Flow { w, r, p };
        flow.main_is_known();
        flow
    }

    fn main_is_known(&mut self) {
        self.w.send(Command::MainMoved {
            project: self.p.clone(),
            sha: CommitSha::parse(&hex(7)).unwrap(),
            tree: TreeHash::parse(&hex(8)).unwrap(),
        });
    }

    fn draft(&mut self, text: &str) -> DraftId {
        let reply = self.w.send(Command::CreateDraft {
            project: self.p.clone(),
            text: text.to_string(),
        });
        let Reply::Drafted(id) = reply else {
            panic!("expected a draft, got {reply:?}");
        };
        id
    }

    fn state_of(&self, id: DraftId) -> DraftState {
        self.w.state.draft(&id).unwrap().state.clone()
    }

    fn ready(&self, id: DraftId) -> (Vec<Drafted>, Option<TicketId>) {
        let state = self.state_of(id);
        let DraftState::Ready {
            requests,
            duplicate_of,
        } = state
        else {
            panic!("not ready: {state:?}");
        };
        (requests, duplicate_of)
    }

    fn next(&mut self) -> Assignment {
        self.w.next_work(&self.r)
    }

    /// Claims the next step, which must be an agent's, and reports `report` for it.
    fn agent(&mut self, report: Report) -> AgentWork {
        let a = self.next();
        let Work::Agent(work) = a.work else {
            panic!("expected an agent step, got {:?}", a.work);
        };
        self.w.report(&self.r, a.attempt, report);
        *work
    }

    /// Claims the probe and answers each command as `judge` says.
    fn probe(&mut self, judge: impl Fn(&str) -> ProbeAnswer) -> Vec<String> {
        let a = self.next();
        let (report, commands) = answered(&a, judge);
        assert_eq!(self.w.report(&self.r, a.attempt, report), Reply::Done);
        commands
    }

    fn onboard(&mut self) {
        let project = self.p.clone();
        assert_eq!(self.w.send(Command::StartOnboard { project }), Reply::Done);
    }

    fn proposal(&self) -> Proposal {
        let state = &self.w.state.onboarding(&self.p).unwrap().state;
        let OnboardState::Ready { proposal } = state else {
            panic!("not ready: {state:?}");
        };
        (**proposal).clone()
    }

    fn accept(&mut self) -> TicketId {
        let reply = self.w.send(Command::AcceptOnboard {
            project: self.p.clone(),
            text: None,
        });
        let Reply::Created(ticket) = reply else {
            panic!("expected a ticket, got {reply:?}");
        };
        ticket
    }

    /// The process stops and reads its records again.
    fn restart(&mut self) {
        let state = &self.w.state;
        let rows: Vec<_> = state
            .entity_refs()
            .iter()
            .filter_map(|r| state.entity(r))
            .collect();
        let loaded = State::load(rows);
        assert_eq!(&loaded, state);
        self.w.state = loaded;
    }
}

fn answered(a: &Assignment, judge: impl Fn(&str) -> ProbeAnswer) -> (Report, Vec<String>) {
    let Work::Probe(work) = &a.work else {
        panic!("expected a probe, got {:?}", a.work);
    };
    let setup = work.env.setup.iter().map(|run| (run, true));
    let checks = work.checks.iter().map(|run| (run, false));
    let rows: Vec<ProbeRow> = setup
        .chain(checks)
        .map(|(run, setup)| ProbeRow {
            run: run.clone(),
            setup,
            answer: judge(run),
        })
        .collect();
    let commands = rows.iter().map(|r| r.run.clone()).collect();
    (Report::Probe(rows), commands)
}

fn passes(_: &str) -> ProbeAnswer {
    ProbeAnswer::Passed
}

fn cannot(reason: &str) -> ProbeAnswer {
    ProbeAnswer::CouldNotRun {
        reason: reason.to_string(),
    }
}

#[test]
fn what_a_person_typed_becomes_tickets_in_order() {
    let mut f = Flow::new();
    let id = f.draft("I want customer accounts with past orders");
    let asked = f.agent(planner(OVERSIZED));
    assert_eq!(asked.role, Role::Intake);
    let typed = asked.brief.draft.unwrap();
    assert_eq!(typed.text, "I want customer accounts with past orders");
    assert_eq!(typed.last_round, "");
    assert!(asked.workspace.is_some(), "it reads the code");
    let tried = f.probe(|_| ProbeAnswer::Failed {
        last_lines: "no such test yet".to_string(),
    });
    assert_eq!(tried.len(), 3, "each command once: {tried:?}");
    let (requests, duplicate_of) = f.ready(id);
    assert_eq!((requests.len(), duplicate_of), (3, None));
    assert!(f.w.state.tickets().is_empty(), "nothing is filed yet");

    let reply = f.w.send(Command::StartDraft { draft: id });
    let Reply::Imported {
        created,
        duplicates,
    } = reply
    else {
        panic!("expected tickets, got {reply:?}");
    };
    assert!(duplicates.is_empty());
    let deps: Vec<_> = created
        .iter()
        .map(|t| f.w.state.ticket(t).unwrap().deps.clone())
        .collect();
    assert_eq!(
        deps,
        vec![vec![], vec![created[0].clone()], vec![created[1].clone()]]
    );
    let again = f.w.send(Command::StartDraft { draft: id });
    assert!(matches!(again, Reply::Refused(r) if r.code == RefusalCode::WrongState));
}

#[test]
fn a_refused_draft_goes_back_once_and_then_the_person_is_asked() {
    let mut f = Flow::new();
    let id = f.draft("do it");
    let broken = || {
        let mut report = agent_report(None, None);
        if let Report::Agent(r) = &mut report {
            r.invalid = vec!["requests: none".to_string()];
        }
        report
    };
    f.agent(broken());
    let second = f.agent(broken());
    assert_eq!(second.brief.refused, vec!["requests: none".to_string()]);
    let DraftState::Question { questions } = f.state_of(id) else {
        panic!("expected a question: {:?}", f.state_of(id));
    };
    assert_eq!(
        AgentOutput::Intake(crate::output::IntakeOutput::Ask { questions }).problems(),
        Vec::<String>::new()
    );
    assert!(f.w.state.runs().values().all(|r| r.state.is_terminal()));
}

#[test]
fn a_command_that_cannot_run_goes_back_once_and_then_the_person_is_asked() {
    let mut f = Flow::new();
    let id = f.draft("show the total");
    f.agent(planner(CLEAR));
    f.probe(|_| cannot("a program it needs is not there"));
    let second = f.agent(planner(CLEAR));
    assert!(
        second.brief.refused[0].contains("npm test -- basket"),
        "{:?}",
        second.brief.refused
    );
    f.probe(|_| cannot("a program it needs is not there"));
    assert!(matches!(f.state_of(id), DraftState::Question { .. }));

    // One that is put right the second time is ready.
    let other = f.draft("show the total, please");
    f.agent(planner(CLEAR));
    f.probe(|_| cannot("a program it needs is not there"));
    f.agent(planner(CLEAR));
    f.probe(passes);
    assert_eq!(f.ready(other).0.len(), 1);
}

#[test]
fn a_draft_refused_for_its_form_still_goes_back_when_a_command_cannot_run() {
    let mut f = Flow::new();
    let id = f.draft("show the total");
    f.agent(agent_report(None, None));
    f.agent(planner(CLEAR));
    f.probe(|_| cannot("a program it needs is not there"));
    f.agent(planner(CLEAR));
    f.probe(passes);
    assert_eq!(f.ready(id).0.len(), 1);
}

/// The step ends for a reason outside the work, as often as it is given out, until nothing
/// more is given out. Answers how often that was.
fn fail_outside(f: &mut Flow, report: impl Fn() -> Report) -> u32 {
    let r = f.r.clone();
    let mut times = 0;
    for _ in 0..40 {
        if f.w.state.runs().values().all(|run| run.state.is_terminal()) {
            break;
        }
        let a = f.next();
        f.w.report(&r, a.attempt, report());
        times += 1;
        let account = ProbeSubject::Account(AccountId::scripted());
        if f.w.state.is_refused(&account) {
            f.w.probe(account, ProbeOutcome::Passed);
        }
    }
    times
}

#[test]
fn l03_a_draft_and_a_reading_that_keep_failing_outside_end_and_can_be_tried_again() {
    let cut = || {
        let mut report = agent_report(None, None);
        if let Report::Agent(a) = &mut report {
            a.end = AgentEnd::CutOff(EnvDetail::EngineError);
        }
        report
    };
    let refused = || {
        let mut report = agent_report(None, None);
        if let Report::Agent(a) = &mut report {
            a.end = AgentEnd::CredentialRejected;
        }
        report
    };
    let lost = || Report::Infra(EnvDetail::RunnerLost);
    let reports: [&dyn Fn() -> Report; 3] = [&cut, &refused, &lost];
    for report in reports {
        let mut f = Flow::new();
        let limit = f.w.state.policy().backoff.incident_after;
        let id = f.draft("show the total");
        assert_eq!(fail_outside(&mut f, report), limit);
        let DraftState::Failed { reason } = f.state_of(id) else {
            panic!("still waiting: {:?}", f.state_of(id));
        };
        assert!(reason.contains("try again"), "{reason}");
        assert_eq!(f.w.state.draft(&id).unwrap().text, "show the total");
        let revised = f.w.send(Command::ReviseDraft {
            draft: id,
            text: "show the total".to_string(),
        });
        assert_eq!(revised, Reply::Done);
        f.agent(planner(CLEAR));
        f.probe(passes);
        assert_eq!(f.ready(id).0.len(), 1);

        f.onboard();
        assert_eq!(fail_outside(&mut f, report), limit);
        let state = &f.w.state.onboarding(&f.p).unwrap().state;
        assert!(matches!(state, OnboardState::Failed { .. }), "{state:?}");
        f.onboard();
        f.agent(setup_role(TESTED));
        f.probe(passes);
        f.proposal();
    }
}

#[test]
fn a_question_is_answered_by_changing_the_draft() {
    let mut f = Flow::new();
    let id = f.draft("make the shop faster");
    f.agent(planner(VAGUE));
    let DraftState::Question { questions } = f.state_of(id) else {
        panic!("expected a question");
    };
    assert_eq!(questions[0].effects.len(), 2);
    let none = f.w.send(Command::StartDraft { draft: id });
    assert!(matches!(none, Reply::Refused(r) if r.code == RefusalCode::WrongState));

    let reply = f.w.send(Command::ReviseDraft {
        draft: id,
        text: "Paying".to_string(),
    });
    assert_eq!(reply, Reply::Done);
    let asked = f.agent(planner(CLEAR));
    let typed = asked.brief.draft.unwrap();
    assert_eq!(typed.text, "Paying");
    for part in ["make the shop faster", "What should be faster"] {
        assert!(typed.last_round.contains(part), "{}", typed.last_round);
    }
    f.probe(passes);
    assert_eq!(f.ready(id).0.len(), 1);
    assert_eq!(f.w.state.draft(&id).unwrap().earlier.len(), 1);
}

#[test]
fn changing_or_dropping_a_draft_being_written_stops_its_run() {
    let mut f = Flow::new();
    let id = f.draft("one");
    let a = f.next();
    let first = f.w.state.draft(&id).unwrap().run;
    f.w.send(Command::ReviseDraft {
        draft: id,
        text: "two".to_string(),
    });
    assert_eq!(f.w.state.run(&first).unwrap().state, RunState::Cancelled);
    assert!(f.w.state.draft(&id).unwrap().is_drafting());
    let late = f.w.report(&f.r, a.attempt, planner(CLEAR));
    assert!(!matches!(late, Reply::Done), "{late:?}");
    assert_eq!(f.w.send(Command::DropDraft { draft: id }), Reply::Done);
    assert_eq!(f.state_of(id), DraftState::Dropped);
    assert!(f.w.state.runs().values().all(|r| r.state.is_terminal()));
}

#[test]
fn a_part_that_repeats_an_open_request_is_dropped_and_named() {
    let mut f = Flow::new();
    let open =
        f.w.ticket(&f.p.clone(), "Show the total price in the basket");
    f.w.send(Command::Pause);
    let id = f.draft("total and delivery");
    f.w.send(Command::Resume);
    // The open request's own work comes after the person's draft.
    let asked = f.agent(planner(DUPLICATE));
    assert_eq!(asked.brief.open_requests[0].id, open);
    f.probe(passes);
    let (requests, duplicate_of) = f.ready(id);
    assert_eq!(duplicate_of, Some(open.clone()));
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].also_after, vec![open.clone()]);
    assert!(requests[0].request.after.is_empty());
    let Reply::Imported { created, .. } = f.w.send(Command::StartDraft { draft: id }) else {
        panic!("not started");
    };
    assert_eq!(f.w.state.ticket(&created[0]).unwrap().deps, vec![open]);
}

#[test]
fn starting_a_draft_files_all_of_it_or_nothing() {
    let mut f = Flow::new();
    let old =
        f.w.ticket(&f.p.clone(), "Keep an account for each customer");
    f.w.send(Command::CancelTicket { ticket: old });
    let id = f.draft("accounts");
    f.agent(planner(OVERSIZED));
    f.probe(passes);
    let before = f.w.state.clone();
    let reply = f.w.send(Command::StartDraft { draft: id });
    assert!(matches!(reply, Reply::Refused(_)), "{reply:?}");
    assert_eq!(f.w.state, before);
}

#[test]
fn a_person_who_waits_goes_first() {
    let mut f = Flow::new();
    f.w.ticket(&f.p.clone(), "something older");
    f.draft("show the total");
    assert_eq!(f.agent(planner(CLEAR)).role, Role::Intake);
}

#[test]
fn inv6_a_run_without_a_ticket_never_merges() {
    let mut f = Flow::new();
    let id = f.draft("show the total");
    f.onboard();
    f.w.run_to_quiet(&f.r.clone(), 20);
    assert!(!f.w.state.draft(&id).unwrap().is_drafting());
    for run in f.w.state.runs().values() {
        for step in run.steps.iter().filter_map(|s| f.w.state.step(s)) {
            assert!(!matches!(step.spec, StepSpec::Merge));
        }
    }
    assert!(f.w.state.projects()[&f.p].merge_queue.is_empty());
}

#[test]
fn l03_a_step_that_keeps_crashing_ends_the_draft_and_the_reading() {
    let mut f = Flow::new();
    let id = f.draft("show the total");
    f.onboard();
    let r = f.r.clone();
    f.w.drive(&r, 60, |_, _| {
        let mut report = agent_report(None, None);
        if let Report::Agent(a) = &mut report {
            a.end = AgentEnd::Crashed;
        }
        Some(report)
    });
    assert!(matches!(f.state_of(id), DraftState::Failed { .. }));
    let state = &f.w.state.onboarding(&f.p).unwrap().state;
    assert!(matches!(state, OnboardState::Failed { .. }), "{state:?}");
}

#[test]
fn l03_without_code_a_draft_waits_with_a_time_to_look_again() {
    let mut w = World::new();
    let p = w.project("app", "APP", false);
    let r = w.runner("r1", 8);
    let mut f = Flow { w, r, p };
    f.draft("show the total");
    f.w.tick();
    assert!(f.w.claim(&f.r.clone()).is_empty());
    let hold = f.w.state.holds().values().next().unwrap().clone();
    assert_eq!(hold.reason, HoldReason::NotBefore);
    assert!(hold.until.is_some_and(|at| at > f.w.now));
    f.main_is_known();
    assert_eq!(f.agent(planner(CLEAR)).role, Role::Intake);
}

#[test]
fn a_project_with_tests_gets_a_setup_file_from_them() {
    let mut f = Flow::new();
    f.onboard();
    f.onboard();
    assert_eq!(f.w.state.runs().len(), 1, "one reading at a time");
    assert_eq!(f.agent(setup_role(TESTED)).role, Role::Onboard);
    let tried = f.probe(passes);
    assert_eq!(
        tried,
        ["npm ci", "npm run lint", "npm run typecheck", "npm test"]
    );
    let proposal = f.proposal();
    assert_eq!(proposal.answers.len(), 3);
    let text = proposal.manifest(&f.w.state.projects()[&f.p].key, "main");
    let manifest = Manifest::parse(&text).unwrap();
    assert_eq!(manifest.gates.len(), 3);
    assert_eq!(manifest.env.setup, ["npm ci"]);

    let ticket = f.accept();
    let t = f.w.state.ticket(&ticket).unwrap();
    assert!(t.body.contains(&text), "{}", t.body);
    assert!(matches!(&t.criteria[0], Criterion::Command { run, .. } if run.contains("sha256sum")));
    let state = &f.w.state.onboarding(&f.p).unwrap().state;
    assert!(matches!(state, OnboardState::Accepted { ticket: t } if *t == ticket));
}

#[test]
fn a_project_without_checks_is_proposed_as_it_is() {
    let mut f = Flow::new();
    f.onboard();
    f.agent(setup_role(UNTESTED));
    // Nothing to try: ready at once, with no probe.
    // The image is still tried: one that is not here must not be saved.
    assert_eq!(f.probe(passes), ["true"]);
    let proposal = f.proposal();
    assert!(proposal.checks.is_empty() && !proposal.notes.is_empty());
    let text = proposal.manifest(&f.w.state.projects()[&f.p].key, "main");
    assert!(text.contains("nginx:1.27"), "{text}");
    f.accept();
}

#[test]
fn a_project_without_checks_never_saves_an_image_that_is_not_here() {
    let mut f = Flow::new();
    f.onboard();
    f.agent(setup_role(UNTESTED));
    f.probe(|_| cannot("the container image nginx:1.27 is not on this computer"));
    let proposal = f.proposal();
    assert!(proposal.image_missing);
    assert!(proposal.answers.is_empty() && proposal.setup_answers.is_empty());
    let text = proposal.manifest(&f.w.state.projects()[&f.p].key, "main");
    assert!(!text.contains("nginx"), "{text}");
}

#[test]
fn a_check_whose_tool_is_missing_is_left_out_of_the_setup_file() {
    let mut f = Flow::new();
    f.onboard();
    f.agent(setup_role(MISSING_TOOL));
    f.probe(|run| {
        if run.starts_with("biome") {
            cannot("a program it needs is not there")
        } else {
            ProbeAnswer::Passed
        }
    });
    let proposal = f.proposal();
    assert!(matches!(
        proposal.answers[0],
        ProbeAnswer::CouldNotRun { .. }
    ));
    assert!(!proposal.image_missing);
    let text = proposal.manifest(&f.w.state.projects()[&f.p].key, "main");
    assert!(
        text.contains("npm test") && !text.contains("biome"),
        "{text}"
    );
}

#[test]
fn an_image_that_is_not_here_is_named_and_not_saved() {
    let mut f = Flow::new();
    f.onboard();
    f.agent(setup_role(TESTED));
    f.probe(|_| cannot("the container image node:22-bookworm is not on this computer"));
    let proposal = f.proposal();
    assert!(proposal.image_missing);
    let text = proposal.manifest(&f.w.state.projects()[&f.p].key, "main");
    assert!(Manifest::parse(&text).unwrap().gates.is_empty(), "{text}");
    assert!(!text.contains("node:22"), "{text}");
}

#[test]
fn a_removed_project_takes_its_drafts_and_reading_with_it() {
    let mut f = Flow::new();
    f.draft("show the total");
    f.onboard();
    let project = f.p.clone();
    assert_eq!(f.w.send(Command::RemoveProject { project }), Reply::Done);
    assert!(f.w.state.drafts().is_empty() && f.w.state.onboardings().is_empty());
    assert!(f.w.state.runs().values().all(|r| r.state.is_terminal()));
}

#[test]
fn over_drafts_are_pruned_after_a_week_and_others_after_a_month() {
    let mut f = Flow::new();
    let dropped = f.draft("one");
    let kept = f.draft("two");
    f.w.send(Command::DropDraft { draft: dropped });
    f.agent(planner(VAGUE));
    let day = Span::from_hours(24);
    let after = |f: &mut Flow, days: u32| {
        (0..days).for_each(|_| f.w.pass(day));
        f.w.send(Command::Prune);
        (
            f.w.state.draft(&dropped).is_some(),
            f.w.state.draft(&kept).is_some(),
        )
    };
    assert_eq!(after(&mut f, 6), (true, true));
    assert_eq!(after(&mut f, 2), (false, true));
    assert_eq!(after(&mut f, 23), (false, false));
}

#[derive(Clone, Copy, Debug)]
enum Trouble {
    Pause,
    Budget,
    Restart,
    LostRunner,
}

/// Trouble comes once, when `at` of the flow's moments have passed.
struct When {
    at: usize,
    seen: usize,
    how: Trouble,
}

impl When {
    fn now(&mut self, f: &mut Flow) {
        let here = self.seen == self.at;
        self.seen += 1;
        if !here {
            return;
        }
        match self.how {
            Trouble::Restart => f.restart(),
            Trouble::LostRunner => {
                f.w.pass(Span::from_hours(1));
                f.w.send(Command::Tick);
            }
            Trouble::Pause => {
                f.w.send(Command::Pause);
                f.w.tick();
                let claimed = f.w.claim(&f.r.clone());
                let agent = |a: &Assignment| matches!(a.work, Work::Agent(_));
                assert!(!claimed.iter().any(agent), "paused");
                f.w.send(Command::Resume);
                give_back(f, &claimed);
            }
            Trouble::Budget => {
                let resets: Time = f.w.now.plus(Span::from_hours(1));
                f.w.usage("scripted", 100, resets);
                f.w.tick();
                let claimed = f.w.claim(&f.r.clone());
                let agent = |a: &Assignment| matches!(a.work, Work::Agent(_));
                assert!(!claimed.iter().any(agent), "held");
                f.w.pass(Span::from_hours(2));
                f.w.send(Command::Tick);
                give_back(f, &claimed);
            }
        }
    }
}

/// A probe handed out during a pause or a hold (it is no agent's work) is let lapse.
fn give_back(f: &mut Flow, claimed: &[Assignment]) {
    if !claimed.is_empty() {
        f.w.pass(Span::from_hours(1));
        f.w.send(Command::Tick);
    }
}

/// Claims the next step and reports it; a report that came too late is done again.
fn finish_step(f: &mut Flow, when: &mut When, report: impl Fn(&Assignment) -> Report) {
    for _ in 0..3 {
        when.now(f);
        let a = f.next();
        when.now(f);
        let report = report(&a);
        if f.w.report(&f.r.clone(), a.attempt, report) == Reply::Done {
            return;
        }
    }
    panic!("the step was never taken");
}

const TROUBLES: [Trouble; 4] = [
    Trouble::Pause,
    Trouble::Budget,
    Trouble::Restart,
    Trouble::LostRunner,
];

#[test]
fn l03_a_draft_is_finished_whatever_happens_at_each_step() {
    for how in TROUBLES {
        for at in 0..5 {
            let mut f = Flow::new();
            let mut when = When { at, seen: 0, how };
            let id = f.draft("show the total");
            finish_step(&mut f, &mut when, |_| planner(CLEAR));
            finish_step(&mut f, &mut when, |a| answered(a, passes).0);
            when.now(&mut f);
            assert_eq!(f.ready(id).0.len(), 1, "{how:?} at {at}");
        }
    }
}

#[test]
fn l03_a_project_setup_is_finished_whatever_happens_at_each_step() {
    for how in TROUBLES {
        for at in 0..5 {
            let mut f = Flow::new();
            let mut when = When { at, seen: 0, how };
            f.onboard();
            finish_step(&mut f, &mut when, |_| setup_role(TESTED));
            finish_step(&mut f, &mut when, |a| answered(a, passes).0);
            when.now(&mut f);
            assert_eq!(f.proposal().answers.len(), 3, "{how:?} at {at}");
            f.accept();
        }
    }
}

impl Flow {
    fn env(&mut self, env: &str) {
        let toml = format!("key = \"APP\"\n[env]\n{env}\n");
        let reply = self.w.send(Command::SetManifest {
            project: self.p.clone(),
            manifest: Box::new(Manifest::parse(&toml).unwrap()),
        });
        assert_eq!(reply, Reply::Done);
    }

    fn revise(&mut self, draft: DraftId, text: &str) {
        let text = text.to_string();
        let reply = self.w.send(Command::ReviseDraft { draft, text });
        assert_eq!(reply, Reply::Done);
    }
}

#[test]
fn a_setup_longer_than_one_probe_still_has_every_command_tried_and_ends() {
    for length in [20, 25] {
        let mut f = Flow::new();
        let setup: Vec<String> = (0..length).map(|n| format!("\"step {n}\"")).collect();
        f.env(&format!("setup = [{}]", setup.join(", ")));
        let id = f.draft("show the total");
        f.agent(planner(CLEAR));
        let tried = f.probe(passes);
        assert!(tried.iter().any(|c| c.starts_with("npm test")), "{tried:?}");
        assert_eq!(f.ready(id).0.len(), 1);
    }
}

#[test]
fn a_project_that_cannot_be_made_ready_is_not_the_planners_fault() {
    for reason in [
        "the project builds its own container image, and this worker cannot build one yet",
        "the container image is not on this computer, and it is never downloaded by itself",
        "the container image has no shell to run commands with",
    ] {
        let mut f = Flow::new();
        f.env("dockerfile = \"Dockerfile\"");
        let id = f.draft("show the total");
        f.agent(planner(CLEAR));
        f.probe(|_| cannot(reason));
        assert!(
            matches!(f.state_of(id), DraftState::Failed { .. }),
            "{:?}",
            f.state_of(id)
        );
    }
}

#[test]
fn a_failed_setup_step_is_said_without_its_command_line() {
    let mut f = Flow::new();
    f.env("setup = [\"corepack enable\"]");
    let id = f.draft("show the total");
    f.agent(planner(CLEAR));
    f.probe(|run| {
        if run.starts_with("corepack") {
            cannot("a program it needs is not there")
        } else {
            ProbeAnswer::Passed
        }
    });
    let DraftState::Failed { reason } = f.state_of(id) else {
        panic!("not failed: {:?}", f.state_of(id));
    };
    assert!(!reason.contains("corepack"), "{reason}");
}

#[test]
fn a_setup_command_that_cannot_run_is_left_out_of_the_setup_file() {
    let mut f = Flow::new();
    f.onboard();
    f.agent(setup_role(TESTED));
    f.probe(|run| {
        if run == "npm ci" {
            cannot("a program it needs is not there")
        } else {
            ProbeAnswer::Passed
        }
    });
    let text = f
        .proposal()
        .manifest(&f.w.state.projects()[&f.p].key, "main");
    assert!(!text.contains("npm ci"), "{text}");
}

#[test]
fn a_draft_changed_while_its_commands_are_tried_starts_over() {
    let mut f = Flow::new();
    let id = f.draft("one");
    f.agent(planner(CLEAR));
    let probe = f.next();
    f.revise(id, "two");
    let late = answered(&probe, passes).0;
    let reply = f.w.report(&f.r.clone(), probe.attempt, late);
    assert!(matches!(reply, Reply::Refused(_)), "{reply:?}");
    assert!(matches!(
        f.state_of(id),
        DraftState::Drafting { pending: None }
    ));
    assert_eq!(f.agent(planner(CLEAR)).brief.draft.unwrap().text, "two");
}

#[test]
fn a_change_made_while_writing_keeps_the_question_that_was_answered() {
    let mut f = Flow::new();
    let id = f.draft("make the shop faster");
    f.agent(planner(VAGUE));
    f.revise(id, "Paying");
    f.revise(id, "Paying, on the phone");
    let typed = f.agent(planner(CLEAR)).brief.draft.unwrap();
    assert!(
        typed.last_round.contains("What should be faster"),
        "{}",
        typed.last_round
    );
    assert!(!typed.last_round.ends_with("What came back: "));
}

#[test]
fn what_is_kept_of_earlier_rounds_is_bounded() {
    let mut f = Flow::new();
    let id = f.draft(&"a".repeat(3_000));
    for _ in 0..30 {
        f.revise(id, &"b".repeat(3_000));
    }
    let earlier = &f.w.state.draft(&id).unwrap().earlier;
    assert!(earlier.len() <= 3, "{}", earlier.len());
    let typed = f.agent(planner(CLEAR)).brief.draft.unwrap();
    assert!(typed.last_round.len() <= 4_000);
}

#[test]
fn what_a_person_types_is_limited_in_characters() {
    let mut f = Flow::new();
    let mut say = |text: String| {
        let project = f.p.clone();
        f.w.send(Command::CreateDraft { project, text })
    };
    assert!(matches!(say("\u{e9}".repeat(20_000)), Reply::Drafted(_)));
    for text in ["x".repeat(20_001), " \n ".to_string()] {
        let reply = say(text);
        assert!(matches!(reply, Reply::Refused(r) if r.code == RefusalCode::InvalidRequest));
    }
}

fn many_commands(count: usize) -> Report {
    let requests: Vec<String> = (0..count.div_ceil(8))
        .map(|r| {
            let criteria: Vec<String> = (r * 8..count.min(r * 8 + 8))
                .map(|n| format!(r#"{{"kind":"command","run":"t{n}","says":"It works."}}"#))
                .collect();
            format!(
                r#"{{"title":"T{r}","plain_summary":"S.","body":"B","criteria":[{}],"effort":"small"}}"#,
                criteria.join(",")
            )
        })
        .collect();
    planner(&format!(
        r#"{{"outcome":"draft","requests":[{}]}}"#,
        requests.join(",")
    ))
}

#[test]
fn a_draft_or_a_proposal_that_asks_for_too_many_commands_is_handed_back() {
    let mut f = Flow::new();
    let id = f.draft("everything");
    f.agent(many_commands(41));
    let second = f.agent(many_commands(40));
    assert!(second.brief.refused[0].contains("40"));
    assert_eq!(f.probe(passes).len(), 20);
    assert_eq!(f.probe(passes).len(), 20);
    assert_eq!(f.ready(id).0.len(), 5);

    f.onboard();
    let setup: Vec<String> = (0..11).map(|n| format!("\"s{n}\"")).collect();
    let long = format!(
        r#"{{"image":"a:1","setup":[{}],"checks":[],"notes":"None."}}"#,
        setup.join(",")
    );
    f.agent(setup_role(&long));
    assert!(!f.agent(setup_role(UNTESTED)).brief.refused.is_empty());
}

#[test]
fn a_result_that_was_handed_back_is_not_counted_against_the_draft() {
    let mut f = Flow::new();
    let id = f.draft("show the total");
    f.agent(agent_report(None, None));
    let park_at = f.w.state.policy().escalation.park_at;
    for _ in 1..park_at {
        let mut report = agent_report(None, None);
        if let Report::Agent(a) = &mut report {
            a.end = AgentEnd::Crashed;
        }
        f.w.pass(Span::from_hours(1));
        f.agent(report);
    }
    assert!(matches!(f.state_of(id), DraftState::Drafting { .. }));
}

#[test]
fn a_setup_file_too_large_to_be_read_back_is_refused_when_it_is_saved() {
    let mut f = Flow::new();
    f.onboard();
    f.agent(setup_role(TESTED));
    f.probe(passes);
    let key = &f.w.state.projects()[&f.p].key;
    let mut text = f.proposal().manifest(key, "main");
    let line = format!("# {}\n", "x".repeat(100));
    while text.len() as u64 <= crate::manifest::MANIFEST_MAX {
        text.push_str(&line);
    }
    let reply = f.w.send(Command::AcceptOnboard {
        project: f.p.clone(),
        text: Some(text),
    });
    assert!(
        matches!(&reply, Reply::Refused(r) if r.code == RefusalCode::InvalidManifest),
        "{reply:?}"
    );
}
