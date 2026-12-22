//! A command's transaction is all or nothing: a write that fails at any statement leaves the
//! previous state on the disk, whole, and the same changes can be written again afterwards.

use super::world::{World, same_bytes, temp_root};
use crate::error::StoreError;
use crate::persist::{Idempotency, ReplayRow};
use crate::store::Store;
use domain::apply::apply;
use domain::command::{Command, Reply};

impl World {
    /// Sends a command, first letting its write fail at every statement in turn. After each
    /// failure the file must be exactly what it was; then the real write goes through.
    /// Returns how many statements the transaction has.
    fn send_crashing(&mut self, command: Command) -> usize {
        let before_sums = self.store.table_sums().unwrap();
        let before_state = self.reloaded();
        let mut next = self.state.clone();
        let text = serde_json::to_string(&command).unwrap();
        apply(&mut next, command, self.now);
        let changes = next.take_changes();
        self.tick += 1;
        let replay = ReplayRow {
            tick: self.tick,
            at: self.now,
            input: text,
        };
        let key = Idempotency {
            key: format!("crash-{}", self.tick),
            request: "a".to_string(),
            at: self.now,
            response: "done".to_string(),
        };
        let mut n = 0;
        loop {
            self.store.fail_at_statement(Some(n));
            match self
                .store
                .persist(&changes, &next, Some(&replay), Some(&key))
            {
                Err(e) => {
                    assert!(matches!(e, StoreError::Db(_)), "{e:?}");
                    assert_eq!(
                        self.store.table_sums().unwrap(),
                        before_sums,
                        "half a command was written when statement {n} failed"
                    );
                    let after = self.reloaded();
                    assert!(after == before_state && same_bytes(&after, &before_state));
                    n += 1;
                }
                Ok(_) => break,
            }
        }
        self.store.fail_at_statement(None);
        assert_eq!(
            n,
            self.store.statements_in_last_persist(),
            "every statement was tried"
        );
        self.state = next;
        self.sent += 1;
        n
    }
}

#[test]
fn a_write_that_fails_at_any_statement_leaves_the_previous_state() {
    let root = temp_root("crash");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 2);
    for i in 0..3 {
        w.ticket(&project, &format!("request {i}"));
    }
    w.usage("main", 20);
    let mut widest = 0;
    let mut swept = 0;
    for _ in 0..14 {
        w.pass(domain::time::Span::from_secs(30));
        widest = widest.max(w.send_crashing(Command::Tick));
        swept += 1;
        let list = w.claim(&runner);
        w.settle_effects();
        for a in list {
            let report = w.report_for(&a.work, domain::time::Money::from_micros(2_000), 0);
            widest = widest.max(w.send_crashing(Command::RunnerReport {
                runner: runner.clone(),
                attempt: a.attempt,
                report: Box::new(report),
            }));
            swept += 1;
        }
    }
    assert!(
        widest >= 8,
        "the widest transaction had only {widest} statements"
    );
    assert!(swept >= 20);
    assert!(w.reloaded() == w.state);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn after_a_failed_write_a_reopened_store_holds_the_previous_state() {
    let root = temp_root("crash-reopen");
    let (mut store, before, next, changes);
    {
        let mut w = World::new(&root);
        let project = w.project("app", "APP");
        w.ticket(&project, "one");
        before = w.reloaded();
        let mut n = w.state.clone();
        apply(&mut n, Command::Tick, w.now);
        changes = n.take_changes();
        next = n;
        store = w.store;
    }
    let mut statement = 0;
    loop {
        store.fail_at_statement(Some(statement));
        let failed = store.persist(&changes, &next, None, None).is_err();
        drop(store);
        store = Store::open(&root, super::world::fast()).unwrap();
        if !failed {
            break;
        }
        assert!(
            store.load().unwrap() == before,
            "statement {statement} left something on the disk"
        );
        statement += 1;
    }
    assert!(statement >= 3);
    assert!(
        store.load().unwrap() == next,
        "the write that was let through is there after a restart"
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// A killed connection: the file is copied while a transaction is open and never committed
/// (as a power cut would leave it), and the copy opens at the previous state.
#[test]
fn a_transaction_that_was_never_committed_is_not_there_after_a_restart() {
    let root = temp_root("killed");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    w.ticket(&project, "one");
    let before = w.reloaded();
    let file = crate::store::Layout::new(&root).db_file;
    let copy_root = temp_root("killed-copy");
    {
        w.store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        w.store.conn.execute("DELETE FROM tickets", []).unwrap();
        w.store.conn.execute("DELETE FROM events", []).unwrap();
        // Copy the file and its log as they are on the disk right now.
        let target = crate::store::Layout::new(&copy_root);
        std::fs::create_dir_all(&target.db_dir).unwrap();
        std::fs::copy(&file, &target.db_file).unwrap();
        let mut wal = file.clone().into_os_string();
        wal.push("-wal");
        let mut wal_to = target.db_file.clone().into_os_string();
        wal_to.push("-wal");
        if std::path::Path::new(&wal).exists() {
            std::fs::copy(&wal, &wal_to).unwrap();
        }
        w.store.conn.execute_batch("ROLLBACK").unwrap();
    }
    let reopened = Store::open(&copy_root, super::world::fast()).unwrap();
    let back = reopened.load().unwrap();
    assert!(back == before);
    drop(reopened);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copy_root);
}

#[test]
fn a_repeated_request_key_is_refused_and_writes_nothing() {
    let root = temp_root("key");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let key = Idempotency {
        key: "same".to_string(),
        request: "a".to_string(),
        at: w.now,
        response: "the first answer".to_string(),
    };
    let mut next = w.state.clone();
    let reply = apply(&mut next, Command::Pause, w.now);
    assert_eq!(reply, Reply::Done);
    let changes = next.take_changes();
    w.store.persist(&changes, &next, None, Some(&key)).unwrap();
    assert_eq!(
        w.store.idempotent("same").unwrap().as_deref(),
        Some("the first answer")
    );
    let sums = w.store.table_sums().unwrap();
    let mut again = next.clone();
    apply(&mut again, Command::Resume, w.now);
    let changes = again.take_changes();
    let second = Idempotency {
        response: "another".to_string(),
        ..key.clone()
    };
    let err = w
        .store
        .persist(&changes, &again, None, Some(&second))
        .err()
        .unwrap();
    assert!(matches!(err, StoreError::KeyUsed(_)));
    assert_eq!(w.store.table_sums().unwrap(), sums);
    assert_eq!(
        w.store.idempotent("same").unwrap().as_deref(),
        Some("the first answer")
    );
    assert_eq!(w.store.idempotent("never").unwrap(), None);
    let _ = project;
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}
