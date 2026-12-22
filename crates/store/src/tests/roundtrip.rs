//! Whatever commands were applied, the rows written change by change load back as the same
//! state, byte for byte.

use super::world::{World, same_bytes, temp_root};
use domain::command::Command;
use domain::time::Span;
use domain::types::{CommitSha, TreeHash};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Op {
    Ticket,
    Task,
    Round(u8),
    Tick,
    Cancel(u8),
    Usage(u32),
    Pause,
    Resume,
    Leap(u16),
    Prune,
    Moved(u8),
    Restart(u8),
    Credential(bool),
    Probe(bool),
    Terms(u8),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => Just(Op::Ticket),
        1 => Just(Op::Task),
        6 => (0u8..4).prop_map(Op::Round),
        2 => Just(Op::Tick),
        1 => (0u8..8).prop_map(Op::Cancel),
        1 => (0u32..100).prop_map(Op::Usage),
        1 => Just(Op::Pause),
        1 => Just(Op::Resume),
        1 => (1u16..400).prop_map(Op::Leap),
        1 => Just(Op::Prune),
        1 => (0u8..5).prop_map(Op::Moved),
        1 => (0u8..8).prop_map(Op::Restart),
        1 => any::<bool>().prop_map(Op::Credential),
        2 => any::<bool>().prop_map(Op::Probe),
        1 => (0u8..3).prop_map(Op::Terms),
    ]
}

fn ticket_named(w: &World, n: u8) -> Option<domain::types::TicketId> {
    let all: Vec<_> = w.state.tickets().keys().cloned().collect();
    (!all.is_empty()).then(|| all[usize::from(n) % all.len()].clone())
}

fn play(w: &mut World, steps: &[Op]) {
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 2);
    for step in steps {
        match step {
            Op::Ticket => {
                let title = format!("request {}", w.sent);
                w.ticket(&project, &title);
            }
            Op::Task => {
                let title = format!("task {}", w.sent);
                w.task(&project, &title);
            }
            Op::Round(how) => w.round(&runner, *how),
            Op::Tick => w.tick_once(),
            Op::Cancel(n) => {
                if let Some(ticket) = ticket_named(w, *n) {
                    w.send(Command::CancelTicket { ticket });
                }
            }
            Op::Usage(p) => w.usage("main", *p),
            Op::Pause => {
                w.send(Command::Pause);
            }
            Op::Resume => {
                w.send(Command::Resume);
            }
            Op::Leap(days) => w.pass(Span::from_days(i64::from(*days))),
            Op::Prune => {
                w.send(Command::Prune);
            }
            Op::Moved(n) => {
                let sha = CommitSha::parse(&super::world::hex(9_000 + u64::from(*n))).unwrap();
                let tree = TreeHash::parse(&super::world::hex(9_500 + u64::from(*n))).unwrap();
                w.send(Command::MainMoved {
                    project: project.clone(),
                    sha,
                    tree,
                });
            }
            Op::Credential(set) => w.credential(*set),
            Op::Probe(ok) => w.probe(*ok),
            Op::Terms(n) => {
                w.send(Command::AcceptTerms {
                    option: "acme.api_key".to_string(),
                    digest: format!("c0ffe{n}"),
                });
            }
            Op::Restart(n) => {
                if let Some(ticket) = ticket_named(w, *n) {
                    w.send(Command::RestartTicket {
                        ticket,
                        body: None,
                        criteria: None,
                    });
                }
            }
        }
        let back = w.reloaded();
        assert!(
            back == w.state,
            "the loaded state is not equal after {step:?}"
        );
        assert!(
            same_bytes(&back, &w.state),
            "the loaded state differs in its JSON after {step:?}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn any_sequence_of_commands_loads_back_equal(steps in proptest::collection::vec(op(), 1..40)) {
        let root = temp_root("roundtrip");
        {
            let mut w = World::new(&root);
            play(&mut w, &steps);
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn a_fresh_root_loads_the_state_a_new_engine_starts_from() {
    let root = temp_root("fresh");
    let w = World::new(&root);
    let started = domain::state::State::new(domain::policy::Policy::default());
    assert!(w.state == started);
    assert!(same_bytes(&w.state, &started));
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

const WEB_AND_SCHEDULE: &str = r#"
schema = 1
key = "SITE"
default_branch = "main"

[[service]]
id = "web"
run = "serve"
health = { http = "/up", interval_s = 10 }
restart = { max_per_hour = 2 }
auto_deploy = false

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

/// The names of the tables that hold at least one row.
fn filled(w: &World) -> Vec<String> {
    w.store
        .table_sums()
        .unwrap()
        .into_iter()
        .filter(|(_, s)| s.rows > 0)
        .map(|(name, _)| name)
        .collect()
}

/// A row of every kind the state keeps is written and read back equal. Most come out of real
/// commands; the registries and a wait are put in by hand, and everything is written once
/// more in one go, as a repair would.
#[test]
fn every_kind_of_row_round_trips() {
    use domain::command::NewProject;
    use domain::model::registry::{EvalCase, EvalOutcome, FindingClass, Flake};
    use domain::model::wait::{OnTimeout, Wait, WaitSubject};
    use domain::state::{Changes, Entity};
    use domain::time::Time;
    use domain::types::{Fingerprint, ForgeId, ProjectId, ProjectKey, TestName, TicketId, WaitId};

    let root = temp_root("kinds");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 2);
    for i in 0..4 {
        w.ticket(&project, &format!("request {i}"));
        w.task(&project, &format!("task {i}"));
    }
    w.usage("main", 40);
    w.send(Command::AcceptTerms {
        option: "acme.api_key".to_string(),
        digest: "c0ffee".to_string(),
    });
    w.credential(true);
    w.probe(false);
    for i in 0..60 {
        let how = if i % 7 == 3 {
            3
        } else if i % 11 == 5 {
            1
        } else if i % 13 == 6 {
            2
        } else {
            0
        };
        w.round(&runner, how);
    }
    let site = ProjectId::parse("site").unwrap();
    w.send(Command::AddProject(Box::new(NewProject {
        id: site.clone(),
        key: ProjectKey::parse("SITE").unwrap(),
        name: "site".to_string(),
        forge: ForgeId::parse("local").unwrap(),
        remote: None,
        default_branch: None,
        kernel_project: false,
        folder: None,
        manifest: Some(domain::manifest::Manifest::parse(WEB_AND_SCHEDULE).unwrap()),
    })));
    let ticket = TicketId::parse("APP-1").unwrap();
    w.state.restore(Entity::Flake(Box::new(Flake::new(
        project.clone(),
        TestName::parse("suite::a").unwrap(),
    ))));
    w.state.restore(Entity::FindingClass(Box::new(FindingClass {
        project: project.clone(),
        class: Fingerprint::of(b"a class"),
        kind: domain::output::FindingKind::Defect,
        sightings: vec![Time::from_millis(5)],
        slug: Some("a-class".to_string()),
        claim: "a claim".to_string(),
        first_commit: domain::types::CommitSha::parse(&super::world::hex(77)).unwrap(),
        ticket: None,
        decided_by_tool: false,
    })));
    w.state.restore(Entity::EvalCase(Box::new(EvalCase {
        ticket: ticket.clone(),
        project: project.clone(),
        base: None,
        title: "t".to_string(),
        body: "b".to_string(),
        criteria: Vec::new(),
        findings: Vec::new(),
        outcome: EvalOutcome::Parked,
        at: Time::from_millis(9),
    })));
    w.state.restore(Entity::Wait(Box::new(Wait::new(
        WaitId::parse("w-1").unwrap(),
        WaitSubject::Ticket(ticket),
        "waiting for a person".to_string(),
        Time::from_millis(1_900_000_000_000),
        OnTimeout::Park,
    ))));
    let everything = Changes {
        touched: w.state.entity_refs().into_iter().collect(),
        ..Changes::default()
    };
    w.store.persist(&everything, &w.state, None, None).unwrap();
    let back = w.reloaded();
    assert!(back == w.state);
    assert!(same_bytes(&back, &w.state));
    let have = filled(&w);
    for table in [
        "accounts",
        "artifacts",
        "attempts",
        "changes",
        "eval_cases",
        "events",
        "finding_classes",
        "flakes",
        "gate_results",
        "incidents",
        "meta",
        "outbox",
        "projects",
        "runners",
        "runs",
        "schedules",
        "services",
        "spend",
        "spend_log",
        "steps",
        "tickets",
        "verdicts",
        "waits",
    ] {
        assert!(
            have.iter().any(|t| t == table),
            "no row was written to {table}: {have:?}"
        );
    }
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}
