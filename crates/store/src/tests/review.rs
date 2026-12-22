//! Defects found in review of the first M2 build. Each test failed before its fix.

use super::world::{World, fast, temp_root};
use crate::backup::restore;
use crate::error::StoreError;
use crate::store::Store;
use domain::types::BlobHash;
use rusqlite::Connection;

fn db_file(root: &std::path::Path) -> std::path::PathBuf {
    root.join("db").join(domain::names::DATABASE_FILE)
}

/// Any other program's file that happens to carry our version number (a small number such as
/// 1 is common) must be refused and left exactly as it was, not switched to another mode.
#[test]
fn a_foreign_file_that_borrows_our_version_number_is_refused_and_untouched() {
    let root = temp_root("foreign-v1");
    std::fs::create_dir_all(root.join("db")).unwrap();
    {
        let c = Connection::open(db_file(&root)).unwrap();
        c.execute_batch(
            "CREATE TABLE notes (a TEXT); INSERT INTO notes VALUES ('x'); PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let before = std::fs::read(db_file(&root)).unwrap();
    assert!(matches!(
        Store::open(&root, fast()).err(),
        Some(StoreError::NotOurs)
    ));
    assert_eq!(std::fs::read(db_file(&root)).unwrap(), before);
    let _ = std::fs::remove_dir_all(&root);
}

/// A write-ahead log left beside a missing database would be replayed over the restored copy.
#[test]
fn restoring_beside_a_leftover_log_file_is_refused() {
    let root = temp_root("restore-wal-src");
    let w = World::new(&root);
    let info = w.store.backup("manual", w.now).unwrap();
    let target = temp_root("restore-wal-target");
    std::fs::create_dir_all(target.join("db")).unwrap();
    let mut wal = db_file(&target).into_os_string();
    wal.push("-wal");
    std::fs::write(&wal, b"left from another file").unwrap();
    let err = restore(&root.join("backups"), &info.name, &target).unwrap_err();
    assert!(matches!(err, StoreError::RestoreRefused(_)), "{err:?}");
    assert!(!db_file(&target).exists());
    drop(w);
    for dir in [root, target] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Pruning also clears what a crash left in the backups folder, and nothing else.
#[test]
fn pruning_backups_also_clears_the_leftovers_of_a_crash() {
    let root = temp_root("prune-leftovers");
    let w = World::new(&root);
    let kept = w.store.backup("manual", w.now).unwrap();
    let dir = root.join("backups");
    std::fs::write(dir.join("x.sqlite.partial"), b"half").unwrap();
    std::fs::write(dir.join("x.json.partial"), b"half").unwrap();
    std::fs::write(dir.join("orphan.sqlite"), b"no description").unwrap();
    w.store.prune_backups(5).unwrap();
    let mut left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        vec![
            format!("{}.json", kept.name),
            format!("{}.sqlite", kept.name)
        ]
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

/// A scan that runs while a blob is being written must not delete the file being written.
#[test]
fn a_scan_leaves_the_temporary_file_of_a_write_in_progress() {
    let root = temp_root("scan-live");
    let store = Store::open(&root, fast()).unwrap();
    let hash = BlobHash::of(b"being written");
    let temp = root.join("blobs").join(".tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let mine = temp.join(format!("{}.{}.99999", hash.as_str(), std::process::id()));
    std::fs::write(&mine, b"being wri").unwrap();
    let report = store.blobs().check_all().unwrap();
    assert_eq!(report.leftovers_removed, 0);
    assert!(mine.exists());
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// The same key with a different request is a mistake, not a repeat: it must not be answered
/// with the first request's answer as if it were the same thing.
#[test]
fn a_request_key_used_again_for_a_different_request_is_a_conflict() {
    use crate::persist::Idempotency;
    use domain::apply::apply;
    use domain::command::Command;
    let root = temp_root("key-conflict");
    let mut w = World::new(&root);
    let mut next = w.state.clone();
    apply(&mut next, Command::Pause, w.now);
    let changes = next.take_changes();
    let key = |request: &str| Idempotency {
        key: "same-key".to_string(),
        request: request.to_string(),
        at: w.now,
        response: "first answer".to_string(),
    };
    w.store
        .persist(&changes, &next, None, Some(&key("pause")))
        .unwrap();
    let repeat = w
        .store
        .persist(&changes, &next, None, Some(&key("pause")))
        .unwrap_err();
    assert!(matches!(repeat, StoreError::KeyUsed(_)), "{repeat:?}");
    let other = w
        .store
        .persist(&changes, &next, None, Some(&key("resume")))
        .unwrap_err();
    assert!(matches!(other, StoreError::KeyConflict(_)), "{other:?}");
    assert_eq!(
        w.store.idempotent("same-key").unwrap().as_deref(),
        Some("first answer")
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

/// A full disk is a real SQLite error, not only the test hook: the command writes nothing, the
/// person is told what to do, and the same write goes through once there is room.
#[test]
fn a_full_disk_writes_nothing_says_so_and_recovers() {
    use domain::apply::apply;
    use domain::command::{Command, NewTicket};
    let root = temp_root("disk-full");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    w.ticket(&project, "first").unwrap();
    let pages: i64 = w
        .store
        .conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    let before = w.store.table_sums().unwrap();
    w.store
        .conn
        .pragma_update(None, "max_page_count", pages + 2)
        .unwrap();
    let title = "x".repeat(200_000);
    let mut next = w.state.clone();
    let new = NewTicket::change(project, &title, super::world::command_criterion());
    apply(&mut next, Command::CreateTicket(Box::new(new)), w.now);
    let changes = next.take_changes();
    let err = w.store.persist(&changes, &next, None, None).unwrap_err();
    assert!(matches!(err, StoreError::DiskFull), "{err:?}");
    assert!(err.plain().contains("disk is full"));
    assert_eq!(w.store.table_sums().unwrap(), before, "nothing was written");
    w.store
        .conn
        .pragma_update(None, "max_page_count", 1_000_000)
        .unwrap();
    w.store.persist(&changes, &next, None, None).unwrap();
    assert!(w.reloaded() == next);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

/// What is still only in the write-ahead log when a backup starts is in the backup.
#[test]
fn a_backup_made_while_writes_are_still_in_the_log_holds_them() {
    let root = temp_root("backup-wal");
    let mut w = World::new(&root);
    w.store
        .conn
        .pragma_update(None, "wal_autocheckpoint", 0)
        .unwrap();
    let project = w.project("app", "APP");
    for i in 0..50 {
        w.ticket(&project, &format!("request {i}")).unwrap();
    }
    let mut wal = db_file(&root).into_os_string();
    wal.push("-wal");
    assert!(
        std::fs::metadata(&wal).unwrap().len() > 100_000,
        "still in the log"
    );
    let info = w.store.backup("manual", w.now).unwrap();
    let target = temp_root("backup-wal-target");
    restore(&root.join("backups"), &info.name, &target).unwrap();
    let copy = Store::open(&target, fast()).unwrap();
    assert!(copy.load().unwrap() == w.state);
    drop(copy);
    drop(w);
    for dir in [root, target] {
        let _ = std::fs::remove_dir_all(dir);
    }
}
