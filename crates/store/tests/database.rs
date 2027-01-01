//! The migrations and the store's SQL against a real PostgreSQL, run by `tools/database-tests.sh`.
//! Each test makes a database of its own on the server of TEST_DATABASE_URL, which the script
//! throws away. DATABASE_URL is never read.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{Duration, NaiveDate, Utc};
use domain::fields::Pick;
use domain::results::{self, Adds, Ask, Choice, Criterion, DraftTicket, Finding, Milestone, Plan, SortAnswer, Sorted, Verdict};
use domain::sources::Source;
use domain::tickets::{Want, Work, next_place, ready};
use domain::versions::Number;
use domain::*;
use serde_json::json;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use store::areas::AreaEdit;
use store::fields::Judged;
use store::milestones::{MilestoneEdit, NewMilestone};
use store::planning::slug;
use store::tickets::{Edit, Filter, GiveUp, Kept, NewTicket, Said, Shown, Then, Update};
use store::versions::ReleaseEdit;
use store::work::{End, Spent, Start};
use store::{Action, Rule, Settings, Store, Trigger};

/// The address of a new, empty database.
async fn database(name: &str) -> String {
    let server = std::env::var("TEST_DATABASE_URL").expect("run these with sh tools/database-tests.sh");
    let mut c = PgConnection::connect(&server).await.unwrap();
    sqlx::query(AssertSqlSafe(format!("create database {name}"))).execute(&mut c).await.unwrap();
    let (address, options) = server.split_once('?').unwrap_or((&server, ""));
    let (host, _) = address.rsplit_once('/').unwrap();
    format!("{host}/{name}?{options}")
}

async fn store(name: &str) -> Store {
    Store::open(&database(name).await).await.unwrap()
}

/// What a second start must leave alone: the migrations noted as done, and every column.
async fn shape(pool: &PgPool) -> (Vec<(i64, Vec<u8>, String)>, Vec<String>) {
    let done = sqlx::query_as("select version, checksum, installed_on::text from _sqlx_migrations order by version").fetch_all(pool).await.unwrap();
    let columns =
        sqlx::query_scalar("select concat_ws(' ', table_name, column_name, data_type) from information_schema.columns where table_schema = 'public' order by 1").fetch_all(pool).await.unwrap();
    (done, columns)
}

#[tokio::test]
#[ignore = "needs a database"]
async fn an_empty_database_is_set_up_and_a_second_start_changes_nothing() {
    let url = database("empty").await;
    let first = Store::open(&url).await.unwrap();
    let before = shape(&first.pool).await;
    assert!(!before.0.is_empty() && !before.1.is_empty());
    first.pool.close().await;
    let again = Store::open(&url).await.unwrap();
    assert_eq!(shape(&again.pool).await, before);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_database_of_the_last_release_is_brought_up_to_date() {
    // The script says so when there is no release to take them from.
    let Ok(released) = std::env::var("TEST_OLD_MIGRATIONS") else { return };
    let url = database("released").await;
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::migrate::Migrator::new(std::path::Path::new(&released)).await.unwrap().run(&pool).await.unwrap();
    for row in [
        "insert into products (id, key, slug, name, idea) values (1, 'OLD', 'old', 'Old product', 'an idea')",
        "insert into plans (id, product_id, request, state) values (1, 1, 'the request', 'approved')",
        "insert into releases (id, product_id, name) values (1, 1, '0.1.0')",
        "insert into tickets (id, product_id, number, type, title, status, rank, release_id) values (1, 1, 1, 'task', 'Old ticket', 'todo', 1, 1)",
        "insert into attempts (id, product_id, ticket_id, kind) values (1, 1, 1, 'build')",
    ] {
        sqlx::query(row).execute(&pool).await.unwrap();
    }
    pool.close().await;

    let s = Store::open(&url).await.unwrap();
    assert_eq!(s.product("OLD").await.unwrap().name, "Old product");
    assert_eq!(s.plan(1).await.unwrap().request, "the request");
    let t = s.ticket_by_key("OLD-1").await.unwrap();
    assert_eq!((t.title.as_str(), t.release_id, t.working_on), ("Old ticket", Some(1), Some(StepKind::Build)));
    assert_eq!(s.attempt(1).await.unwrap().ticket_id, Some(1));
    assert_eq!(s.release(1).await.unwrap().name, "0.1.0");
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_products_there_were_move_to_short_keys() {
    let url = database("shortkeys").await;
    let s = Store::open(&url).await.unwrap();
    // As they were: the six, of which Rift Study is split in two, and one whose key nobody listed.
    let there = [
        ("MAND", "mandalia", "MDL"),
        ("PAPER", "Paper Trail", "PPR"),
        ("NASH", "Porodigy", "PGY"),
        ("PETAL", "Petal", "PTL"),
        ("RIFT2", "Porodex", "PDX"),
        ("RIFT", "Porophet", "PHT"),
        ("PORO", "Poroscope", "PSC"),
        ("BAKE", "Bakery Orders", "BO"),
        ("PDF", "PDF Binder", "PDF"),
    ];
    for (i, (key, name, _)) in there.iter().enumerate() {
        let id = i as i64 + 1;
        sqlx::query("insert into products (id, key, slug, name, idea) values ($1,$2,$3,$4,'')").bind(id).bind(key).bind(slug(name)).bind(name).execute(&s.pool).await.unwrap();
        sqlx::query("insert into tickets (product_id, number, type, title, status, rank) values ($1,12,'task',$2,'todo',1)")
            .bind(id)
            .bind(format!("A ticket of {name}"))
            .execute(&s.pool)
            .await
            .unwrap();
    }
    sqlx::query("select setval('products_id_seq', 20)").execute(&s.pool).await.unwrap();
    // One is being built, and waits for a ticket of another product.
    sqlx::query("insert into attempts (id, product_id, ticket_id, kind) select 1, product_id, id, 'build' from tickets where product_id = 1").execute(&s.pool).await.unwrap();
    sqlx::query("insert into ticket_links select a.id, b.id, 'depends_on' from tickets a, tickets b where a.product_id = 1 and b.product_id = 4").execute(&s.pool).await.unwrap();
    // As in a database, or a backup, from before this version.
    sqlx::query("delete from settings where key = 'short_keys'").execute(&s.pool).await.unwrap();
    s.pool.close().await;

    let s = Store::open(&url).await.unwrap();
    for (old, name, new) in there {
        let p = s.product(old).await.unwrap();
        assert_eq!((p.key.as_str(), p.name.as_str()), (new, name));
        assert_eq!(p.old_keys, if old == new { vec![] } else { vec![old.to_owned()] });
        for written in [format!("{old}-12"), format!("{}-12", old.to_lowercase()), format!("{new}-12")] {
            let t = s.ticket_by_key(&written).await.unwrap();
            assert_eq!((t.key, t.title), (format!("{new}-12"), format!("A ticket of {name}")), "{written}");
        }
        let found = s.tickets(&Filter { product: Some(old.into()), q: Some(format!("{old}-12")), ..Filter::default() }).await.unwrap();
        assert_eq!(found.len(), 1, "{old}");
    }
    let t = s.ticket_by_key("MAND-12").await.unwrap();
    assert_eq!((t.key.as_str(), t.working_on, t.waits_for.as_slice()), ("MDL-12", Some(StepKind::Build), &["PTL-12".to_owned()][..]));
    s.finish(1, Outcome::Ok, &End::default()).await.unwrap();
    assert_eq!(s.attempt(1).await.unwrap().state, AttemptState::Finished);
    // A new ticket counts on, and may name another by an old key.
    let mut next = new_ticket("MAND", "Next");
    next.depends_on = Some(vec!["RIFT-12".into()]);
    let next = s.ticket(s.add_ticket(&next, "person").await.unwrap()).await.unwrap();
    assert_eq!((next.key.as_str(), next.waits_for), ("MDL-13", vec!["PHT-12".to_owned()]));

    // Once only: what the person then chooses stays over a restart.
    let mandalia = s.product("MDL").await.unwrap().id;
    s.set_key(mandalia, "man").await.unwrap();
    // Also when the step that added the old keys runs again, as after a backup is put back over this.
    sqlx::query("delete from _sqlx_migrations where version = 13").execute(&s.pool).await.unwrap();
    s.pool.close().await;
    let s = Store::open(&url).await.unwrap();
    let p = s.product_by_id(mandalia).await.unwrap();
    assert_eq!((p.key.as_str(), p.old_keys), ("MAN", vec!["MAND".to_owned(), "MDL".to_owned()]));
    assert_eq!(s.ticket_by_key("MDL-12").await.unwrap().key, "MAN-12");
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_key_is_never_two_products() {
    let s = store("keys").await;
    let first = s.adopt_product("REC", "recipes", "Recipes", "c0", true).await.unwrap();
    // Wanted again, another is found from the name.
    let second = s.adopt_product("REC", "records", "Records", "c0", true).await.unwrap();
    assert_eq!((first.key.as_str(), second.key.as_str()), ("REC", "RCR"));
    let why = s.set_key(second.id, "REC").await.unwrap_err().to_string();
    assert_eq!(why, "REC is or was another product's. RCR is free.");
    for bad in ["R", "LONG", "R2"] {
        assert_eq!(s.set_key(second.id, bad).await.unwrap_err().to_string(), "Use 2 or 3 letters from A to Z.", "{bad}");
    }
    // Once used: after a change, and after the product is gone.
    s.set_key(first.id, "COO").await.unwrap();
    assert!(s.set_key(second.id, "REC").await.is_err());
    assert_eq!(s.product("REC").await.unwrap().id, first.id);
    s.remove_product(first.id).await.unwrap();
    for used in ["REC", "COO"] {
        assert!(s.set_key(second.id, used).await.is_err(), "{used}");
        assert!(s.product(used).await.is_err(), "{used}");
    }
    assert_eq!(s.adopt_product("COO", "cooking", "Cooking", "c0", true).await.unwrap().key, "CKN");
    // Its own old one can be taken back.
    s.set_key(second.id, "RDS").await.unwrap();
    s.set_key(second.id, "RCR").await.unwrap();
    assert_eq!(s.product("RDS").await.unwrap().old_keys, ["RDS"]);
    // An idea's working key is such a key too.
    let idea = s.add_product("Keep my old recipes", "person").await.unwrap();
    assert_eq!(idea.key, "KMO");
}

fn ask(text: &str) -> Ask {
    let choice = |label: &str| Choice { label: label.into(), effect: "so".into() };
    Ask { text: text.into(), options: vec![choice("Yes"), choice("No")], recommended: 0, drops: None, adds: None }
}

fn criterion(text: &str) -> Criterion {
    Criterion { kind: CriterionKind::Screen, text: text.into(), run: None }
}

fn draft(title: &str, depends_on: Vec<usize>) -> DraftTicket {
    DraftTicket {
        title: title.into(),
        kind: TicketType::Task,
        epic: "The epic".into(),
        body: "text".into(),
        priority: Priority::High,
        estimate: 2,
        milestone: 0,
        release: None,
        area: None,
        depends_on,
        criteria: vec![criterion(title)],
    }
}

fn new_ticket(product: &str, title: &str) -> NewTicket {
    serde_json::from_value(json!({ "product": product, "title": title })).unwrap()
}

/// A product with the key KEY, and the id of its first plan.
async fn product(s: &Store) -> (store::Product, i64) {
    let p = s.adopt_product("KEY", "folder", "Name", "c0", true).await.unwrap();
    let plan = s.add_plan(p.id, "a change").await.unwrap();
    (p, plan)
}

async fn ticket(s: &Store, title: &str) -> store::Ticket {
    let id = s.add_ticket(&new_ticket("KEY", title), "person").await.unwrap();
    s.ticket(id).await.unwrap()
}

fn start(t: &store::Ticket, kind: StepKind) -> Start {
    Start { product: t.product_id, plan: None, ticket: Some(t.id), kind, model: Some(Model::Sonnet), fresh: true }
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_tickets() {
    let s = store("tickets").await;
    let (p, _) = product(&s).await;
    let full: NewTicket = serde_json::from_value(json!({
        "product": "KEY", "title": "  First  ", "body": "about apples", "type": "bug", "priority": "high", "assignee": "claude",
        "status": "backlog", "estimate": 3, "labels": ["one"], "criteria": [{ "kind": "screen", "text": "seen" }]
    }))
    .unwrap();
    let a = s.add_ticket(&full, "person").await.unwrap();
    let mut second = new_ticket("KEY", "Second");
    (second.depends_on, second.parent) = (Some(vec!["KEY-1".into()]), Some("KEY-1".into()));
    let b = s.add_ticket(&second, "person").await.unwrap();
    let t = s.ticket(a).await.unwrap();
    assert_eq!((t.key.as_str(), t.title.as_str(), t.kind, t.estimate, t.parked, t.labels.len()), ("KEY-1", "First", TicketType::Bug, Some(3), true, 1));
    let u = s.ticket_by_key("key-2").await.unwrap();
    assert_eq!((u.waits_for, u.parent_id), (vec!["KEY-1".to_string()], Some(a)));

    let every = Filter {
        product: Some("KEY".into()),
        status: Some("backlog,todo".into()),
        kind: Some("bug".into()),
        priority: Some("high".into()),
        assignee: Some(Assignee::Claude),
        label: Some("one".into()),
        milestone: None,
        release: None,
        area: None,
        q: Some("apple".into()),
    };
    assert_eq!(s.tickets(&every).await.unwrap().len(), 1);
    let milestone = s.add_milestone(p.id, &NewMilestone::named("Stage")).await.unwrap();
    assert!(s.tickets(&Filter { milestone: Some(milestone), ..Filter::default() }).await.unwrap().is_empty());

    let component = s.add_component(p.id, "Part").await.unwrap();
    let release = s.add_release(p.id, "0.1", "").await.unwrap();
    let due = NaiveDate::from_ymd_opt(2030, 1, 2).unwrap();
    let edit = Edit {
        version: Some(t.version),
        title: Some("Renamed".into()),
        body: Some("other".into()),
        kind: Some(TicketType::Story),
        priority: Some(Priority::Low),
        assignee: Some(Assignee::Person),
        labels: Some(vec!["two".into()]),
        criteria: Some(vec![criterion("new")]),
        estimate: Some(Some(5)),
        due_on: Some(Some(due)),
        component_id: Some(Some(component)),
        milestone_id: Some(Some(milestone)),
        release_id: Some(Some(release)),
        parent_id: Some(None),
    };
    s.edit_ticket(a, &edit, "person").await.unwrap();
    let t = s.ticket(a).await.unwrap();
    assert_eq!(
        (t.title.as_str(), t.body.as_str(), t.kind, t.priority, t.assignee, t.labels.as_slice(), t.criteria.0[0].text.as_str()),
        ("Renamed", "other", TicketType::Story, Priority::Low, Assignee::Person, &["two".to_string()][..], "new")
    );
    assert_eq!((t.estimate, t.due_on, t.component_id, t.milestone_id, t.release_id), (Some(5), Some(due), Some(component), Some(milestone), Some(release)));
    s.edit_ticket(b, &Edit { parent_id: Some(Some(a)), ..Edit::default() }, "person").await.unwrap();

    s.move_ticket(b, Status::Todo, None, Some("KEY-1"), "person").await.unwrap();
    assert!(s.ticket(b).await.unwrap().rank < t.rank);
    s.link(a, b, LinkKind::RelatesTo, "person").await.unwrap();
    assert!(s.link(a, b, LinkKind::DependsOn, "person").await.is_err(), "they would wait for each other");
    let links = s.links(a).await.unwrap();
    assert!(links.iter().any(|l| l.kind == LinkKind::RelatesTo && l.outgoing && l.key == "KEY-2"), "{links:?}");
    s.unlink(a, b, LinkKind::RelatesTo, "person").await.unwrap();
    assert_eq!(s.links(a).await.unwrap().len(), 1);
    s.comment(a, "person", " words ").await.unwrap();
    assert_eq!(s.comments(a).await.unwrap()[0].body, "words");

    s.add_attachment(a, &Kept { name: "a.txt".into(), media_type: "text/plain".into(), size: 3, hash: "h1".into() }).await.unwrap();
    let attempt = s.start(&start(&t, StepKind::Review)).await.unwrap().unwrap().id;
    let shown = |hash: &str| Shown { name: "shot.png".into(), media_type: "image/png", size: 4, hash: hash.into(), criterion: "seen".into() };
    assert!(s.replace_pictures(a, attempt, &[shown("h2")]).await.unwrap().is_empty());
    assert_eq!(s.replace_pictures(a, attempt, &[shown("h3")]).await.unwrap(), ["h2"]);
    let files = s.attachments(a).await.unwrap();
    assert_eq!(files.len(), 2);
    let picture = s.attachment(files[1].id).await.unwrap();
    assert_eq!((picture.added_by.as_str(), picture.attempt_id, picture.criterion.as_deref()), ("review", Some(attempt), Some("seen")));
    assert!(s.ticket_events(a).await.unwrap().iter().any(|e| e.kind == "ticket.edited"));

    let (candidates, edges) = s.board().await.unwrap();
    assert_eq!((candidates.len(), edges), (2, vec![(b, a)]));

    let c = ticket(&s, "Third").await;
    s.set_status(c.id, Status::InProgress, None, "mandalia").await.unwrap();
    s.ask(c.id, QuestionKind::Choice, &ask("Which?"), "why").await.unwrap();
    let q = s.questions().await.unwrap().remove(0);
    assert_eq!((q.ticket_key.as_deref(), q.product_name.as_deref(), q.why.as_str()), (Some("KEY-3"), Some("Name"), "why"));
    assert_eq!(s.question(q.id).await.unwrap().ask.text, "Which?");
    let back = |again, adds| Then::Resume { again, unlink_lost: false, adds };
    s.say(Some(&q), Some(c.id), Some(1), "person", &Said::default(), back(true, None)).await.unwrap();
    assert!(s.say(Some(&q), Some(c.id), Some(1), "person", &Said::default(), Then::Stay).await.is_err());
    assert_eq!((s.ticket(c.id).await.unwrap().status, s.ticket(c.id).await.unwrap().start_rung), (Status::InProgress, 0));
    assert_eq!(s.decisions(c.id).await.unwrap(), [("Which?".to_string(), "No".to_string())]);

    let mut more = ask("Reach it?");
    more.adds = Some(Adds { option: 0, host: "example.com".into(), purpose: "to read".into() });
    s.ask(c.id, QuestionKind::Choice, &more, "").await.unwrap();
    let q = s.questions().await.unwrap().remove(0);
    let source = Source { host: "example.com".into(), purpose: "to read".into(), key: None };
    s.say(Some(&q), Some(c.id), Some(0), "person", &Said::default(), back(false, Some(&source))).await.unwrap();
    assert_eq!(s.product("KEY").await.unwrap().sources.0[0].host, "example.com");
    assert_eq!(s.ticket(c.id).await.unwrap().status, Status::InProgress);

    s.rewrite(c.id, "smaller", &[criterion("less")], 2).await.unwrap();
    assert_eq!(s.ticket(c.id).await.unwrap().body, "smaller");
    let give_up = GiveUp { body: "simple".into(), criteria: vec![criterion("simple")], simpler: "made simpler".into(), aside: "set aside".into(), at_once: false };
    s.give_up(c.id, &give_up).await.unwrap();
    assert!(s.ticket(c.id).await.unwrap().simplified);
    s.give_up(c.id, &give_up).await.unwrap();
    let t = s.ticket(c.id).await.unwrap();
    assert_eq!((t.status, t.parked), (Status::Backlog, true));
    assert_eq!(s.comments(c.id).await.unwrap().len(), 2);
    s.start_afresh(c.id).await.unwrap();
    let t = s.ticket(c.id).await.unwrap();
    assert_eq!((t.status, t.parked, t.simplified), (Status::Todo, false, false));
    let until = Utc::now() + Duration::hours(1);
    s.hold(c.id, until, "waiting").await.unwrap();
    assert_eq!(s.ticket(c.id).await.unwrap().hold_reason.as_deref(), Some("waiting"));
    s.complete_waiting().await.unwrap();

    assert!(s.add_undo(c.id, "person").await.is_err(), "nothing was merged");
    s.merged(c.id, p.id, "c1").await.unwrap();
    let undo = s.add_undo(c.id, "person").await.unwrap();
    assert_eq!(s.ticket(undo).await.unwrap().reverts, Some(c.id));
    assert_eq!(s.undone().await.unwrap(), [c.id]);

    let update = Update { library: "petal", tree: "t1", title: "Take Petal", body: "new", works: "still works" };
    let up = s.add_update(p.id, &update).await.unwrap();
    s.renew_update(up, &Update { tree: "t2", body: "newer", ..update }).await.unwrap();
    let t = s.updates().await.unwrap().remove(0);
    assert_eq!((t.takes.as_deref(), t.takes_tree.as_deref(), t.body.as_str()), (Some("petal"), Some("t2"), "newer"));
    s.forget_update(up).await.unwrap();
    assert_eq!(s.ticket(up).await.unwrap().takes_tree, None);

    let mut epic = new_ticket("KEY", "Around");
    epic.kind = Some(TicketType::Epic);
    let epic = s.add_ticket(&epic, "person").await.unwrap();
    let mut inside = new_ticket("KEY", "Inside");
    inside.parent = Some(s.ticket(epic).await.unwrap().key);
    let inside = s.add_ticket(&inside, "person").await.unwrap();
    s.set_status(inside, Status::InProgress, None, "mandalia").await.unwrap();
    s.close_epics().await.unwrap();
    assert_eq!(s.ticket(epic).await.unwrap().status, Status::InProgress);
    s.set_status(inside, Status::Done, Some(Resolution::Done), "mandalia").await.unwrap();
    s.close_epics().await.unwrap();
    assert_eq!(s.ticket(epic).await.unwrap().resolution, Some(Resolution::Done));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_planning() {
    let s = store("planning").await;
    let new = s.add_product("a list of birds I saw", "person").await.unwrap();
    assert_eq!((new.run_state, new.kind), (RunState::New, ProductKind::App));
    let plan = s.plans(new.id).await.unwrap().remove(0).id;
    assert!(s.add_plan(new.id, "another").await.is_err());
    s.add_round(plan, &[ask("One?"), ask("Two?")]).await.unwrap();
    let item = s.plan_items(plan).await.unwrap().remove(0);
    s.answer_item(plan, item.id, "Yes").await.unwrap();
    assert_eq!(s.plan_items(plan).await.unwrap()[0].answer.as_deref(), Some("Yes"));

    let document = Plan {
        tools: Default::default(),
        technology: String::new(),
        name: "Bird List".into(),
        key: "BRD".into(),
        kind: ProductKind::Website,
        purpose: "to remember birds".into(),
        audience: "me".into(),
        features: vec![],
        left_out: vec![],
        screens: vec![],
        saves: "birds".into(),
        internet: false,
        uses: vec![],
        sources: vec![Source { host: "example.com".into(), purpose: "names".into(), key: None }],
        milestones: vec![Milestone { name: "A list".into(), try_it: "open it".into() }],
        assumptions: vec![],
    };
    s.save_plan(plan, &document, &[("home".into(), "<p>".into())]).await.unwrap();
    assert_eq!(s.screen_ids(plan).await.unwrap(), ["home"]);
    assert_eq!(s.screen(plan, "home").await.unwrap().as_deref(), Some("<p>"));
    s.change_plan(plan, "bigger").await.unwrap();
    let row = s.plan(plan).await.unwrap();
    assert_eq!((row.state, row.notes.0), (PlanState::Planning, vec!["bigger".to_string()]));
    s.plan_state(plan, PlanState::Draft, Some("odd")).await.unwrap();
    assert_eq!(s.plan(plan).await.unwrap().problem.as_deref(), Some("odd"));
    let p = s.approve_plan(plan, "person").await.unwrap();
    assert_eq!((p.key.as_str(), p.slug.as_str(), p.kind, p.internet, p.sources.0.len()), ("BRD", slug("Bird List").as_str(), ProductKind::Website, true, 1));
    assert_eq!(s.purpose(p.id).await.unwrap(), "to remember birds");

    let row = s.plan(plan).await.unwrap();
    s.add_planned(&row, &[draft("Make it", vec![]), draft("Show it", vec![0])]).await.unwrap();
    assert_eq!(s.plan(plan).await.unwrap().state, PlanState::Approved);
    assert_eq!(s.ticket_by_key("BRD-3").await.unwrap().waits_for, ["BRD-2"]);
    let stage = s.milestones(Some(p.id)).await.unwrap().remove(0);
    assert_eq!((stage.name.as_str(), stage.try_it.as_str(), stage.open), ("A list", "open it", 2));
    let card = s.products().await.unwrap().remove(0);
    assert_eq!((card.open, card.done, card.needs_you, card.plan_id, card.sorting, card.version, card.later), (2, 0, 0, None, false, None, 0));

    let first = s.ticket_by_key("BRD-2").await.unwrap();
    s.split(first.id, &[draft("Half", vec![]), draft("Other half", vec![])], "Too big.").await.unwrap();
    assert_eq!(s.ticket(first.id).await.unwrap().resolution, Some(Resolution::Dropped));
    assert_eq!(s.ticket_by_key("BRD-3").await.unwrap().waits_for, ["BRD-4", "BRD-5"]);

    assert_eq!(s.product_by_id(p.id).await.unwrap().key, "BRD");
    assert!(s.product_by_slug(&p.slug).await.unwrap().is_some());
    s.rename_product(p.id, "Birds", None).await.unwrap();
    s.edit_product(p.id, Some(false), Some(true)).await.unwrap();
    let p = s.product("brd").await.unwrap();
    assert_eq!((p.name.as_str(), p.internet, p.publish_auto), ("Birds", false, true));
    s.add_source(p.id, &Source { host: "example.org".into(), purpose: "pictures".into(), key: None }).await.unwrap();
    s.remove_source(p.id, "example.com").await.unwrap();
    assert_eq!(s.product("BRD").await.unwrap().sources.0.iter().map(|x| x.host.as_str()).collect::<Vec<_>>(), ["example.org"]);

    s.add_component(p.id, "Part").await.unwrap();
    s.add_component(p.id, "Part").await.unwrap();
    assert_eq!(s.components(p.id).await.unwrap().len(), 1);
    let m = s.add_milestone(p.id, &NewMilestone::named("Later")).await.unwrap();
    let day = NaiveDate::from_ymd_opt(2030, 1, 2);
    s.edit_milestone(m, &MilestoneEdit { name: Some("Much later".into()), starts_on: Some(day), due_on: Some(day), ..MilestoneEdit::default() }).await.unwrap();
    let later = s.milestones(Some(p.id)).await.unwrap().pop().unwrap();
    assert_eq!((later.name.as_str(), later.starts_on, later.due_on, later.position), ("Much later", day, day, 2));

    let next = s.add_plan(p.id, "more birds").await.unwrap();
    let a = s.start(&Start { product: p.id, plan: Some(next), ticket: None, kind: StepKind::Plan, model: None, fresh: false }).await.unwrap().unwrap();
    s.finish(a.id, Outcome::Work, &End::default()).await.unwrap();
    s.retry_plan(next, PlanState::Interview).await.unwrap();
    assert!(s.attempts_of_plan(next).await.unwrap()[0].returned);
    s.plan_state(next, PlanState::Failed, None).await.unwrap();
    s.add_plan(p.id, "once more").await.unwrap();
    assert_eq!(s.plan(next).await.unwrap().state, PlanState::Replaced);
    s.remove_product(p.id).await.unwrap();
    assert!(s.products().await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_work() {
    let s = store("work").await;
    let (p, _) = product(&s).await;
    let t = ticket(&s, "Build").await;
    let a = s.start(&start(&t, StepKind::Build)).await.unwrap().unwrap();
    assert!(s.start(&start(&t, StepKind::Build)).await.unwrap().is_none());
    s.progress(a.id, "half").await.unwrap();
    s.spent(a.id, Spent { tokens_in: 1, tokens_out: 2, cost: Some(0.5), helpers: 3 }).await.unwrap();
    s.input_commit(a.id, "in").await.unwrap();
    let now = s.running().await.unwrap().remove(0);
    assert_eq!((now.progress.as_deref(), now.tokens_in, now.tokens_out, now.cost, now.helpers, now.input_commit.as_deref()), (Some("half"), 1, 2, Some(0.5), 3, Some("in")));
    let end = End {
        detail: Some("d".into()),
        fingerprint: Some("f".into()),
        findings: Some(vec![Finding { blocking: true, claim: "c".into(), proof: "p".into(), same_as: None, name: None }]),
        output_commit: Some("out".into()),
        returned: false,
    };
    assert!(s.finish(a.id, Outcome::Work, &end).await.unwrap());
    assert!(!s.finish(a.id, Outcome::Ok, &end).await.unwrap());
    let a = s.attempt(a.id).await.unwrap();
    assert_eq!((a.state, a.outcome, a.detail.as_deref(), a.output_commit.as_deref()), (AttemptState::Finished, Some(Outcome::Work), Some("d"), Some("out")));
    assert_eq!(a.findings.unwrap().0[0].claim, "c");
    assert!(s.last_worked().await.unwrap().contains_key(&p.id));
    assert_eq!(s.past(&t).await.unwrap()[0].fingerprint.as_deref(), Some("f"));
    s.joined(p.id, t.id, "join").await.unwrap();
    assert_eq!(s.attempts_of(t.id).await.unwrap().len(), 2);

    assert_eq!(s.usual_minutes(StepKind::Build).await.unwrap(), None);
    for _ in 0..5 {
        s.joined(p.id, t.id, "join").await.unwrap();
    }
    assert!(s.usual_minutes(StepKind::Build).await.unwrap().is_some());

    s.branch(t.id, "b").await.unwrap();
    s.plain_summary(t.id, "plain").await.unwrap();
    s.merged(t.id, p.id, "m").await.unwrap();
    let t = s.ticket(t.id).await.unwrap();
    assert_eq!((t.branch_commit.as_deref(), t.plain_summary.as_deref(), t.merged_commit.as_deref()), (Some("b"), Some("plain"), Some("m")));
    s.main_commit(p.id, "main").await.unwrap();
    s.released(p.id, "rel", false).await.unwrap();
    s.run_state(p.id, RunState::Broken).await.unwrap();
    s.folder_note(p.id, Some("note")).await.unwrap();
    s.publish_state(p.id, "https://example.com").await.unwrap();
    let p = s.product("KEY").await.unwrap();
    assert_eq!(
        (p.main_commit.as_deref(), p.released_commit.as_deref(), p.run_state, p.folder_note.as_deref(), p.public_url.as_deref()),
        (Some("main"), Some("rel"), RunState::Broken, Some("note"), Some("https://example.com"))
    );
    assert_eq!(s.crash(p.id).await.unwrap(), 1);
    assert_eq!(s.crash(p.id).await.unwrap(), 2);

    s.save_check("tree", "config", false, "no").await.unwrap();
    assert!(!s.passed_before("tree").await.unwrap());
    s.save_check("tree", "config", true, "").await.unwrap();
    assert_eq!(s.check_result("tree", "config").await.unwrap(), Some((true, String::new())));
    assert!(s.passed_before("tree").await.unwrap());

    assert_eq!(s.open_repair(p.id).await.unwrap(), None);
    let mut repair = new_ticket("KEY", "Repair");
    repair.labels = Some(vec![domain::ladder::REPAIRS_MAIN.into()]);
    let repair = s.add_ticket(&repair, "mandalia").await.unwrap();
    assert_eq!(s.open_repair(p.id).await.unwrap(), Some(repair));
    assert!(!s.repair_filed(p.id, "main").await.unwrap());
    s.note(Some(p.id), None, "mandalia", "product.main_fails", json!({ "commit": "main" })).await.unwrap();
    assert!(s.repair_filed(p.id, "main").await.unwrap());

    s.save_usage("week", 0.25, Some(Utc::now() + Duration::hours(1))).await.unwrap();
    s.save_usage("week", 0.5, None).await.unwrap();
    assert_eq!(s.usage().await.unwrap()[0].used, 0.5);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_versions() {
    let s = store("versions").await;
    let (p, _) = product(&s).await;
    let two = s.add_release(p.id, "0.2", "what it brings").await.unwrap();
    let ten = s.made_release(p.id, Number(0, 10, 0)).await.unwrap();
    assert_eq!(s.made_release(p.id, Number(0, 10, 0)).await.unwrap(), ten);
    assert_eq!(s.releases(p.id).await.unwrap().iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["0.10.0", "0.2.0"]);
    let day = chrono::NaiveDate::from_ymd_opt(2030, 1, 2);
    s.edit_release(two, &ReleaseEdit { name: Some("0.3.0".into()), description: Some("more".into()), due_on: Some(day) }).await.unwrap();
    s.edit_release(two, &ReleaseEdit::default()).await.unwrap();
    assert_eq!(s.release(two).await.unwrap().due_on, day);
    let r = s.release(two).await.unwrap();
    assert_eq!((r.name.as_str(), r.description.as_str(), r.tickets), ("0.3.0", "more", 0));
    let empty = s.add_release(p.id, "0.4.0", "").await.unwrap();
    s.remove_release(empty).await.unwrap();

    let t = ticket(&s, "In it").await;
    s.plan_into(t.id, t.release_id, two).await.unwrap();
    assert!(s.remove_release(two).await.is_err());
    s.finish_release(two, "notes", Some("tag"), None).await.unwrap();
    let r = s.release(two).await.unwrap();
    assert_eq!((r.notes.as_str(), r.commit_hash.as_deref(), r.tickets, r.released_at.is_some()), ("notes", Some("tag"), 1, true));
    // One that is out keeps its day, takes no ticket and stays.
    assert!(s.edit_release(two, &ReleaseEdit { due_on: Some(None), ..ReleaseEdit::default() }).await.is_err());
    let another = ticket(&s, "Too late").await;
    let refused = s.edit_ticket(another.id, &store::tickets::Edit { release_id: Some(Some(two)), ..Default::default() }, "person").await.unwrap_err();
    assert!(refused.to_string().contains("takes no more tickets"), "{refused}");
    assert_eq!(s.tickets(&store::tickets::Filter { release: Some(two), ..Default::default() }).await.unwrap().len(), 1);
    // A change in use after the newest finished version.
    let after = ticket(&s, "After it").await;
    s.merged(after.id, p.id, "m").await.unwrap();
    s.set_status(after.id, Status::Done, Some(Resolution::Done), "mandalia").await.unwrap();
    let card = s.products().await.unwrap().remove(0);
    assert_eq!((card.version.as_deref(), card.later), (Some("0.3.0"), 1));

    let planned = s.planned(p.id).await.unwrap();
    let done = planned.iter().find(|x| x.id == after.id).unwrap();
    assert_eq!((done.done, done.backlog, done.repair, done.says.as_str(), done.item().merged), (true, false, false, "After it", true));
    assert!(s.versions_from(p.id).await.unwrap() <= Utc::now());
    assert!(s.last_version_try(p.id).await.unwrap().is_none());
    let a = s.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Version, model: None, fresh: false }).await.unwrap().unwrap();
    s.input_commit(a.id, "from").await.unwrap();
    s.finish(a.id, Outcome::Ok, &End::default()).await.unwrap();
    let (outcome, commit, when) = s.last_version_try(p.id).await.unwrap().unwrap();
    assert_eq!((outcome, commit.as_deref(), when.is_some()), (Some(Outcome::Ok), Some("from"), true));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_field_the_person_empties_is_mandalias_again() {
    let s = store("emptied").await;
    let (p, _) = product(&s).await;
    let (one, two) = (s.add_release(p.id, "0.1.0", "").await.unwrap(), s.add_release(p.id, "0.2.0", "").await.unwrap());
    let mut ids = vec![];
    for title in ["Emptied", "Kept", "Waited for"] {
        let mut new = new_ticket("KEY", title);
        new.status = Some(Status::Todo);
        ids.push(s.add_ticket(&new, "person").await.unwrap());
    }
    let (emptied, kept, waited) = (ids[0], ids[1], ids[2]);
    let today = Utc::now().date_naive();
    let set = |due_on, release_id| Edit { due_on: Some(due_on), release_id: Some(release_id), ..Edit::default() };
    s.edit_ticket(emptied, &set(Some(today), Some(one)), "person").await.unwrap();
    s.edit_ticket(kept, &set(Some(today), Some(one)), "person").await.unwrap();
    s.edit_ticket(waited, &Edit { release_id: Some(Some(two)), ..Edit::default() }, "person").await.unwrap();
    s.edit_ticket(emptied, &set(None, None), "person").await.unwrap();
    s.settle(p.id, 1).await.unwrap();
    assert!(s.ticket(emptied).await.unwrap().due_on.is_some_and(|d| d >= today));

    s.link(emptied, waited, LinkKind::DependsOn, "person").await.unwrap();
    sqlx::query("update tickets set due_on = current_date - 1, due_worked_at = now() - interval '3 hours' where id = any($1)").bind(&ids[..2]).execute(&s.pool).await.unwrap();
    s.settle(p.id, 1).await.unwrap();
    let (mine, theirs) = (s.ticket(emptied).await.unwrap(), s.ticket(kept).await.unwrap());
    assert!(mine.due_on.is_some_and(|d| d >= today), "{:?}", mine.due_on);
    assert_eq!((mine.release_id, theirs.release_id), (Some(two), Some(one)));
    // The page of a version tells the two apart: only the person's own holds it up.
    assert!(!mine.release_by_person && theirs.release_by_person);
    assert!(theirs.due_on.is_some_and(|d| d < today));
    assert_eq!(s.overdue().await.unwrap(), [kept]);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_fields() {
    let s = store("fields").await;
    let (p, _) = product(&s).await;
    let mut new = new_ticket("KEY", "Only a title");
    new.status = Some(Status::Todo);
    let id = s.add_ticket(&new, "person").await.unwrap();
    assert_eq!(s.unfilled(p.id).await.unwrap().len(), 1);
    let (stage, version, area) = (Pick::New("Stage".into()), Pick::New("0.3.0".into()), Pick::New("Part".into()));
    s.assign(id, Judged { size: Some(3), milestone: Some(&stage), release: Some(&version), area: Some(&area) }).await.unwrap();
    s.describe(id, Some("text"), &[criterion("seen")]).await.unwrap();
    s.settle(p.id, 1).await.unwrap();
    let t = s.ticket(id).await.unwrap();
    assert!(t.lacks.is_empty(), "{:?}", t.lacks);
    assert!(s.unfilled(p.id).await.unwrap().is_empty());
    let known = s.known(p.id).await.unwrap();
    assert_eq!((known.milestones.len(), known.areas.len(), known.finished), (1, 1, None));
    assert!(s.fills(p.id).await.unwrap().is_empty());

    s.finished_through(p.id, "0.1.0", &[]).await.unwrap();
    assert_eq!(s.known(p.id).await.unwrap().finished, Some(Number(0, 1, 0)));
    s.set_status(id, Status::Done, Some(Resolution::Done), "mandalia").await.unwrap();
    s.release_done(p.id, "0.2.0", &[t.key]).await.unwrap();
    let went = s.release(s.ticket(id).await.unwrap().release_id.unwrap()).await.unwrap();
    assert_eq!((went.name.as_str(), went.released_at.is_some()), ("0.2.0", true));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_github() {
    let s = store("github").await;
    let (p, _) = product(&s).await;
    assert_eq!(s.mirrored().await.unwrap().len(), 1);

    let mut m = s.mirror(p.id).await.unwrap();
    assert!(m.on);
    (m.id, m.name, m.sent, m.sent_at, m.note) = (Some(7), Some("me/it".into()), Some("c0".into()), Some(Utc::now()), Some("note".into()));
    m.state.0.found = vec!["print".into()];
    m.state.0.declined = Some("theirs".into());
    s.save_mirror(p.id, &m).await.unwrap();
    let back = s.mirror(p.id).await.unwrap();
    assert_eq!((back.id, back.name.as_deref(), back.sent.as_deref(), back.note.as_deref(), &back.state.0), (Some(7), Some("me/it"), Some("c0"), Some("note"), &m.state.0));
    assert_eq!(s.product("KEY").await.unwrap().github_url.as_deref(), Some("https://github.com/me/it"));

    // The names stay with the row, and a name the repository had before stays one of its package's.
    (m.name, m.given, m.named) = (Some("me/new".into()), Some("new".into()), Some("new".into()));
    s.save_mirror(p.id, &m).await.unwrap();
    s.save_mirror(p.id, &m).await.unwrap();
    let back = s.mirror(p.id).await.unwrap();
    assert_eq!((back.given.as_deref(), back.named.as_deref()), (Some("new"), Some("new")));
    let mut repos = s.package_repos().await.unwrap();
    repos.sort();
    assert_eq!(repos, [(p.id, "me/it".into()), (p.id, "me/new".into())]);

    // Repositories made before the names were noted: only a name like the product's own is taken for mandalia's.
    let (_, backfill) = include_str!("../migrations/0029_repository_names.sql").split_once("keep their\n-- name until the product is renamed.\n").unwrap();
    for (name, given) in [(p.slug.clone(), true), (format!("{}-2", p.slug), true), ("mine".into(), false), (format!("{}-old", p.slug), false)] {
        sqlx::query("update products set github_name = 'me/' || $1, github_given = null, github_named = null").bind(&name).execute(&s.pool).await.unwrap();
        sqlx::raw_sql(backfill).execute(&s.pool).await.unwrap();
        let back = s.mirror(p.id).await.unwrap();
        assert_eq!((back.given, back.named.is_some()), (given.then_some(name), given));
    }
    sqlx::query("update products set github_name = 'me/it', github_old = '{}'").execute(&s.pool).await.unwrap();

    s.allow_github(p.id).await.unwrap();
    let back = s.mirror(p.id).await.unwrap();
    assert_eq!((back.allowed.0, back.state.0.found, back.note), (vec!["print".to_string()], Vec::<String>::new(), None));

    s.github_question(p.id, &ask("Send?"), "why").await.unwrap();
    s.github_question(p.id, &ask("Again?"), "why").await.unwrap();
    assert_eq!(s.questions().await.unwrap().len(), 1);
    assert!(s.mirrored().await.unwrap().is_empty());
    // Asked again after "Not now": the question is over and the next try sends.
    s.switch_github(p.id, true, "gone").await.unwrap();
    let back = s.mirror(p.id).await.unwrap();
    assert_eq!((back.sent, back.state.0.declined, s.questions().await.unwrap().len()), (None, None, 0));
    // Only the package is published: it goes on while a question about the copy is open.
    s.set_publishing(p.id, Some(true), Some(true), None).await.unwrap();
    assert!(s.published().await.unwrap().is_empty(), "there is no repository for the package yet");
    s.made_package(p.id, 8, "me/it-cards").await.unwrap();
    assert_eq!(s.publishing(p.id).await.unwrap(), (true, None, true, Some(8), Some("me/it-cards".into())));
    assert_eq!(s.published().await.unwrap(), [(p.slug.clone(), "me/it-cards".into())]);
    let mut repos = s.package_repos().await.unwrap();
    repos.sort();
    assert_eq!(repos, [(p.id, "me/it".into()), (p.id, "me/it-cards".into())]);
    s.github_question(p.id, &ask("Send?"), "why").await.unwrap();
    assert_eq!(s.publishers().await.unwrap().len(), 1);
    s.set_publishing(p.id, Some(true), Some(false), None).await.unwrap();
    assert!(s.publishers().await.unwrap().is_empty());
    // Public or not stays when the copy is switched off, and goes with a repository that is forgotten.
    let public = async || s.product_by_id(p.id).await.unwrap().github_public;
    s.set_github_public(p.id, true).await.unwrap();
    s.switch_github(p.id, false, "gone").await.unwrap();
    assert!(!s.mirror(p.id).await.unwrap().on && public().await);
    s.switch_github(p.id, true, "gone").await.unwrap();
    assert!(public().await);
    s.switch_github(p.id, false, "gone").await.unwrap();
    let mut gone = s.mirror(p.id).await.unwrap();
    gone.note = Some("gone".into());
    s.save_mirror(p.id, &gone).await.unwrap();
    s.switch_github(p.id, true, "gone").await.unwrap();
    assert!(s.mirror(p.id).await.unwrap().id.is_none() && !public().await);
    s.switch_github(p.id, false, "gone").await.unwrap();
    assert_eq!(s.purpose(p.id).await.unwrap(), "");
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_sorting_and_repeats() {
    let s = store("sorting").await;
    let (p, _) = product(&s).await;
    let other = s.adopt_product("LIB", "library", "Library", "c0", true).await.unwrap();
    let from = ticket(&s, "Built").await;
    let mut found = vec![];
    for title in ["build it", "ask it", "same thing", "drop it"] {
        found.push(s.add_found(&from, p.id, title, "noticed").await.unwrap().id);
    }
    let elsewhere = s.add_found(&from, other.id, "for the library", "noticed").await.unwrap().id;
    assert!(s.comments(elsewhere).await.unwrap()[0].body.contains("KEY-1"));
    assert_eq!(s.unsorted(p.id).await.unwrap().len(), 5, "what was found and what it was found in");

    let check = s.file_repeat(&from, "1.0", "Check for it", "## The two cases\nboth").await.unwrap().unwrap();
    assert!(s.file_repeat(&from, "1.0", "Check again", "").await.unwrap().is_none());
    assert_eq!(s.filed_kinds(p.id).await.unwrap(), ["1.0"]);

    let a = s.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Sort, model: None, fresh: true }).await.unwrap().unwrap();
    assert!(s.products().await.unwrap()[0].sorting);
    let sorted = |id: usize, verdict| Sorted {
        ticket: format!("KEY-{id}"),
        verdict,
        why: "because".into(),
        into: None,
        title: None,
        body: None,
        priority: None,
        criteria: vec![criterion("so")],
        depends_on: vec![],
        question: None,
        size: None,
        milestone: None,
        release: None,
        area: None,
    };
    let mut items = vec![sorted(2, Verdict::Build), sorted(3, Verdict::Ask), sorted(4, Verdict::Same), sorted(5, Verdict::Drop), sorted(6, Verdict::Build)];
    (items[0].priority, items[0].depends_on) = (Some(Priority::High), vec!["KEY-1".into()]);
    items[1].question = Some(ask("Really?"));
    items[2].into = Some("KEY-1".into());
    items[4].body = Some("rewritten".into());
    s.apply_sorting(&a, &items).await.unwrap();
    s.apply_sorting(&a, &items).await.unwrap();
    let is = async |id: i64| s.ticket(id).await.unwrap();
    let t = is(found[0]).await;
    assert_eq!((t.status, t.priority, t.waits_for), (Status::Todo, Priority::High, vec!["KEY-1".to_string()]));
    assert_eq!(is(found[1]).await.status, Status::NeedsYou);
    assert_eq!(is(found[2]).await.resolution, Some(Resolution::Duplicate));
    assert_eq!(is(found[3]).await.resolution, Some(Resolution::Dropped));
    assert_eq!(is(check).await.body, "rewritten\n\n## The two cases\nboth");
    assert_eq!(s.comments(found[0]).await.unwrap().len(), 1);
    assert_eq!(s.steps_of(p.id, StepKind::Sort).await.unwrap()[0].outcome, Some(Outcome::Ok));

    let review = s.start(&start(&from, StepKind::Review)).await.unwrap().unwrap();
    let finding = Finding { blocking: false, claim: "c".into(), proof: "p".into(), same_as: Some("1.0".into()), name: None };
    s.finish(review.id, Outcome::Ok, &End { findings: Some(vec![finding]), ..End::default() }).await.unwrap();
    let (attempt, of, findings) = s.reviews(p.id).await.unwrap().remove(0);
    assert_eq!((attempt, of, findings.0[0].same_as.as_deref()), (review.id, from.id, Some("1.0")));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn sorting_can_correct_a_title() {
    let s = store("sorted_title").await;
    let (p, _) = product(&s).await;
    let from = ticket(&s, "Built").await;
    let mut keys = vec![];
    for title in ["build it", "ask it", "keep it", "drop it"] {
        let id = s.add_found(&from, p.id, title, "noticed").await.unwrap().id;
        keys.push(s.ticket(id).await.unwrap().key);
    }
    let question = r#""question":{"text":"a","options":[{"label":"x","effect":""},{"label":"y","effect":""}],"recommended":0}"#;
    let item = |i: usize, more: &str| {
        format!(r#"{{"ticket":"{}","why":"w","size":1,"milestone":"Later","release":"0.3.0","area":"Words","body":"b","criteria":[{{"kind":"screen","text":"t","run":null}}],{more}}}"#, keys[i])
    };
    let answer = |first: &str| {
        let items = [item(0, first), item(1, &format!(r#""verdict":"ask","title":"Add an export",{question}"#)), item(2, r#""verdict":"build""#), item(3, r#""verdict":"drop","title":"Not taken""#)];
        results::read::<SortAnswer>(&format!(r#"{{"items":[{}]}}"#, items.join(",")), 4, &[], &Default::default())
    };
    for bad in [String::new(), "x".repeat(results::TITLE + 1)] {
        assert!(answer(&format!(r#""verdict":"build","title":"{bad}""#)).is_err());
    }
    let items = answer(r#""verdict":"build","title":" Fix the export button ""#).unwrap().items;
    let a = s.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Sort, model: None, fresh: true }).await.unwrap().unwrap();
    s.apply_sorting(&a, &items).await.unwrap();
    let mut titles = vec![];
    for k in &keys {
        titles.push(s.ticket_by_key(k).await.unwrap().title);
    }
    assert_eq!(titles, ["Fix the export button", "Add an export", "keep it", "drop it"]);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn settings_with_a_theme_that_is_gone_can_still_be_saved() {
    let s = store("gone_theme").await;
    let saved = json!({ "person_name": "Ada", "colors": "gone", "typefaces": "clear", "text_size": "gone too", "light": "lamplight" });
    sqlx::query("insert into settings values ('all', $1)").bind(&saved).execute(&s.pool).await.unwrap();

    let mut now = s.settings().await.unwrap();
    let usual = Settings::default();
    assert_eq!(now, Settings { person_name: "Ada".into(), typefaces: "clear".into(), light: "lamplight".into(), ..usual });
    now.paused = true;
    s.save_settings(&now).await.unwrap();
    assert_eq!(s.settings().await.unwrap(), now);

    let refused = s.save_settings(&Settings { colors: "gone".into(), ..now.clone() }).await.unwrap_err();
    assert_eq!(refused.to_string(), "gone is not one of the choices for colors.");
    assert_eq!(s.settings().await.unwrap(), now);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn the_commands_of_system() {
    let s = store("system").await;
    let hunted = s.adopt_product("HUN", "hunted", "Hunted", "c0", true).await.unwrap();
    s.start_hunt(hunted.id, true).await.unwrap();
    assert!(s.open_hunts().await.unwrap()[0].by_hand);
    assert!(s.hunt_tickets().await.unwrap().is_empty());
    s.give_up_hunt(hunted.id, "").await.unwrap();
    let held = s.lock().await.unwrap();
    assert!(s.lock().await.is_err());
    drop(held);
    let (p, _) = product(&s).await;

    assert_eq!(s.settings().await.unwrap(), Settings::default());
    let mine =
        Settings { person_name: "Ada".into(), paused: true, terms_accepted_at: Some(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap().and_hms_opt(3, 4, 5).unwrap().and_utc()), ..Settings::default() };
    s.save_settings(&mine).await.unwrap();
    s.save_settings(&mine).await.unwrap();
    assert_eq!(s.settings().await.unwrap(), mine);
    s.keep("k", Some(&json!(1))).await.unwrap();
    s.keep("k", Some(&json!(2))).await.unwrap();
    assert_eq!(s.kept("k").await.unwrap(), Some(json!(2)));
    s.keep("k", None).await.unwrap();
    assert_eq!(s.kept("k").await.unwrap(), None);

    s.problem("f", "broke", "fix").await.unwrap();
    s.problem("f", "broke again", "fix").await.unwrap();
    let problem = s.problems().await.unwrap().remove(0);
    assert_eq!((problem.message.as_str(), problem.count), ("broke again", 2));
    s.solved("f").await.unwrap();
    assert!(s.problems().await.unwrap().is_empty());

    let nightly = |cron: &str| [("nightly".to_string(), cron.to_string(), "UTC".to_string(), "run".to_string(), None)];
    s.sync_schedules(p.id, &nightly("0 1 * * *")).await.unwrap();
    let id = s.schedules(Some(p.id)).await.unwrap()[0].id;
    s.schedule_next(id, Utc::now()).await.unwrap();
    s.schedule_ran(id, true, "out").await.unwrap();
    s.sync_schedules(p.id, &nightly("0 2 * * *")).await.unwrap();
    let job = s.schedules(None).await.unwrap().remove(0);
    assert_eq!((job.cron.as_str(), job.last_ok, job.last_output.as_deref(), job.next_run_at), ("0 2 * * *", Some(true), Some("out"), None));
    s.schedule_switch(id, false).await.unwrap();
    assert!(!s.schedules(None).await.unwrap()[0].enabled);
    s.sync_schedules(p.id, &[]).await.unwrap();
    assert!(s.schedules(None).await.unwrap().is_empty());

    s.save_view("Mine", "a=1").await.unwrap();
    s.save_view("Mine", "a=2").await.unwrap();
    let view = s.views().await.unwrap().remove(0);
    assert_eq!(view.query, "a=2");
    s.drop_view(view.id).await.unwrap();
    assert!(s.views().await.unwrap().is_empty());

    let rule = Rule { trigger: Trigger::DuePassed, only_types: vec![TicketType::Bug], actions: vec![Action::AddLabel { label: "late".into() }] };
    s.save_rule(None, "Late", &rule, true).await.unwrap();
    let id = s.rules().await.unwrap()[0].id;
    s.save_rule(Some(id), "Later", &rule, false).await.unwrap();
    let row = s.rules().await.unwrap().remove(0);
    assert_eq!((row.name.as_str(), row.enabled, row.rule.0.trigger), ("Later", false, Trigger::DuePassed));
    s.drop_rule(id).await.unwrap();
    assert!(s.rules().await.unwrap().is_empty());

    let before = s.last_event().await.unwrap();
    let mut t = new_ticket("KEY", "Late");
    t.estimate = Some(3);
    let t = s.add_ticket(&t, "person").await.unwrap();
    assert_eq!(s.events_after(before).await.unwrap()[0].kind, "ticket.created");
    assert_eq!(s.product_events(p.id).await.unwrap()[0].ticket_id, Some(t));
    let past = NaiveDate::from_ymd_opt(2000, 1, 1);
    s.edit_ticket(t, &Edit { due_on: Some(past), ..Edit::default() }, "person").await.unwrap();
    assert_eq!(s.overdue().await.unwrap(), [t]);
    s.note(Some(p.id), Some(t), "mandalia", "ticket.overdue", json!({})).await.unwrap();
    assert!(s.overdue().await.unwrap().is_empty());

    let stage = s.add_milestone(p.id, &NewMilestone::named("Stage")).await.unwrap();
    assert!(s.told_milestones().await.unwrap().is_empty());
    s.edit_ticket(t, &Edit { milestone_id: Some(Some(stage)), ..Edit::default() }, "person").await.unwrap();
    s.set_status(t, Status::Done, Some(Resolution::Done), "mandalia").await.unwrap();
    assert_eq!(s.told_milestones().await.unwrap().len(), 1);
    assert!(s.told_milestones().await.unwrap().is_empty());

    assert_eq!(s.milestones_to_try().await.unwrap()[0].id, stage);
    s.edit_milestone(stage, &MilestoneEdit { tried: Some(true), ..MilestoneEdit::default() }).await.unwrap();
    assert!(s.milestones_to_try().await.unwrap().is_empty());
    // Finished again, it is asked about again.
    for finished in [false, true] {
        s.edit_milestone(stage, &MilestoneEdit { finished: Some(finished), ..MilestoneEdit::default() }).await.unwrap();
    }
    assert_eq!(s.milestones_to_try().await.unwrap().len(), 1);

    assert_eq!(s.remembered("key").await.unwrap(), None);
    s.remember("key", 201, &json!({ "a": 1 })).await.unwrap();
    assert_eq!(s.remembered("key").await.unwrap(), Some((201, json!({ "a": 1 }))));

    s.publish_question(p.id, QuestionKind::Publish, &ask("Publish?"), "why").await.unwrap();
    s.publish_question(p.id, QuestionKind::PublishNew, &ask("Publish anew?"), "why").await.unwrap();
    assert_eq!(s.questions().await.unwrap().len(), 1);
    let until = Utc::now() - Duration::minutes(1);
    s.usage_question(&ask("Use the reserve?"), until).await.unwrap();
    // A question without a product is not among those of a removed one.
    let overdue = s.overdue_questions().await.unwrap();
    assert_eq!(overdue.iter().map(|q| q.kind).collect::<Vec<_>>(), [QuestionKind::Usage]);

    // Nothing of a removed product is left to try: Home would have no row to take it off with.
    assert_eq!(s.milestones_to_try().await.unwrap().len(), 1);
    s.remove_product(p.id).await.unwrap();
    assert!(s.milestones_to_try().await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs a database"]
async fn tests_cover_the_state_of_a_milestone_finishing_it_with_its_last_ticket_opening_it_again_when_a_ticket_is_added_and_removing_one_with_open_tickets() {
    use domain::milestones::MilestoneState::{Finished, GoingOn, NotStarted};
    let s = store("milestones").await;
    let (p, _) = product(&s).await;
    let first = s.add_milestone(p.id, &NewMilestone { name: "First".into(), description: " A list. ".into(), ..NewMilestone::default() }).await.unwrap();
    let next = s.add_milestone(p.id, &NewMilestone::named("Next")).await.unwrap();
    let state = async |id| s.milestone(id).await.unwrap().state;
    let put = async |t: i64, m: Option<i64>| s.edit_ticket(t, &Edit { milestone_id: Some(m), ..Edit::default() }, "person").await;
    let close = async |t: i64, how| s.set_status(t, Status::Done, Some(how), "mandalia").await.unwrap();

    assert_eq!((state(first).await, s.milestone(first).await.unwrap().description.as_str()), (NotStarted, "A list."));
    let a = ticket(&s, "A").await.id;
    let b = ticket(&s, "B").await.id;
    for t in [a, b] {
        put(t, Some(first)).await.unwrap();
    }
    assert_eq!(state(first).await, NotStarted);
    s.set_status(a, Status::InProgress, None, "mandalia").await.unwrap();
    let m = s.milestone(first).await.unwrap();
    assert_eq!((m.state, m.open, m.building, m.done, m.points_building, m.points_waiting), (GoingOn, 2, 1, 0, 1, 1));

    // Finished with its last ticket, also when that one is dropped, and told about once.
    close(a, Resolution::Done).await;
    assert_eq!(state(first).await, GoingOn);
    close(b, Resolution::Dropped).await;
    assert_eq!((state(first).await, s.milestone(first).await.unwrap().finished_at.is_some()), (Finished, true));
    assert_eq!(s.told_milestones().await.unwrap().len(), 1);
    assert_eq!(s.known(p.id).await.unwrap().milestones.iter().map(|m| m.0).collect::<Vec<_>>(), [next]);

    // Opened again when a ticket is added, by moving one in, by filing one and by reopening one.
    let c = ticket(&s, "C").await.id;
    put(c, Some(first)).await.unwrap();
    assert_eq!(state(first).await, GoingOn);
    close(c, Resolution::Done).await;
    let mut d = new_ticket("KEY", "D");
    d.milestone_id = Some(first);
    let d = s.add_ticket(&d, "person").await.unwrap();
    assert_eq!(state(first).await, GoingOn);
    close(d, Resolution::Done).await;
    assert_eq!(state(first).await, Finished);
    s.set_status(d, Status::Todo, None, "person").await.unwrap();
    assert_eq!(state(first).await, GoingOn);

    // By the person: open tickets need a place to go, and an opened one stays open.
    let finish = |open_to| MilestoneEdit { finished: Some(true), open_to, ..MilestoneEdit::default() };
    assert!(s.edit_milestone(first, &finish(None)).await.is_err());
    s.edit_milestone(first, &finish(Some(Some(next)))).await.unwrap();
    assert_eq!((state(first).await, s.ticket(d).await.unwrap().milestone_id), (Finished, Some(next)));
    s.edit_milestone(first, &MilestoneEdit { finished: Some(false), ..MilestoneEdit::default() }).await.unwrap();
    assert_eq!(state(first).await, GoingOn);

    s.order_milestones(p.id, &[next, first]).await.unwrap();
    assert_eq!(s.milestones(Some(p.id)).await.unwrap().iter().map(|m| m.id).collect::<Vec<_>>(), [next, first]);

    // Taken out, a ticket stays out: what mandalia fills in passes it by.
    put(d, None).await.unwrap();
    s.settle(p.id, 1).await.unwrap();
    s.assign(d, Judged { milestone: Some(&Pick::Id(next)), ..Judged::default() }).await.unwrap();
    let out = s.ticket(d).await.unwrap();
    assert_eq!((out.milestone_id, out.lacks.contains(&domain::fields::Field::Milestone)), (None, false));
    put(d, Some(next)).await.unwrap();

    // Removing one with open tickets asks where they go.
    assert!(s.remove_milestone(next, None).await.is_err());
    assert!(s.remove_milestone(next, Some(Some(next))).await.is_err());
    s.remove_milestone(next, Some(Some(first))).await.unwrap();
    assert_eq!(s.ticket(d).await.unwrap().milestone_id, Some(first));
    s.remove_milestone(first, Some(None)).await.unwrap();
    assert!(s.milestones(Some(p.id)).await.unwrap().is_empty());
    let left = s.ticket(d).await.unwrap();
    assert_eq!((left.milestone_id, left.no_milestone), (None, true));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn tests_cover_a_new_product_a_removed_one_two_changes_at_the_same_moment_and_that_the_next_ticket_chosen_is_the_same_before_and_after_reordering() {
    let s = store("product_order").await;
    let shown = async || s.products_as_shown().await.unwrap().iter().map(|c| c.product.id).collect::<Vec<_>>();
    let mut ids = vec![];
    for (key, folder) in [("ONE", "one"), ("TWO", "two"), ("SIX", "six")] {
        ids.push(s.adopt_product(key, folder, folder, "c0", true).await.unwrap().id);
        let mut new = new_ticket(key, "Waiting to be built");
        new.status = Some(Status::Todo);
        s.add_ticket(&new, "person").await.unwrap();
    }
    let [one, two, six] = ids[..] else { panic!("three products") };
    assert_eq!(shown().await, [one, two, six]);

    // What the engine goes by when it takes the next ticket.
    let next = async || {
        let (all, edges) = s.board().await.unwrap();
        let wants: Vec<Want> = ready(&all, &edges).iter().map(|t| Want { product: t.product, work: Work::Ticket(t.id) }).collect();
        let chosen = next_place(&wants, 1, &[], &s.last_worked().await.unwrap()).map(|i| wants[i].work);
        (chosen, s.products().await.unwrap().iter().map(|c| c.product.id).collect::<Vec<_>>())
    };
    let before = next().await;
    assert!(before.0.is_some());
    s.order_products(&[six, two, one]).await.unwrap();
    assert_eq!(shown().await, [six, two, one]);
    assert_eq!(next().await, before);

    let new = s.add_product("A page for my plants", "person").await.unwrap().id;
    assert_eq!(shown().await, [six, two, one, new]);
    s.remove_product(two).await.unwrap();
    assert_eq!(shown().await, [six, one, new]);

    // Each of two at once is whole: the last one wins, and nothing of the other stays.
    let (a, b) = ([new, six, one], [one, new, six]);
    for _ in 0..20 {
        let (x, y) = tokio::join!(s.order_products(&a), s.order_products(&b));
        x.unwrap();
        y.unwrap();
        let now = shown().await;
        assert!(now == a || now == b, "{now:?}");
    }
    // A window that does not know of a product yet, or still knows a removed one.
    s.order_products(&[two, one]).await.unwrap();
    assert_eq!(shown().await, [one, six, new]);
}

/// A product with the ticket being built that noticed something, and an open one in To do.
async fn noticing(name: &str) -> (Store, store::Product, store::Ticket, store::Ticket) {
    let s = store(name).await;
    let (p, _) = product(&s).await;
    // Built at least once, as every product is that something was noticed in.
    sqlx::query("update products set main_commit = 'c0'").execute(&s.pool).await.unwrap();
    let from = ticket(&s, "Built").await;
    let n = NewTicket { body: Some("It does nothing.".into()), criteria: Some(vec![criterion("The file is there")]), ..new_ticket("KEY", "Fix the export button on the word list") };
    let id = s.add_ticket(&n, "person").await.unwrap();
    let old = s.ticket(id).await.unwrap();
    (s, p, from, old)
}

async fn said(s: &Store, ticket: i64) -> Vec<String> {
    s.comments(ticket).await.unwrap().into_iter().map(|c| c.body).collect()
}

async fn count(s: &Store) -> usize {
    s.tickets(&Filter::default()).await.unwrap().len()
}

const AGAIN: &str = "Fix the export button on the word list by lamplight";

#[tokio::test]
#[ignore = "needs a database"]
async fn found_work_that_matches_an_open_ticket_of_the_product_adds_a_comment_there_and_files_no_ticket() {
    let (s, p, from, old) = noticing("found_match").await;
    let before = count(&s).await;
    let found = s.add_found(&from, p.id, AGAIN, "Seen in the dark.").await.unwrap();
    assert_eq!((found.id, count(&s).await), (old.id, before));
    let comments = said(&s, old.id).await;
    assert!(comments[0].contains("while building KEY-1") && comments[0].contains("Seen in the dark."), "{comments:?}");
    let now = s.ticket(old.id).await.unwrap();
    assert!(now.body.starts_with("It does nothing.\n\n## Also noticed\n- ") && now.body.contains(AGAIN), "{}", now.body);
    assert_eq!(now.criteria.0.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["The file is there", AGAIN]);
    // Both tickets say where it went, the one it was noticed in too.
    let told = found.added.unwrap();
    assert!(told.contains(&old.key) && said(&s, from.id).await == [told.clone()], "{told}");
    // A step tried again adds nothing twice, and what says nothing new leaves the text alone.
    s.add_found(&from, p.id, AGAIN, "Seen in the dark.").await.unwrap();
    assert_eq!((said(&s, old.id).await.len(), said(&s, from.id).await.len(), s.ticket(old.id).await.unwrap().criteria.0.len()), (1, 1, 2));
    // Another product's ticket is no match.
    let other = s.adopt_product("LIB", "library", "Library", "c0", true).await.unwrap();
    assert_ne!(s.add_found(&from, other.id, AGAIN, "").await.unwrap().id, old.id);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn found_work_that_matches_nothing_is_filed_as_before_with_every_field_filled() {
    let (s, p, from, old) = noticing("found_new").await;
    let before = count(&s).await;
    let found = s.add_found(&from, p.id, "Speed up the start page", "It takes 4 seconds.").await.unwrap();
    assert!(found.added.is_none() && count(&s).await == before + 1);
    let t = s.ticket(found.id).await.unwrap();
    assert_eq!((t.title.as_str(), t.body.as_str(), t.status, t.priority, t.reporter.as_str()), ("Speed up the start page", "It takes 4 seconds.", Status::Backlog, Priority::Low, "claude"));
    assert_eq!((t.criteria.0.len(), t.found_depth, t.parked, t.labels.clone()), (1, 1, false, vec!["found-while-building".to_string()]));
    assert_eq!((s.links(t.id).await.unwrap().len(), said(&s, old.id).await.len()), (0, 0));
    // Sorted, as noticed work is, it has every field.
    let a = s.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Sort, model: None, fresh: true }).await.unwrap().unwrap();
    let item = format!(
        r#"{{"ticket":"{}","verdict":"build","why":"w","size":1,"milestone":"Later","release":"0.3.0","area":"Words","body":"b","criteria":[{{"kind":"screen","text":"t","run":null}}]}}"#,
        t.key
    );
    s.apply_sorting(&a, &results::read::<SortAnswer>(&format!(r#"{{"items":[{item}]}}"#), 1, &[], &Default::default()).unwrap().items).await.unwrap();
    s.settle(p.id, 1).await.unwrap();
    assert_eq!(s.ticket(t.id).await.unwrap().lacks, []);
    // One that may be the same is filed too, and linked.
    let near = s.add_found(&from, p.id, "Fix the export button on the print page", "").await.unwrap();
    assert!(near.added.is_none() && near.id != old.id);
    let links = s.links(near.id).await.unwrap();
    assert_eq!(links.iter().map(|l| (l.kind, l.key.clone())).collect::<Vec<_>>(), [(LinkKind::RelatesTo, old.key.clone())]);
    assert_eq!(s.ticket(old.id).await.unwrap().body, old.body);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn found_work_that_matches_a_ticket_being_built_changes_neither_its_body_nor_its_conditions() {
    let (s, p, from, old) = noticing("found_built").await;
    let before = count(&s).await;
    let a = s.start(&start(&old, StepKind::Build)).await.unwrap().unwrap();
    let unchanged = async || {
        let now = s.ticket(old.id).await.unwrap();
        assert_eq!((now.body, now.criteria.0.len(), now.version), (old.body.clone(), 1, s.ticket(old.id).await.unwrap().version));
    };
    s.add_found(&from, p.id, AGAIN, "While it is built.").await.unwrap();
    unchanged().await;
    // Between its steps and in review too.
    s.finish(a.id, Outcome::Ok, &End::default()).await.unwrap();
    s.branch(old.id, "c1").await.unwrap();
    s.start(&start(&old, StepKind::Review)).await.unwrap().unwrap();
    s.add_found(&from, p.id, "Fix the export button on the word list on phones", "In review.").await.unwrap();
    unchanged().await;
    assert_eq!((said(&s, old.id).await.len(), count(&s).await), (2, before));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn work_too_far_from_the_plan_changes_no_ticket_that_would_be_built() {
    let (s, p, mut from, old) = noticing("found_far").await;
    from.found_depth = 2;
    s.add_found(&from, p.id, AGAIN, "").await.unwrap();
    assert_eq!(s.ticket(old.id).await.unwrap().body, old.body);
    assert!(said(&s, old.id).await[0].contains("until you add it yourself"));
    // Matching nothing, it waits for the person, as before.
    let new = s.add_found(&from, p.id, "Speed up the start page", "").await.unwrap();
    assert!(s.ticket(new.id).await.unwrap().parked);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn sorting_keeps_what_was_added_to_a_ticket() {
    let (s, p, from, _) = noticing("found_sorted").await;
    let first = s.add_found(&from, p.id, "Speed up the start page", "").await.unwrap().id;
    let a = s.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Sort, model: None, fresh: true }).await.unwrap().unwrap();
    // Added while sorting runs, after it read the ticket.
    s.add_found(&from, p.id, "Speed up the start page on phones", "").await.unwrap();
    let key = s.ticket(first).await.unwrap().key;
    let item = format!(
        r#"{{"ticket":"{key}","verdict":"build","why":"w","size":1,"milestone":"Later","release":"0.3.0","area":"Words","body":"Rewritten.","criteria":[{{"kind":"screen","text":"t","run":null}}]}}"#
    );
    let items = results::read::<SortAnswer>(&format!(r#"{{"items":[{item}]}}"#), 1, &[], &Default::default()).unwrap().items;
    s.apply_sorting(&a, &items).await.unwrap();
    let body = s.ticket(first).await.unwrap().body;
    assert!(body.starts_with("Rewritten.\n\n## Also noticed\n") && body.contains("on phones"), "{body}");
}

/// The body of a ticket for a check, as the engine writes it.
fn cases(one: &str, two: &str) -> String {
    format!("{}\n\n## The two cases\n\n### Found in KEY-3\n{one}\n\n### Found in KEY-9\n{two}\n", domain::repeats::ASKS)
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_check_that_names_the_same_mistake_is_added_to_its_ticket_with_its_cases() {
    let (s, _, from, _) = noticing("found_check").await;
    let first = s.file_repeat(&from, "1.0", "Add an automatic check for unlabelled export buttons", &cases("On the word list.", "On the start page.")).await.unwrap().unwrap();
    let before = count(&s).await;
    let again = async |kind: &str, text: &str| s.file_repeat(&from, kind, "Add an automatic check for unlabelled export button", text).await.unwrap();
    let more = cases("On the print page.", "In the settings.");
    assert_eq!(again("2.0", &more).await, Some(first));
    assert_eq!((count(&s).await, s.filed_kinds(from.product_id).await.unwrap().len()), (before, 2));
    // The builder is given the body and the conditions, not mandalia's comments.
    let t = s.ticket(first).await.unwrap();
    for case in ["On the word list.", "On the start page.", "On the print page.", "In the settings."] {
        assert!(t.body.contains(case), "{case} is not in {}", t.body);
    }
    assert!(t.criteria.0.len() == 2 && t.criteria.0[1].text.contains("cases noticed while building KEY-1"));
    // Under way, it changes no more.
    s.start(&start(&t, StepKind::Build)).await.unwrap().unwrap();
    assert_eq!(again("3.0", &cases("On a phone.", "By lamplight.")).await, Some(first));
    let now = s.ticket(first).await.unwrap();
    assert_eq!((now.body, now.criteria.0.len()), (t.body, 2));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn found_checks_for_unrelated_mistakes_each_get_a_ticket_with_their_cases() {
    let (s, _, from, _) = noticing("found_checks").await;
    let mut ids = vec![];
    for (kind, key, one, two) in [("1.0", 12, "The Due field forgets a half typed date.", "So does Start."), ("2.0", 31, "Publishing pushes passwords to GitHub.", "So does the backup.")] {
        let title = format!("Add an automatic check for a repeated review finding (KEY-{key})");
        let id = s.file_repeat(&from, kind, &title, &cases(one, two)).await.unwrap().unwrap();
        let t = s.ticket(id).await.unwrap();
        assert_eq!((t.title, t.body, t.criteria.0.len()), (title, cases(one, two), 1));
        assert!(s.links(id).await.unwrap().is_empty());
        ids.push(id);
    }
    assert_ne!(ids[0], ids[1]);
    assert!(!s.ticket(ids[0]).await.unwrap().body.contains("passwords"));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_moved_ticket_keeps_its_old_number() {
    let s = store("moves").await;
    let from = s.adopt_product("RIF", "rift", "Rift Study", "c0", true).await.unwrap();
    let to = s.adopt_product("PSC", "poroscope", "Poroscope", "c0", true).await.unwrap();
    s.add_ticket(&new_ticket("PSC", "Already there"), "person").await.unwrap();
    let id = s.add_ticket(&new_ticket("RIF", "Count the pores"), "person").await.unwrap();
    s.change_product(id, "PSC", "person").await.unwrap();
    for written in ["RIF-1", "rif-1", "PSC-2"] {
        let t = s.ticket_by_key(written).await.unwrap();
        assert_eq!((t.id, t.key.as_str(), t.product_id, t.old_keys), (id, "PSC-2", to.id, vec!["RIF-1".to_owned()]), "{written}");
    }
    assert_eq!(s.tickets(&Filter { q: Some("RIF-1".into()), ..Filter::default() }).await.unwrap().len(), 1);
    // It takes the places of the product it is in, and none of the one it left.
    let (left, here) = (s.add_component(from.id, "Pores").await.unwrap(), s.add_component(to.id, "Scope").await.unwrap());
    let why = s.edit_ticket(id, &Edit { component_id: Some(Some(left)), ..Edit::default() }, "person").await.unwrap_err().to_string();
    assert_eq!((why.as_str(), s.ticket(id).await.unwrap().component_id), ("That area is gone.", None));
    s.edit_ticket(id, &Edit { component_id: Some(Some(here)), ..Edit::default() }, "person").await.unwrap();
    assert_eq!(s.ticket(id).await.unwrap().component_id, Some(here));
    let group = s.add_ticket(&serde_json::from_value(json!({ "product": "RIF", "title": "Pores", "type": "epic" })).unwrap(), "person").await.unwrap();
    assert!(s.edit_ticket(id, &Edit { parent_id: Some(Some(group)), ..Edit::default() }, "person").await.is_err());
    assert!(s.add_ticket(&serde_json::from_value(json!({ "product": "RIF", "title": "Astray", "component_id": here })).unwrap(), "person").await.is_err());
    // The number is never another ticket's.
    let next = s.add_ticket(&new_ticket("RIF", "Next"), "person").await.unwrap();
    assert_eq!(s.ticket(next).await.unwrap().key, "RIF-3");
    // Back again, it has its first number, and the other one leads to it.
    s.change_product(id, "RIF", "person").await.unwrap();
    let t = s.ticket_by_key("PSC-2").await.unwrap();
    assert_eq!((t.key.as_str(), t.product_id, t.old_keys), ("RIF-1", from.id, vec!["PSC-2".to_owned()]));
    // A finished change waits for its version number, then moves and joins no version there.
    s.set_status(id, Status::Done, Some(Resolution::Done), "mandalia").await.unwrap();
    s.merged(id, from.id, "c1").await.unwrap();
    let why = s.change_product(id, "PSC", "person").await.unwrap_err().to_string();
    assert_eq!(why, "Its change has no version number yet. Move it once it has one.");
    let release = s.add_release(from.id, "0.2.0", "").await.unwrap();
    sqlx::query("update tickets set release_id = $2 where id = $1").bind(id).bind(release).execute(&s.pool).await.unwrap();
    s.finish_release(release, "", None, None).await.unwrap();
    s.change_product(id, "PSC", "person").await.unwrap();
    let t = s.ticket(id).await.unwrap();
    assert_eq!((t.key.as_str(), t.release_id, t.merged_commit), ("PSC-2", None, None));
    assert!(s.planned(to.id).await.unwrap().iter().all(|p| p.id != id));
}

/// A ticket of the product with this key, made `made` days ago. Finished, it was closed `closed`
/// hours ago after `took` hours of work.
async fn aged(s: &Store, product: &str, kind: &str, made: i32, closed: Option<(i32, Option<i32>)>) -> i64 {
    let id = s.add_ticket(&new_ticket(product, kind), "person").await.unwrap();
    sqlx::query("update tickets set type = $2, status = 'todo', created_at = now() - make_interval(days => $3) where id = $1").bind(id).bind(kind).bind(made).execute(&s.pool).await.unwrap();
    if let Some((closed, took)) = closed {
        sqlx::query("update tickets set status = 'done', resolution = 'done', closed_at = now() - make_interval(hours => $2), started_at = now() - make_interval(hours => $2 + $3) where id = $1")
            .bind(id)
            .bind(closed)
            .bind(took)
            .execute(&s.pool)
            .await
            .unwrap();
    }
    id
}

/// A step on the ticket that began this many days ago and took ten minutes.
async fn stepped(s: &Store, ticket: i64, kind: &str, outcome: &str, days: i32) {
    sqlx::query(
        "insert into attempts (product_id, ticket_id, kind, state, outcome, model, started_at, finished_at)
         select product_id, id, $2, 'finished', $3, 'claude-sonnet-5-6', now() - make_interval(days => $4), now() - make_interval(days => $4) + interval '10 minutes' from tickets where id = $1",
    )
    .bind(ticket)
    .bind(kind)
    .bind(outcome)
    .bind(days)
    .execute(&s.pool)
    .await
    .unwrap();
}

async fn run(s: &Store, sql: &'static str, id: i64) {
    sqlx::query(sql).bind(id).execute(&s.pool).await.unwrap();
}

#[tokio::test]
#[ignore = "needs a database"]
async fn tests_cover_every_figure_on_tickets_made_for_it_also_none_finished_one_day_old_reopened_dropped_and_undone() {
    let s = store("figures").await;
    let none = s.report(None, None, 30, "").await.unwrap();
    assert_eq!((none.finished, none.before, none.rest, none.days_left, none.middle, none.slow, none.tried), (0, None, 0, None, None, None, 0));
    assert!(none.over.is_empty() && none.took.is_empty() && none.stops.is_empty() && none.products.is_empty());
    assert!(none.days.len() == 7 && none.days.iter().all(|d| d.tickets.is_empty()));

    // One day old: nothing finished yet, then three things on the first day.
    let young = s.adopt_product("NEW", "young", "Young", "c0", true).await.unwrap();
    for _ in 0..2 {
        aged(&s, "NEW", "story", 1, None).await;
    }
    let r = s.report(Some(young.id), None, 30, "Europe/Zurich").await.unwrap();
    assert_eq!((r.finished, r.before, r.rest, r.days_left, r.middle, r.unit.as_str()), (0, None, 2, None, None, "hour"));
    assert!(r.over.len() > 20 && r.over.first().is_some_and(|p| p.known == 0) && r.over.last().is_some_and(|p| (p.known, p.finished) == (2, 0)));
    for hours in [1, 2, 3] {
        aged(&s, "NEW", "story", 1, Some((hours, Some(1)))).await;
    }
    let r = s.report(Some(young.id), None, 30, "no such zone").await.unwrap();
    assert_eq!((r.finished, r.before, r.rest, r.days_left, r.days.len()), (3, None, 2, None, 7));

    let (p, _) = product(&s).await;
    let before_period = aged(&s, "KEY", "story", 70, Some((40 * 24, Some(1)))).await;
    let first_time = aged(&s, "KEY", "story", 20, Some((3 * 24, Some(2)))).await;
    let sent_back = aged(&s, "KEY", "bug", 20, Some((2 * 24, Some(4)))).await;
    // Finished by hand: no start, so it says nothing about how long.
    aged(&s, "KEY", "task", 20, Some((24, None))).await;
    let waiting = aged(&s, "KEY", "task", 9, None).await;
    let building = aged(&s, "KEY", "task", 9, None).await;
    let asks = aged(&s, "KEY", "task", 9, None).await;
    let aside = aged(&s, "KEY", "task", 9, None).await;
    let dropped = aged(&s, "KEY", "task", 9, Some((5 * 24, Some(1)))).await;
    let reopened = aged(&s, "KEY", "task", 9, Some((5 * 24, Some(1)))).await;
    let undone = aged(&s, "KEY", "task", 9, Some((4 * 24, Some(1)))).await;
    let undoing = aged(&s, "KEY", "task", 4, None).await;
    run(&s, "update tickets set status = 'in_progress' where id = $1", building).await;
    run(&s, "update tickets set status = 'needs_you' where id = $1", asks).await;
    run(&s, "update tickets set status = 'backlog', parked = true where id = $1", aside).await;
    run(&s, "update tickets set resolution = 'dropped' where id = $1", dropped).await;
    s.set_status(reopened, Status::Todo, None, "person").await.unwrap();
    sqlx::query("update tickets set reverts = $2 where id = $1").bind(undoing).bind(undone).execute(&s.pool).await.unwrap();
    let pages = s.add_component(p.id, "Pages").await.unwrap();
    let stage = s.add_milestone(p.id, &NewMilestone::named("Stage")).await.unwrap();
    sqlx::query("update tickets set component_id = $2, milestone_id = $3 where id = $1").bind(waiting).bind(pages).bind(stage).execute(&s.pool).await.unwrap();
    stepped(&s, first_time, "build", "ok", 3).await;
    stepped(&s, sent_back, "build", "ok", 2).await;
    stepped(&s, sent_back, "check", "work", 2).await;
    // Before the period: counts neither as a stop nor as Claude's time in it.
    stepped(&s, before_period, "review", "work", 40).await;

    let r = s.report(Some(p.id), None, 30, "UTC").await.unwrap();
    assert_eq!((r.finished, r.before, r.building, r.waits), (3, Some(1), 1, 1));
    // Waiting, building, asking, reopened and the undoing one; three finished in two weeks.
    assert_eq!((r.rest, r.days_left, r.unit.as_str()), (5, Some(24), "week"));
    assert_eq!(r.over.last().map(|p| (p.known, p.finished)), Some((9, 4)));
    assert!(r.over.len() >= 10);
    let on: Vec<(usize, &str)> = r.days.iter().rev().enumerate().flat_map(|(ago, d)| d.tickets.iter().map(move |t| (ago, t.kind.as_str()))).collect();
    assert_eq!((r.days.len(), on), (30, vec![(1, "small"), (2, "repair"), (3, "new")]));
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert_eq!(r.took.len(), 2);
    assert!(near(r.took[0].hours, 2.0) && near(r.took[1].hours, 4.0) && r.middle.is_some_and(|m| near(m, 3.0)) && r.slow.is_some_and(|m| near(m, 3.8)));
    assert_eq!((r.passed, r.tried), (1, 2));
    assert_eq!(r.stops.iter().map(|s| (s.step, s.outcome, s.tickets)).collect::<Vec<_>>(), [(Some(StepKind::Check), Outcome::Work, 1)]);
    assert_eq!(r.areas.iter().map(|a| (a.name.as_str(), a.id, a.open)).collect::<Vec<_>>(), [("", None, 5), ("Pages", Some(pages), 1)]);
    assert_eq!(r.milestones.iter().map(|m| (m.id, m.name.as_str(), m.open)).collect::<Vec<_>>(), [(Some(stage), "Stage", 1)]);
    let mine = &r.products[0];
    assert_eq!((r.products.len(), mine.key.as_str(), mine.finished, mine.open, mine.waits), (2, "KEY", 3, 6, 1));
    assert!(mine.middle.is_some_and(|m| near(m, 3.0)) && near(mine.seconds, 1800.0));

    let narrowed = s.report(Some(p.id), Some(stage), 30, "UTC").await.unwrap();
    assert_eq!((narrowed.finished, narrowed.rest, narrowed.over.last().map(|p| p.known)), (0, 1, Some(1)));
    let all = s.report(None, None, 30, "UTC").await.unwrap();
    assert_eq!((all.finished, all.rest, all.areas.len(), all.milestones.len()), (6, 7, 0, 0));
}

#[tokio::test]
#[ignore = "needs a database"]
async fn tests_cover_joining_two_areas_and_removing_one_with_tickets_no_ticket_is_left_without_an_area() {
    let s = store("areas").await;
    let (p, _) = product(&s).await;
    let other = s.adopt_product("OTH", "other", "Other", "c0", true).await.unwrap();
    let elsewhere = s.add_component(other.id, "Elsewhere").await.unwrap();
    let (screens, pages, words) = (s.add_component(p.id, "Screens").await.unwrap(), s.add_component(p.id, "Pages").await.unwrap(), s.add_component(p.id, "Words").await.unwrap());
    let ticket = async |title: &str, area: i64, kind: &str| {
        let new = serde_json::from_value(json!({ "product": p.key, "title": title, "component_id": area, "type": kind })).unwrap();
        s.add_ticket(&new, "person").await.unwrap()
    };
    let (a, b, c) = (ticket("Draw it", screens, "bug").await, ticket("Turn the page", pages, "task").await, ticket("Group", pages, "epic").await);
    s.move_ticket(b, Status::Done, Some(Resolution::Dropped), None, "person").await.unwrap();
    let area = async |id: i64| s.areas(p.id).await.unwrap().into_iter().find(|x| x.id == id);
    let row = area(screens).await.unwrap();
    assert_eq!((row.open, row.done, row.bugs, row.changed_at.is_some()), (1, 0, 1, true));
    // Groups and dropped tickets are not counted, but they are in the area all the same.
    let row = area(pages).await.unwrap();
    assert_eq!((row.open, row.done, row.changed_at), (0, 0, None));
    assert_eq!(s.tickets(&Filter { area: Some(screens), ..Filter::default() }).await.unwrap().len(), 1);

    let lineless: Vec<_> = s.undescribed(p.id).await.unwrap().into_iter().map(|x| x["name"].clone()).collect();
    assert_eq!(lineless, [json!("Screens"), json!("Pages")]);
    s.describe_area(p.id, screens, " What is seen. ").await.unwrap();
    s.describe_area(p.id, screens, "Never over one.").await.unwrap();
    assert_eq!(area(screens).await.unwrap().description, "What is seen.");
    assert!(s.known(p.id).await.unwrap().areas.contains(&(screens, "Screens (What is seen.)".into())));

    let rename = |name: &str| AreaEdit { name: Some(name.into()), description: None };
    assert!(s.edit_area(words, &rename("screens")).await.is_err(), "the name is taken");
    assert!(s.edit_area(words, &rename(" ")).await.is_err());
    s.edit_area(words, &rename("Wording")).await.unwrap();
    assert_eq!(area(words).await.unwrap().name, "Wording");

    // With tickets, even only uncounted ones, it goes only when they have somewhere to go.
    assert!(s.remove_area(pages, None).await.is_err());
    assert!(s.remove_area(pages, Some(pages)).await.is_err());
    assert!(s.remove_area(pages, Some(elsewhere)).await.is_err());
    // Joining
    s.remove_area(pages, Some(screens)).await.unwrap();
    assert!(area(pages).await.is_none());
    for id in [a, b, c] {
        assert_eq!(s.ticket(id).await.unwrap().component_id, Some(screens));
    }
    // Removing one with tickets
    s.remove_area(screens, Some(words)).await.unwrap();
    for id in [a, b, c] {
        assert_eq!(s.ticket(id).await.unwrap().component_id, Some(words));
    }
    let empty = s.add_component(p.id, "Empty").await.unwrap();
    s.remove_area(empty, None).await.unwrap();
}
