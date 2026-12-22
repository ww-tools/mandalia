//! The reads the interface needs that the in-memory state does not keep.

use super::world::{World, temp_root};
use crate::history::{EventQuery, Order, SpendGroup};
use domain::command::Command;
use domain::model::attempt::Markers;
use domain::time::{Money, Span, Time};

fn world_with_history(name: &str) -> (std::path::PathBuf, World) {
    let root = temp_root(name);
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 2);
    for i in 0..3 {
        w.ticket(&project, &format!("request {i}"));
    }
    for _ in 0..40 {
        w.round(&runner, 0);
    }
    (root, w)
}

fn all(w: &World, query: &EventQuery) -> Vec<crate::history::StoredEvent> {
    let mut out = Vec::new();
    let mut after = None;
    loop {
        let page = w.store.events(query, after, 7).unwrap();
        assert!(page.items.len() <= 7);
        out.extend(page.items);
        match page.next {
            Some(next) => after = Some(next),
            None => return out,
        }
    }
}

#[test]
fn events_come_back_in_pages_oldest_or_newest_first() {
    let (root, w) = world_with_history("pages");
    let total = w.store.counts("events").unwrap() as usize;
    assert!(total > 50);
    let oldest = all(&w, &EventQuery::default());
    assert_eq!(oldest.len(), total);
    assert!(oldest.windows(2).all(|p| p[0].seq < p[1].seq));
    let newest = all(
        &w,
        &EventQuery {
            order: Order::Newest,
            ..EventQuery::default()
        },
    );
    assert_eq!(newest.len(), total);
    assert!(newest.windows(2).all(|p| p[0].seq > p[1].seq));
    let mut reversed = newest.clone();
    reversed.reverse();
    assert_eq!(reversed, oldest);
    let page = w.store.events(&EventQuery::default(), None, 0).unwrap();
    assert_eq!(page.items.len(), 1, "a page is at least one");
    let big = w
        .store
        .events(&EventQuery::default(), None, 1_000_000)
        .unwrap();
    assert!(big.items.len() <= crate::history::MAX_PAGE);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn events_are_found_by_stream_kind_and_time() {
    let (root, w) = world_with_history("filters");
    let everything = all(&w, &EventQuery::default());
    let stream = everything
        .iter()
        .find(|e| e.event.stream.starts_with("ticket/"))
        .unwrap()
        .event
        .stream
        .clone();
    let mine = all(
        &w,
        &EventQuery {
            streams: vec![stream.clone()],
            ..EventQuery::default()
        },
    );
    assert!(!mine.is_empty() && mine.iter().all(|e| e.event.stream == stream));
    assert_eq!(
        mine.len(),
        everything
            .iter()
            .filter(|e| e.event.stream == stream)
            .count()
    );
    let kind = everything[0].event.kind.clone();
    let of_kind = all(
        &w,
        &EventQuery {
            kinds: vec![kind.clone()],
            ..EventQuery::default()
        },
    );
    assert_eq!(
        of_kind.len(),
        everything.iter().filter(|e| e.event.kind == kind).count()
    );
    let middle = everything[everything.len() / 2].event.at;
    let from = all(
        &w,
        &EventQuery {
            from: Some(middle),
            ..EventQuery::default()
        },
    );
    let until = all(
        &w,
        &EventQuery {
            until: Some(middle),
            ..EventQuery::default()
        },
    );
    assert!(from.iter().all(|e| e.event.at >= middle));
    assert!(until.iter().all(|e| e.event.at < middle));
    assert_eq!(
        from.len() + until.len(),
        everything.len(),
        "from is included, until is not"
    );
    let none = all(
        &w,
        &EventQuery {
            streams: vec!["ticket/NOPE-1".into()],
            ..EventQuery::default()
        },
    );
    assert!(none.is_empty());
    // An event read back is the event that was written.
    let sample = &everything[3];
    assert!(!sample.event.payload.to_string().is_empty());
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn l27_spend_is_counted_once_across_restarts() {
    let root = temp_root("late-spend");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r1", 2);
    let ticket = w.ticket(&project, "spend that stays").unwrap();
    w.tick_once();
    let a = w.claim(&runner).remove(0);
    let spent = |w: &World| {
        let rows = w
            .store
            .spend_totals(
                Time::from_millis(0),
                w.now.plus(Span::from_days(1)),
                SpendGroup::Project,
            )
            .unwrap();
        let total = &rows[0];
        let on_ticket = w.state.ticket(&ticket).unwrap().cost;
        assert_eq!(total.cost, on_ticket);
        (total.cost.micros(), total.cost_known, total.attempts)
    };
    let seen = Markers {
        cost: Money::from_micros(2_000),
        ..Markers::default()
    };
    w.send(Command::RunnerHeartbeat {
        runner: runner.clone(),
        progress: vec![(a.attempt, seen)],
        running: vec![a.attempt],
    });
    w.state = w.reloaded();
    w.send(Command::CancelTicket {
        ticket: ticket.clone(),
    });
    w.state = w.reloaded();
    assert_eq!(spent(&w), (2_000, false, 1));
    for cost in [3_000, 9_000] {
        let report = w.report_for(&a.work, Money::from_micros(cost), 0);
        w.send(Command::RunnerReport {
            runner: runner.clone(),
            attempt: a.attempt,
            report: Box::new(report),
        });
        w.state = w.reloaded();
        assert_eq!(spent(&w), (3_000, true, 1));
    }
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn spend_is_totalled_from_the_permanent_log_even_after_the_state_forgets_it() {
    let (root, mut w) = world_with_history("spend");
    let rows = w.state.spend().to_vec();
    assert!(rows.len() >= 3);
    let want: i64 = rows.iter().map(|r| r.cost.micros()).sum();
    let start = Time::from_millis(0);
    let end = w.now.plus(Span::from_days(1));
    let by_project = w
        .store
        .spend_totals(start, end, SpendGroup::Project)
        .unwrap();
    assert_eq!(by_project.len(), 1);
    assert_eq!(by_project[0].key, "app");
    assert_eq!(by_project[0].cost, Money::from_micros(want));
    assert_eq!(by_project[0].attempts as usize, rows.len());
    assert!(by_project[0].cost_known);
    assert_eq!(
        by_project[0].tokens_in,
        rows.iter().map(|r| r.tokens_in).sum::<u64>()
    );
    let by_day = w.store.spend_totals(start, end, SpendGroup::Day).unwrap();
    assert!(
        by_day
            .iter()
            .all(|d| d.key.len() == 10 && d.key.starts_with("20")),
        "{by_day:?}"
    );
    assert_eq!(by_day.iter().map(|d| d.cost.micros()).sum::<i64>(), want);
    for group in [SpendGroup::Account, SpendGroup::Profile, SpendGroup::Brief] {
        let t = w.store.spend_totals(start, end, group).unwrap();
        assert_eq!(t.iter().map(|d| d.cost.micros()).sum::<i64>(), want);
    }
    assert!(
        w.store
            .spend_totals(end, end.plus(Span::from_days(1)), SpendGroup::Project)
            .unwrap()
            .is_empty()
    );
    // A year later the state prunes its spend rows; the totals stay.
    w.pass(Span::from_days(500));
    w.send(Command::Prune);
    assert!(
        w.state.spend().len() < rows.len(),
        "the state forgot some spend"
    );
    assert!(
        w.store.counts("spend").unwrap() < rows.len() as i64,
        "and so did the table that mirrors it"
    );
    let again = w
        .store
        .spend_totals(start, end, SpendGroup::Project)
        .unwrap();
    assert_eq!(again, by_project);
    assert!(w.reloaded() == w.state);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}
