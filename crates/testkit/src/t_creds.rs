//! Sign-ins, spend, limits and versions, each from its first command to a stable end: R19,
//! R20, R24, the simulation half of R29, and the acts of an agent that hangs while printing,
//! says what it has spent so far, or reports after its attempt ended.

use crate::runner::{Act, Rule, StepKind, kind_of};
use crate::universe::{Mode, lock};
use crate::world::{World, WorldOptions, criteria};
use domain::command::{
    Assignment, Command, NewCredential, NewKind, NewTicket, ProbeSubject, Reply, Report,
};
use domain::model::attempt::{EnvDetail, Outcome, WorkDetail};
use domain::model::infra::{IncidentKind, IncidentState};
use domain::model::ticket::{TicketKind, TicketState};
use domain::output::{Criterion, DiagnoseOutput};
use domain::policy::Policy;
use domain::state::HoldReason;
use domain::time::{Money, Span};
use domain::types::{AccountId, AttemptId, Profile, Role, TicketId};
use engine::Housekeeping;
use std::path::Path;

fn outcome_of(world: &World, attempt: AttemptId) -> Option<Outcome> {
    world.read(|s| s.attempt(&attempt).and_then(|a| a.outcome().cloned()))
}

fn done(world: &World, ticket: &TicketId) -> bool {
    world.ticket_state(ticket) == TicketState::Done
}

fn account(name: &str) -> AccountId {
    AccountId::parse(name).expect("an account id")
}

fn set_credential(world: &mut World, id: &AccountId, fingerprint: &str) {
    let reply = world.send(Command::CredentialSet(Box::new(NewCredential {
        name: format!("{id}-key"),
        kind: "api_key".to_string(),
        subject: ProbeSubject::Account(id.clone()),
        fingerprint: fingerprint.to_string(),
        expires_at: None,
        revoke_hint: "the provider's page of keys".to_string(),
    })));
    assert_eq!(reply, Reply::Done);
}

fn small(world: &mut World, project: &domain::types::ProjectId, title: &str) -> TicketId {
    let mut new = NewTicket::change(project.clone(), title, criteria());
    new.profile = Profile::Small;
    world.create(new)
}

fn attempts_on(world: &World, id: &AccountId) -> usize {
    world.read(|s| {
        s.attempts()
            .values()
            .filter(|a| a.account.as_ref() == Some(id))
            .count()
    })
}

// ------------------------------------------------------------------------------------ R24

/// The account is held and its one incident is open.
fn held(world: &World, id: &AccountId) {
    assert!(world.read(|s| s.is_refused(&ProbeSubject::Account(id.clone()))));
    let states: Vec<_> = world.read(|s| s.incidents().values().map(|i| i.state).collect());
    assert_eq!(states, vec![IncidentState::Open]);
}

/// enforces: R24 L3 L32
#[test]
fn r24_a_refused_credential_holds_only_its_account_until_it_is_replaced_and_probed() {
    let (first, second) = (account("first"), account("second"));
    let mut policy = Policy::default();
    policy.profiles.small.account = first.clone();
    policy.profiles.standard.account = second.clone();
    policy.profiles.large.account = second.clone();
    policy.profiles.reviewer.account = second.clone();
    policy.accounts_with_credential = [first.clone(), second.clone()].into();
    let mut world = World::with(
        2401,
        WorldOptions {
            policy: Some(policy),
            ..WorldOptions::default()
        },
    );
    world.runner.holds_credentials = true;
    let register = world.runner.register();
    world.send(register);
    let project = world.gated_project("app", "APP");
    set_credential(&mut world, &first, "aa11");
    set_credential(&mut world, &second, "bb22");
    assert_eq!(world.poll_meters(), 2 + 2, "both read and both probed");
    let hit = small(&mut world, &project, "runs on the first account");
    let other = world.ticket(&project, "runs on the second account");
    let mut running = None;
    let mut spare = None;
    for _ in 0..20 {
        world.advance(Span::from_secs(30));
        world.tick_now();
        for a in world.claim() {
            if a.ticket.as_ref() == Some(&hit) {
                running = Some(a);
            } else {
                spare = Some(a);
            }
        }
        if running.is_some() {
            break;
        }
    }
    let running: Assignment = running.expect("the first account's step");
    assert_eq!(kind_of(&running), StepKind::Implement);
    let before = world.read(|s| {
        let t = s.ticket(&hit).expect("the ticket");
        (t.work_failures(), t.profile)
    });

    // The provider rejects the credential during the attempt.
    lock(&world.universe)
        .credential_ok
        .insert(first.clone(), false);
    world.finish(&running, Act::Credential);
    if let Some(a) = spare {
        world.finish(&a, Act::Ok);
    }
    assert_eq!(
        outcome_of(&world, running.attempt),
        Some(Outcome::Environment(EnvDetail::CredentialRejected))
    );
    world.until(60, "the other account's ticket is merged", |w| {
        done(w, &other)
    });
    // Long enough for many probes of the refused one: one incident, and nothing starts on it.
    for _ in 0..20 {
        world.round();
    }
    let (incidents, refused, holds, after) = world.read(|s| {
        let t = s.ticket(&hit).expect("the ticket");
        (
            s.incidents()
                .values()
                .map(|i| (i.kind, i.fingerprint.clone()))
                .collect::<Vec<_>>(),
            (
                s.is_refused(&ProbeSubject::Account(first.clone())),
                s.is_refused(&ProbeSubject::Account(second.clone())),
            ),
            s.holds()
                .values()
                .map(|h| h.reason.clone())
                .collect::<Vec<_>>(),
            (t.work_failures(), t.profile),
        )
    });
    assert_eq!(
        incidents,
        vec![(IncidentKind::Credential, "credential:first".to_string())]
    );
    assert_eq!(refused, (true, false), "only that account holds");
    assert_eq!(holds, vec![HoldReason::Budget(first.clone())]);
    assert_eq!(after, before, "no work_failures change");
    assert_eq!(attempts_on(&world, &first), 1);
    assert!(!done(&world, &hit));
    world.restart();
    world.round();
    assert_eq!(attempts_on(&world, &first), 1, "held across a restart");

    // Replaced by one that is refused too, and then by one whose probe cannot answer: the
    // hold stays, with the one incident, until a probe of a new one passes.
    set_credential(&mut world, &first, "dd44");
    for _ in 0..3 {
        world.round();
    }
    held(&world, &first);
    lock(&world.universe).runtime_mode = Some(Mode::Down);
    set_credential(&mut world, &first, "cc33");
    for _ in 0..3 {
        world.round();
    }
    held(&world, &first);
    assert_eq!(attempts_on(&world, &first), 1);
    lock(&world.universe).runtime_mode = None;
    lock(&world.universe).credential_ok.clear();
    let probes = lock(&world.universe).count("probe first");
    world.until(60, "work resumes", |w| done(w, &hit));
    assert!(lock(&world.universe).count("probe first") > probes);
    assert!(world.read(|s| !s.is_refused(&ProbeSubject::Account(first.clone()))));
    assert!(world.read(|s| {
        s.incidents()
            .values()
            .all(|i| i.state == IncidentState::Cleared)
    }));
    assert_eq!(world.work_failures(&hit), 0);
    world.converge(60);
}

// ------------------------------------------------------------------------------------ R19

/// enforces: R19
#[test]
fn r19_a_damaged_blob_a_truncated_result_and_a_lost_workspace_are_each_seen_and_the_loop_goes_on() {
    let mut options = WorldOptions::default();
    options.config.housekeeping = Some(Housekeeping::default());
    let mut world = World::with(1901, options);
    let project = world.gated_project("app", "APP");

    let hash = world
        .engine()
        .read_store(|s| s.blobs().put(b"one blob that will be damaged"))
        .expect("a blob");
    let blobs = world.engine().read_store(|s| s.layout().blobs.clone());
    let path = blobs.join(&hash.as_str()[..2]).join(hash.as_str());
    world.tick();
    assert!(world.incident_fingerprints().is_empty(), "sound so far");
    std::fs::write(&path, b"damaged").expect("damage it");
    world.advance(Span::from_hours(25));
    world.tick_now();
    assert_eq!(world.incidents_named("stored-file-damaged"), 1);

    let cut = world.ticket(&project, "result cut short");
    let a = world.next_of(StepKind::Implement);
    world.finish(&a, Act::Truncated);
    assert_eq!(
        outcome_of(&world, a.attempt),
        Some(Outcome::Work(WorkDetail::NoResult))
    );
    world.until(60, "the cut one is merged", |w| done(w, &cut));

    let lost = world.ticket(&project, "workspace deleted");
    let verify = world.next_of(StepKind::Verify);
    assert_eq!(verify.ticket.as_ref(), Some(&lost));
    let workspace = lock(&world.universe).branches.remove(&lost);
    world.finish(&verify, Act::Ok);
    assert_eq!(
        outcome_of(&world, verify.attempt),
        Some(Outcome::Environment(EnvDetail::EngineError))
    );
    // The runner makes a new workspace for the retry.
    if let Some(branch) = workspace {
        lock(&world.universe).branches.insert(lost.clone(), branch);
    }
    world.converge(300);
    assert!(done(&world, &lost));
}

// ------------------------------------------------------------------------------------ R20

/// enforces: R20 L29
#[test]
fn r20_the_brief_template_version_of_every_attempt_record_is_the_kernels() {
    let mut world = World::new(2001);
    let project = world.gated_project("app", "APP");
    let plain = world.ticket(&project, "a change");
    let stuck = world.ticket(&project, "needs a diagnosis");
    let mut task = NewTicket::change(project.clone(), "a task", Vec::new());
    task.kind = NewKind::Task {
        artifact: "report.md".to_string(),
        review: false,
    };
    task.criteria = vec![Criterion::Artifact {
        name: "report.md".to_string(),
        shows: "there is a report".to_string(),
    }];
    let task = world.create(task);
    world
        .runner
        .script
        .push(Rule::times(StepKind::Implement, Act::Crash, 3).for_ticket(&stuck));
    let mut rewrite = Rule::always(
        StepKind::Diagnose,
        Act::Diagnose(DiagnoseOutput::Rewrite {
            why: "unclear".to_string(),
            body: "clear".to_string(),
            criteria: criteria(),
            effort: None,
        }),
    );
    rewrite.ticket = Some(stuck.clone());
    world.runner.script.push(rewrite);
    world.round();
    world.restart();
    world.converge(300);
    for t in [&plain, &stuck, &task] {
        assert!(done(&world, t), "{t}");
    }
    // The templates this release ships, which are what its runner renders.
    let shipped = agents::roles().expect("the roles");
    let mark = |role: Role| {
        let name = serde_json::to_value(role).expect("a name");
        let found = shipped
            .iter()
            .find(|r| serde_json::json!(r.id.as_str()) == name)
            .expect("the role is shipped");
        domain::brief_mark(&found.brief)
    };
    let rows: Vec<_> = world.read(|s| {
        s.attempts()
            .values()
            .map(|a| (a.kernel_version.clone(), a.role, a.brief.clone()))
            .collect()
    });
    for wanted in [Role::Implement, Role::Review, Role::Diagnose, Role::Perform] {
        assert!(rows.iter().any(|r| r.1 == Some(wanted)), "{wanted:?}");
    }
    assert!(rows.iter().any(|r| r.1.is_none()), "a step with no agent");
    for (kernel, role, brief) in &rows {
        // The templates have no number of their own: their version is the kernel's.
        assert_eq!(kernel, env!("CARGO_PKG_VERSION"));
        assert_eq!(brief, &role.map(mark).unwrap_or_default());
    }
}

// ------------------------------------------------------------------------------------ R29

const CANARY: &str = "Zyxcanary Quillfeather";

/// Every file below `root` that holds the canary.
fn holding_canary(root: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(root).expect("a folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            holding_canary(&path, found);
            continue;
        }
        let bytes = std::fs::read(&path).expect("a file");
        if bytes.windows(CANARY.len()).any(|w| w == CANARY.as_bytes()) {
            found.push(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
            );
        }
    }
}

/// enforces: R29
/// The simulation half: the installer's own smoke run on a real machine is not shown here.
#[test]
fn r29_the_persons_name_is_in_no_brief_commit_outgoing_request_log_or_setting() {
    let mut options = WorldOptions::default();
    options.config.housekeeping = Some(Housekeeping::default());
    let mut world = World::with(2901, options);
    let personal = format!("[you]\nname = \"{CANARY}\"\n");
    assert_eq!(config::Personal::parse(&personal).personal.you.name, CANARY);
    std::fs::write(world.root.join("personal.toml"), personal).expect("the personal file");

    // The smoke run: a sign-in, accepted terms, one change merged and one cancelled.
    set_credential(&mut world, &AccountId::scripted(), "aa11");
    let reply = world.send(Command::AcceptTerms {
        option: "scripted".to_string(),
        digest: "ab".to_string(),
    });
    assert_eq!(reply, Reply::Done);
    let project = world.gated_project("app", "APP");
    let merged = world.ticket(&project, "make it work");
    let dropped = world.ticket(&project, "never mind");
    let mut given = Vec::new();
    for round in 0..60 {
        if done(&world, &merged) {
            break;
        }
        if round == 6 && !world.ticket_state(&dropped).is_closed() {
            world.send(Command::CancelTicket {
                ticket: dropped.clone(),
            });
        }
        given.extend(world.round());
    }
    assert!(done(&world, &merged));
    world.converge(60);

    let clean = |what: &str, text: String| {
        assert!(!text.is_empty(), "{what}: there is something to search");
        assert!(!text.contains(CANARY), "{what}");
    };
    assert!(given.iter().any(|a| kind_of(a) == StepKind::Implement));
    clean("briefs and assignments", format!("{given:?}"));
    for role in agents::roles().expect("the roles") {
        clean("a brief template", role.brief);
    }
    {
        let u = lock(&world.universe);
        let commits: Vec<_> = u.repos.values().flat_map(|r| r.all_files()).collect();
        clean("commits", format!("{commits:?}"));
        clean("outgoing requests", format!("{:?}{:?}", u.calls, u.sent));
    }
    clean("audit log", format!("{:?}", world.events(Vec::new())));
    let replay = world
        .engine()
        .read_store(|s| s.replay_rows(0, u64::MAX, None, 10_000))
        .expect("the recorded inputs");
    clean(
        "recorded inputs",
        replay.items.iter().map(|r| r.input.as_str()).collect(),
    );
    clean(
        "settings and state",
        world.read(|s| serde_json::to_string(s).expect("a state")),
    );
    // Everything on disk: the database, the stored files and the backups. The one hit is the
    // personal file itself, which shows that the search can find it.
    let mut found = Vec::new();
    holding_canary(&world.root, &mut found);
    assert_eq!(found, vec!["personal.toml".to_string()]);
}

/// enforces: R24
/// The boundary: the person replaces the credential while the attempt that is refused still
/// runs. What was refused is the old one, so the new one is not held: it is probed and used.
#[test]
fn r24_a_credential_replaced_while_the_attempt_ran_is_not_the_one_that_was_refused() {
    let mut world = World::new(2402);
    world.runner.holds_credentials = true;
    let register = world.runner.register();
    world.send(register);
    let project = world.gated_project("app", "APP");
    let id = AccountId::scripted();
    set_credential(&mut world, &id, "aa11");
    world.poll_meters();
    let ticket = world.ticket(&project, "replaced on the way");
    let running = world.next_of(StepKind::Implement);
    world.advance(Span::from_secs(5));
    set_credential(&mut world, &id, "cc33");
    world.finish(&running, Act::Credential);
    assert_eq!(
        outcome_of(&world, running.attempt),
        Some(Outcome::Environment(EnvDetail::CredentialRejected))
    );
    assert!(world.read(|s| !s.is_refused(&ProbeSubject::Account(id.clone()))));
    assert!(world.incident_fingerprints().is_empty());
    world.until(60, "work goes on with the new one", |w| done(w, &ticket));
    assert_eq!(world.work_failures(&ticket), 0);
    world.converge(60);
}

// ------------------------------------------------------------------------------ usage limit

/// enforces: L27 L3
/// With the reset time said or not, the hold on the account ends by itself.
#[test]
fn l27_a_usage_limit_in_the_middle_of_a_step_holds_the_account_and_ends_by_itself() {
    for (seed, said) in [(2703, Some(Span::from_hours(5))), (2704, None)] {
        let mut world = World::new(seed);
        let project = world.gated_project("app", "APP");
        let ticket = world.ticket(&project, "limit hit");
        let running = world.next_of(StepKind::Implement);
        let resets = said.map(|d| world.now().plus(d));
        world.finish(&running, Act::UsageLimit(resets));
        assert_eq!(outcome_of(&world, running.attempt), Some(Outcome::Budget));
        let until = resets.unwrap_or_else(|| {
            let wait = world.read(|s| s.policy().timeouts.incident_wait);
            world.now().plus(wait)
        });
        let account = AccountId::scripted();
        let held = world.read(|s| s.account(&account).and_then(|a| a.usage.hold_until));
        assert_eq!(held, Some(until), "{said:?}");
        assert!(world.round().is_empty(), "nothing starts on it: {said:?}");
        world.advance(until.since(world.now()));
        world.until(60, "merged with nobody saying anything", |w| {
            done(w, &ticket)
        });
        assert_eq!(world.work_failures(&ticket), 0);
        world.converge(60);
    }
}

// ----------------------------------------------------------------------- the new acts

/// enforces: L30
#[test]
fn l30_a_step_that_hangs_while_it_prints_is_ended_by_its_hard_timeout_only() {
    let mut world = World::new(3001);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "talks for ever");
    let agent = world.next_of(StepKind::Implement);
    world.finish(&agent, Act::HangPrinting);
    let minutes = |world: &mut World, n: u32| {
        for _ in 0..n * 4 {
            world.advance(Span::from_secs(15));
            world.heartbeat();
            world.tick_now();
        }
    };
    minutes(&mut world, 30);
    assert_eq!(outcome_of(&world, agent.attempt), None, "it shows output");
    minutes(&mut world, 31);
    assert_eq!(
        outcome_of(&world, agent.attempt),
        Some(Outcome::Work(WorkDetail::NoResult))
    );
    assert_eq!(world.work_failures(&ticket), 1);
    assert!(world.heartbeat().is_empty(), "already told to stop");
    world.converge(100);
    assert!(done(&world, &ticket));
}

/// enforces: L27
#[test]
fn l27_spend_said_so_far_parks_the_ticket_at_a_heartbeat_and_is_charged_without_a_report() {
    let mut world = World::new(2701);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "expensive");
    let ceiling = world.read(|s| s.policy().ceiling(Profile::Standard));
    let spent = ceiling.plus(Money::from_units(1));
    let agent = world.next_of(StepKind::Implement);
    world.finish(&agent, Act::Spend(spent));
    let stop = world.heartbeat();
    assert_eq!(world.ticket_state(&ticket), TicketState::Parked);
    assert_eq!(stop, vec![agent.attempt], "told to stop it at once");
    world.converge(100);
    let (cost, rows) = world.read(|s| {
        let rows: Vec<_> = s.spend().iter().map(|r| (r.cost, r.cost_known)).collect();
        (s.ticket(&ticket).expect("the ticket").cost, rows)
    });
    assert_eq!(cost, spent);
    assert_eq!(rows, vec![(spent, true)]);
}

/// enforces: L27
/// With nothing said before the silence, and with a smaller figure said at a heartbeat: the
/// late report's figure is the one that stands, once, and only the first late report counts.
#[test]
fn l27_a_report_after_its_attempt_ended_counts_its_spend_once_and_changes_nothing_else() {
    for (seed, so_far) in [(2702, None), (2705, Some(Money::from_micros(100_000)))] {
        let mut world = World::new(seed);
        let project = world.project("app", "APP", false);
        let ticket = world.ticket(&project, "slow to answer");
        world.runner.cost = Money::from_micros(250_000);
        let agent = world.next_of(StepKind::Implement);
        // The runner says once that it runs it, and then nothing.
        match so_far {
            Some(spent) => {
                world.finish(&agent, Act::Spend(spent));
            }
            None => world.runner.hung.push(agent.attempt),
        }
        world.heartbeat();
        world.runner.hung.clear();
        world.finish(&agent, Act::Late);
        assert!(world.deliver_late().is_empty(), "the attempt still runs");
        world.advance(Span::from_hours(2));
        world.tick_now();
        let ended = outcome_of(&world, agent.attempt).expect("the attempt ended");
        let before = world.read(|s| s.ticket(&ticket).map(|t| (t.cost, t.cost_unknown)));
        let expected = so_far.map_or((Money::ZERO, 1), |spent| (spent, 0));
        assert_eq!(before, Some(expected));
        let report = world.runner.late[0].1.clone();
        let replies = world.deliver_late();
        assert!(matches!(&replies[..], [(_, Reply::Late(_))]), "{replies:?}");
        let mut dearer = report.clone();
        if let Report::Agent(said) = &mut dearer {
            said.cost = Money::from_units(3);
        }
        for again in [report, dearer] {
            let reply = world.report(&agent, again);
            assert!(matches!(reply, Reply::Refused(_)), "{reply:?}");
        }
        assert_eq!(outcome_of(&world, agent.attempt), Some(ended));
        let after = world.read(|s| s.ticket(&ticket).map(|t| (t.cost, t.cost_unknown)));
        assert_eq!(after, Some((world.runner.cost, 0)));
        assert_eq!(
            world.read(|s| s.spend().iter().map(|r| r.cost).collect::<Vec<_>>()),
            vec![world.runner.cost]
        );
        world.converge(100);
        assert!(done(&world, &ticket));
        assert!(world.read(|s| {
            s.tickets()
                .values()
                .all(|t| !matches!(t.kind, TicketKind::Question(_)))
        }));
    }
}
