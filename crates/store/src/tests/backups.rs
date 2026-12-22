//! Backups are proven by restoring them (L28, R12).

use super::world::{World, fast, same_bytes, temp_root};
use crate::backup::{BEFORE_MIGRATION, list_backups, restore, verify_backup};
use crate::error::StoreError;
use crate::store::Store;
use domain::time::{Span, Time};

fn busy_world(name: &str) -> (std::path::PathBuf, World) {
    let root = temp_root(name);
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 2);
    for i in 0..3 {
        w.ticket(&project, &format!("request {i}"));
    }
    for _ in 0..25 {
        w.round(&runner, 0);
    }
    (root, w)
}

#[test]
fn l28_a_backup_restores_into_a_scratch_root_and_matches() {
    let (root, mut w) = busy_world("backup");
    let info = w.store.backup("manual", w.now).unwrap();
    assert_eq!(info.schema, crate::SCHEMA_VERSION);
    assert!(info.bytes > 0 && info.digest.len() == 64);
    assert_eq!(
        info.tables,
        w.store.table_sums().unwrap(),
        "the backup holds exactly what the file held"
    );
    // The program goes on writing; the backup stays what it was.
    w.round(&w.state.runners().keys().next().unwrap().clone(), 0);
    let scratch = temp_root("backup-scratch");
    let verified = w.store.verify_backup(&info.name, &scratch).unwrap();
    assert_eq!(verified.name, info.name);
    assert!(verified.rows > 100 && verified.tables >= 20);
    assert!(
        !scratch
            .join("db")
            .join(domain::names::DATABASE_FILE)
            .exists(),
        "the scratch copy was cleaned up"
    );
    // A real restore into an empty root gives back the state of that moment.
    let target = temp_root("backup-target");
    let backups = root.join("backups");
    restore(&backups, &info.name, &target).unwrap();
    let reopened = Store::open(&target, fast()).unwrap();
    let state = reopened.load().unwrap();
    assert!(state != w.state, "the state moved on after the backup");
    assert_eq!(reopened.table_sums().unwrap(), info.tables);
    drop(reopened);
    drop(w);
    for dir in [root, scratch, target] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_restored_backup_loads_as_the_state_it_was_made_from() {
    let (root, w) = busy_world("backup-equal");
    let info = w.store.backup("manual", w.now).unwrap();
    let target = temp_root("backup-equal-target");
    restore(&root.join("backups"), &info.name, &target).unwrap();
    let reopened = Store::open(&target, fast()).unwrap();
    let state = reopened.load().unwrap();
    assert!(state == w.state && same_bytes(&state, &w.state));
    drop(reopened);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&target);
}

#[test]
fn a_damaged_or_changed_backup_fails_its_check_in_plain_words() {
    let (root, w) = busy_world("backup-bad");
    let info = w.store.backup("manual", w.now).unwrap();
    let dir = root.join("backups");
    let file = dir.join(format!("{}.sqlite", info.name));
    let good = std::fs::read(&file).unwrap();
    let scratch = temp_root("backup-bad-scratch").join("s");

    let mut bytes = good.clone();
    let at = bytes.len() / 2;
    bytes[at] ^= 0xFF;
    std::fs::write(&file, &bytes).unwrap();
    let err = verify_backup(&dir, &info.name, &scratch).err().unwrap();
    assert!(matches!(err, StoreError::BackupBad(_)), "{err:?}");
    assert!(err.plain().starts_with("This backup cannot be used:"));
    assert!(
        !scratch
            .join("db")
            .join(domain::names::DATABASE_FILE)
            .exists()
    );

    std::fs::write(&file, &good[..good.len() - 100]).unwrap();
    assert!(matches!(
        verify_backup(&dir, &info.name, &scratch).err().unwrap(),
        StoreError::BackupBad(_)
    ));

    std::fs::remove_file(&file).unwrap();
    assert!(matches!(
        verify_backup(&dir, &info.name, &scratch).err().unwrap(),
        StoreError::BackupBad(_)
    ));

    std::fs::write(&file, &good).unwrap();
    std::fs::remove_file(dir.join(format!("{}.json", info.name))).unwrap();
    assert!(matches!(
        verify_backup(&dir, &info.name, &scratch).err().unwrap(),
        StoreError::BackupBad(_)
    ));
    assert!(
        list_backups(&dir).unwrap().is_empty(),
        "a backup without its description is not listed"
    );
    assert!(matches!(
        verify_backup(&dir, "no-such-backup", &scratch)
            .err()
            .unwrap(),
        StoreError::BackupBad(_)
    ));
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

/// A copy that is whole in itself (right digest) but has a table changed is caught by the
/// table-by-table comparison; the file digest alone would be satisfied by a doctored manifest.
#[test]
fn a_backup_whose_tables_differ_from_its_description_is_refused() {
    let (root, w) = busy_world("backup-tables");
    let info = w.store.backup("manual", w.now).unwrap();
    let dir = root.join("backups");
    let manifest = dir.join(format!("{}.json", info.name));
    let mut doctored = info.clone();
    doctored.tables.get_mut("tickets").unwrap().rows += 1;
    std::fs::write(&manifest, serde_json::to_string(&doctored).unwrap()).unwrap();
    let scratch = temp_root("backup-tables-scratch").join("s");
    let err = verify_backup(&dir, &info.name, &scratch).err().unwrap();
    assert!(matches!(err, StoreError::BackupBad(_)));
    // A description whose file digest is not the file's: refused although every table matches.
    let mut wrong = info.clone();
    wrong.digest = "0".repeat(64);
    std::fs::write(&manifest, serde_json::to_string(&wrong).unwrap()).unwrap();
    let err = verify_backup(&dir, &info.name, &scratch).err().unwrap();
    assert!(matches!(err, StoreError::BackupBad(_)));
    assert!(err.plain().contains("changed or damaged"));
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn restoring_never_overwrites_and_never_goes_under_a_running_program() {
    let (root, w) = busy_world("backup-refuse");
    let info = w.store.backup("manual", w.now).unwrap();
    let dir = root.join("backups");
    // Onto the root in use: the lock is held and records are there.
    let err = restore(&dir, &info.name, &root).err().unwrap();
    assert!(matches!(err, StoreError::Locked));
    drop(w);
    let before = std::fs::read(crate::store::Layout::new(&root).db_file).unwrap();
    // Onto a root that holds records: refused, untouched.
    let err = restore(&dir, &info.name, &root).err().unwrap();
    assert!(matches!(err, StoreError::RestoreRefused(_)), "{err:?}");
    assert!(err.plain().starts_with("Nothing was restored:"));
    assert_eq!(
        std::fs::read(crate::store::Layout::new(&root).db_file).unwrap(),
        before
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_backup_holds_the_records_only_never_the_secrets() {
    let (root, w) = busy_world("backup-secrets");
    let canary = b"CANARY-VALUE-7f3a9c-do-not-keep";
    std::fs::create_dir_all(root.join("secrets")).unwrap();
    std::fs::write(root.join("secrets").join("forge-token"), canary).unwrap();
    w.store.backup("manual", w.now).unwrap();
    let mut seen = 0;
    for entry in std::fs::read_dir(root.join("backups")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.ends_with(".sqlite") || name.ends_with(".json"),
            "{name}"
        );
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(canary.len()).any(|win| win == canary));
        seen += 1;
    }
    assert_eq!(seen, 2);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn old_backups_are_pruned_to_a_count_and_the_one_before_a_migration_stays() {
    let root = temp_root("backup-keep");
    let w = World::new(&root);
    let day = |n: i64| Time::from_millis(1_800_000_000_000).plus(Span::from_days(n));
    w.store.backup("scheduled", day(0)).unwrap();
    let migration = w
        .store
        .backup(&format!("{BEFORE_MIGRATION}-v1"), day(1))
        .unwrap();
    for n in 2..7 {
        w.store.backup("scheduled", day(n)).unwrap();
    }
    std::fs::write(
        root.join("backups").join("half.sqlite.partial"),
        b"left by a crash",
    )
    .unwrap();
    let all = w.store.backups().unwrap();
    assert_eq!(all.len(), 7, "a leftover is never listed");
    assert!(
        all.windows(2).all(|p| p[0].name < p[1].name),
        "oldest first"
    );
    let removed = w.store.prune_backups(3).unwrap();
    let left: Vec<String> = w
        .store
        .backups()
        .unwrap()
        .into_iter()
        .map(|b| b.name)
        .collect();
    assert_eq!(removed.len(), 3, "{removed:?}");
    assert_eq!(left.len(), 4);
    assert!(
        left.contains(&migration.name),
        "the backup before a migration is kept"
    );
    assert_eq!(
        &left[1..],
        &all[4..].iter().map(|b| b.name.clone()).collect::<Vec<_>>()[..]
    );
    assert_eq!(
        w.store.prune_backups(3).unwrap().len(),
        0,
        "pruning twice changes nothing"
    );
    assert!(
        !root
            .join("backups")
            .join(format!("{}.sqlite", all[0].name))
            .exists()
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn two_backups_in_the_same_millisecond_get_two_names() {
    let root = temp_root("backup-same");
    let w = World::new(&root);
    let a = w.store.backup("x", w.now).unwrap();
    let b = w.store.backup("x", w.now).unwrap();
    assert_ne!(a.name, b.name);
    assert_eq!(w.store.backups().unwrap().len(), 2);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}
