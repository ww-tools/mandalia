//! What milestone 2 left open: replay rows read back by tick, a request key saved with no
//! changes, an outbox row that keeps its own count of tries, and backups ordered by a counter.

use super::world::{World, temp_root};
use crate::backup::BEFORE_MIGRATION;
use crate::error::StoreError;
use crate::persist::Idempotency;
use domain::command::Command;
use domain::state::{Changes, EntityRef};
use domain::time::{Span, Time};

fn key(name: &str, request: &str, at: Time) -> Idempotency {
    Idempotency {
        key: name.to_string(),
        request: request.to_string(),
        at,
        response: format!("answer to {request}"),
    }
}

#[test]
fn replay_rows_are_read_back_by_tick_range_a_page_at_a_time() {
    let root = temp_root("replay-rows");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    for i in 0..30 {
        w.ticket(&project, &format!("request {i}"));
    }
    let last = w.tick;
    assert!(last > 30);
    // Every row of ticks 10 to 24, three at a time, in the order they were written.
    let mut rows = Vec::new();
    let mut after = None;
    let mut pages = 0;
    loop {
        let page = w.store.replay_rows(10, 24, after, 3).unwrap();
        assert!(page.items.len() <= 3);
        rows.extend(page.items);
        pages += 1;
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(pages, 5, "fifteen rows in pages of three");
    let ticks: Vec<u64> = rows.iter().map(|r| r.tick).collect();
    assert_eq!(ticks, (10..=24).collect::<Vec<u64>>());
    assert!(
        rows.iter().all(|r| r.input.contains("create_ticket")
            || r.input.contains("add_project")
            || r.input.contains("tick")),
        "the rows hold the commands that were recorded"
    );
    // The whole range at once, and a range with nothing in it.
    assert_eq!(
        w.store
            .replay_rows(0, last, None, 1_000)
            .unwrap()
            .items
            .len() as u64,
        last
    );
    let none = w.store.replay_rows(last + 5, last + 9, None, 10).unwrap();
    assert!(none.items.is_empty() && none.next.is_none());
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_request_key_is_saved_with_no_changes_and_answers_the_same_every_time() {
    let root = temp_root("key-only");
    let mut w = World::new(&root);
    w.project("app", "APP");
    let before = w.store.table_sums().unwrap();
    let saved = key("refused-once", "request-a", w.now);
    w.store.remember_key(&saved).unwrap();
    assert_eq!(
        w.store.idempotent("refused-once").unwrap().as_deref(),
        Some("answer to request-a")
    );
    // Nothing but the key changed.
    let after = w.store.table_sums().unwrap();
    let changed: Vec<&String> = after
        .iter()
        .filter(|(table, sum)| before.get(*table) != Some(*sum))
        .map(|(table, _)| table)
        .collect();
    assert_eq!(changed, vec!["idempotency"]);
    // The same request again is known; another request under the key is a conflict.
    assert!(matches!(
        w.store.remember_key(&saved),
        Err(StoreError::KeyUsed(_))
    ));
    assert!(matches!(
        w.store
            .remember_key(&key("refused-once", "request-b", w.now)),
        Err(StoreError::KeyConflict(_))
    ));
    assert_eq!(
        w.store.idempotent("refused-once").unwrap().as_deref(),
        Some("answer to request-a"),
        "the first answer stays"
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_request_key_whose_write_fails_is_not_half_saved() {
    let root = temp_root("key-fails");
    let mut w = World::new(&root);
    for statement in 0..2 {
        w.store.fail_at_statement(Some(statement));
        let saved = key(&format!("k-fail-{statement}"), "request-a", w.now);
        assert!(w.store.remember_key(&saved).is_err());
        assert_eq!(w.store.idempotent(&saved.key).unwrap(), None);
    }
    w.store.fail_at_statement(None);
    w.store.remember_key(&key("k-ok", "r", w.now)).unwrap();
    assert!(w.store.idempotent("k-ok").unwrap().is_some());
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_retry_counted_in_the_outbox_survives_a_save_of_the_states_older_copy() {
    let root = temp_root("retry-kept");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 3);
    w.ticket(&project, "request");
    let id = loop {
        w.tick_once();
        for a in w.claim(&runner) {
            let report = w.report_for(&a.work, domain::time::Money::ZERO, 0);
            w.send(Command::RunnerReport {
                runner: runner.clone(),
                attempt: a.attempt,
                report: Box::new(report),
            });
        }
        if let Some(effect) = w.store.claim_next(w.now).unwrap() {
            break effect.id;
        }
    };
    let later = w.now.plus(Span::from_minutes(5));
    assert!(w.store.retry_later(id, later).unwrap());
    // The state still holds the effect as it was created: no tries, due at once. A save that
    // names the effect writes that copy.
    let stale = w.state.effect(&id).unwrap().clone();
    assert_eq!((stale.tries, stale.next_try < later), (0, true));
    let touch = Changes {
        touched: vec![EntityRef::Effect(id)],
        ..Changes::default()
    };
    w.store.persist(&touch, &w.state, None, None).unwrap();
    while let Some(other) = w.store.claim_next(w.now).unwrap() {
        assert_ne!(
            other.id, id,
            "the retried effect is still waiting for its time"
        );
    }
    let again = w.store.claim_next(later).unwrap().unwrap();
    assert_eq!(again.id, id);
    assert_eq!((again.tries, again.next_try), (1, later));
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn backups_are_ordered_by_a_counter_so_a_clock_that_goes_back_changes_nothing() {
    let root = temp_root("backup-clock");
    let w = World::new(&root);
    let day = |n: i64| Time::from_millis(1_800_000_000_000).plus(Span::from_days(n));
    // The clock runs forward to day 9, then is set back to day 2 and day 1.
    let a = w.store.backup("scheduled", day(9)).unwrap();
    let b = w
        .store
        .backup(&format!("{BEFORE_MIGRATION}-v1"), day(2))
        .unwrap();
    let c = w.store.backup("scheduled", day(1)).unwrap();
    let d = w.store.backup("scheduled", day(1)).unwrap();
    assert_eq!([a.number, b.number, c.number, d.number], [1, 2, 3, 4]);
    let names: Vec<String> = w
        .store
        .backups()
        .unwrap()
        .into_iter()
        .map(|i| i.name)
        .collect();
    assert_eq!(
        names,
        vec![
            a.name.clone(),
            b.name.clone(),
            c.name.clone(),
            d.name.clone()
        ],
        "oldest first by the order they were made, not by their time"
    );
    // Keeping two keeps the two made last, and the one before a migration.
    let removed = w.store.prune_backups(2).unwrap();
    assert_eq!(removed, vec![a.name.clone()]);
    let left: Vec<String> = w
        .store
        .backups()
        .unwrap()
        .into_iter()
        .map(|i| i.name)
        .collect();
    assert_eq!(left, vec![b.name, c.name, d.name]);
    drop(w);
    // The counter is in the records: after a restart the next number goes on from it.
    let reopened = World::new(&root);
    assert_eq!(
        reopened.store.backup("scheduled", day(0)).unwrap().number,
        5
    );
    drop(reopened);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_backup_made_after_an_older_one_was_put_back_is_still_the_newest() {
    let root = temp_root("backup-restore-number");
    let w = World::new(&root);
    let at = |n: i64| Time::from_millis(1_800_000_000_000).plus(Span::from_days(n));
    let first = w.store.backup("scheduled", at(1)).unwrap();
    w.store.backup("scheduled", at(2)).unwrap();
    w.store.backup("scheduled", at(3)).unwrap();
    drop(w);
    // An upgrade is rolled back: the records are replaced by the first copy, in the same root.
    let layout = crate::store::Layout::new(&root);
    for suffix in ["", "-wal", "-shm"] {
        let mut path = layout.db_file.clone().into_os_string();
        path.push(suffix);
        let _ = std::fs::remove_file(path);
    }
    crate::backup::restore(&layout.backups, &first.name, &root).unwrap();
    let w = World::new(&root);
    let newest = w.store.backup("scheduled", at(4)).unwrap();
    assert_eq!(newest.number, 4, "numbers already used are not used again");
    w.store.prune_backups(1).unwrap();
    let left: Vec<String> = w
        .store
        .backups()
        .unwrap()
        .into_iter()
        .map(|i| i.name)
        .collect();
    assert_eq!(left, vec![newest.name], "the one just made is the one kept");
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_effect_made_to_wait_its_turn_is_not_counted_as_a_try() {
    let root = temp_root("defer");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 3);
    w.ticket(&project, "request");
    let effect = loop {
        w.tick_once();
        for a in w.claim(&runner) {
            let report = w.report_for(&a.work, domain::time::Money::ZERO, 0);
            w.send(Command::RunnerReport {
                runner: runner.clone(),
                attempt: a.attempt,
                report: Box::new(report),
            });
        }
        if let Some(effect) = w.store.claim_next(w.now).unwrap() {
            break effect;
        }
    };
    let later = w.now.plus(Span::from_minutes(5));
    assert!(w.store.defer(effect.id, later).unwrap());
    while let Some(other) = w.store.claim_next(w.now).unwrap() {
        assert_ne!(other.id, effect.id, "it waits for its time");
    }
    let again = w.store.claim_next(later).unwrap().unwrap();
    assert_eq!(
        (again.id, again.tries, again.next_try),
        (effect.id, effect.tries, later)
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}
