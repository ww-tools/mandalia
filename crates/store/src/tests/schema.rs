//! The shape of the records: the golden file, migrations from every earlier version, a newer
//! version refused, a second opener refused, damaged files found.

use super::world::{fast, temp_root};
use crate::error::StoreError;
use crate::migrate::{MIGRATIONS, Migration, SCHEMA_VERSION};
use crate::store::{Durability, Options, Store};
use domain::time::Time;
use rusqlite::Connection;
use std::path::Path;

const GOLDEN: &str = "golden/schema.sql";

fn golden_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN)
}

/// The schema after every migration, as one text. Setting the golden-update variable (the product prefix and UPDATE_GOLDEN) writes it
/// down after a deliberate change; a missing file is a failure, never a pass.
#[test]
fn the_schema_after_all_migrations_is_the_golden_file() {
    let root = temp_root("golden");
    let store = Store::open(&root, fast()).unwrap();
    let text = store.schema_text().unwrap();
    drop(store);
    let update = format!("{}UPDATE_GOLDEN", domain::names::ENV_PREFIX);
    if std::env::var_os(update).is_some() {
        std::fs::write(golden_path(), &text).unwrap();
    }
    let golden = std::fs::read_to_string(golden_path()).expect("the golden schema file is missing");
    assert_eq!(
        text, golden,
        "the schema changed: write a new migration, never edit an old one"
    );
    assert!(text.starts_with(&format!("user_version = {SCHEMA_VERSION}\n")));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn every_table_is_strict_and_the_database_is_set_up_as_adr_0006_says() {
    let root = temp_root("pragmas");
    let store = Store::open(
        &root,
        Options {
            durability: Durability::Full,
            migrate_at: None,
        },
    )
    .unwrap();
    let text = store.schema_text().unwrap();
    for block in text.split("\n-- ").filter(|b| b.starts_with("table ")) {
        assert!(block.contains(") STRICT;"), "not strict: {block}");
    }
    let (journal, sync, keys, busy) = store.pragmas().unwrap();
    assert_eq!(journal, "wal");
    assert_eq!(sync, 2, "synchronous must be FULL");
    assert_eq!(keys, 1);
    assert!(busy >= 1000);
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------ migrations

const V2: &str =
    "ALTER TABLE tickets ADD COLUMN note TEXT; CREATE INDEX tickets_by_note ON tickets (note);";
const V3: &str = "CREATE TABLE extras (id TEXT PRIMARY KEY, n INTEGER NOT NULL) STRICT;";
const V3_BAD: &str =
    "CREATE TABLE extras (id TEXT PRIMARY KEY) STRICT; INSERT INTO nowhere VALUES (1);";

fn three() -> Vec<Migration> {
    vec![
        Migration {
            version: 1,
            name: "base",
            sql: MIGRATIONS[0].sql,
        },
        Migration {
            version: 2,
            name: "note",
            sql: V2,
        },
        Migration {
            version: 3,
            name: "extras",
            sql: V3,
        },
    ]
}

fn seed(root: &Path, list: &[Migration]) {
    let layout = crate::store::Layout::new(root);
    std::fs::create_dir_all(&layout.db_dir).unwrap();
    let mut conn = Connection::open(&layout.db_file).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    crate::migrate::apply_from(&mut conn, list, 0).unwrap();
    if !list.is_empty() {
        conn.execute(
            "INSERT INTO tickets (id, schema, body, project, state) VALUES ('APP-1', 1, '{}', 'app', 'open')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO events (stream, kind, schema, actor, at, payload) VALUES ('s', 'k', 1, '\"kernel\"', 5, '{}')", []).unwrap();
    }
}

fn migrating(now: i64) -> Options {
    Options {
        durability: Durability::Off,
        migrate_at: Some(Time::from_millis(now)),
    }
}

fn fresh_schema(list: &[Migration]) -> String {
    let root = temp_root("fresh-schema");
    let store = Store::open_with(&root, fast(), list).unwrap();
    let text = store.schema_text().unwrap();
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
    text
}

/// Starting from each earlier version, in turn: the data is still there, the shape is the
/// shape of a new file, a backup was made first, and every version is recorded.
#[test]
fn migrations_run_from_every_earlier_version() {
    let list = three();
    let want = fresh_schema(&list);
    assert!(want.contains("note TEXT") && want.contains("extras"));
    for from in 0..list.len() {
        let root = temp_root(&format!("migrate-from-{from}"));
        seed(&root, &list[..from]);
        let store = Store::open_with(&root, migrating(1_000), &list).unwrap();
        assert_eq!(store.schema_version(), 3, "from {from}");
        assert_eq!(store.schema_text().unwrap(), want, "from {from}");
        assert_eq!(
            store.migration_names().unwrap(),
            vec!["base", "note", "extras"],
            "from {from}"
        );
        if from >= 1 {
            assert_eq!(
                store.counts("tickets").unwrap(),
                1,
                "the ticket survived, from {from}"
            );
            assert_eq!(store.counts("events").unwrap(), 1);
            let backups = store.backups().unwrap();
            assert_eq!(
                backups.len(),
                1,
                "one backup before the migration, from {from}"
            );
            assert_eq!(backups[0].schema, from as u32);
            assert!(backups[0].label.starts_with("before-migration"));
            assert_eq!(
                store
                    .verify_backup(&backups[0].name, &root.join("scratch"))
                    .unwrap()
                    .name,
                backups[0].name
            );
        } else {
            assert!(
                store.backups().unwrap().is_empty(),
                "a new file has nothing to back up"
            );
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The real list too: from nothing, and (when there are more) from each version.
#[test]
fn the_real_migrations_run_from_every_earlier_version() {
    let want = fresh_schema(MIGRATIONS);
    for from in 0..MIGRATIONS.len() {
        let root = temp_root(&format!("real-from-{from}"));
        seed(&root, &MIGRATIONS[..from]);
        let store = Store::open(&root, migrating(1_000)).unwrap();
        assert_eq!(store.schema_version(), SCHEMA_VERSION);
        assert_eq!(store.schema_text().unwrap(), want);
        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }
    assert_eq!(MIGRATIONS.last().unwrap().version, SCHEMA_VERSION);
    for (i, m) in MIGRATIONS.iter().enumerate() {
        assert_eq!(m.version as usize, i + 1, "versions are consecutive from 1");
    }
}

#[test]
fn r05_an_older_file_is_not_touched_unless_asked() {
    let list = three();
    let root = temp_root("older");
    seed(&root, &list[..1]);
    let layout = crate::store::Layout::new(&root);
    let before = std::fs::read(&layout.db_file).unwrap();
    let err = Store::open_with(&root, fast(), &list).err().unwrap();
    assert!(matches!(
        err,
        StoreError::NeedsMigration { found: 1, known: 3 }
    ));
    assert!(err.plain().contains("older version"));
    drop(err);
    let conn = Connection::open(&layout.db_file).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 1);
    drop(conn);
    assert!(
        !root.join("backups").read_dir().unwrap().any(|_| true),
        "no backup was made"
    );
    let _ = before;
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_failing_migration_leaves_the_records_as_they_were_and_a_backup_exists() {
    let mut list = three();
    list[2].sql = V3_BAD;
    let root = temp_root("failing");
    seed(&root, &list[..2]);
    let err = Store::open_with(&root, migrating(2_000), &list)
        .err()
        .unwrap();
    assert!(matches!(err, StoreError::MigrationFailed { to: 3, .. }));
    assert!(err.plain().contains("left as they were"));
    let conn = Connection::open(crate::store::Layout::new(&root).db_file).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 2, "the version moved with each whole step only");
    let extras: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'extras'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(extras, 0, "the failed step left nothing behind");
    let tickets: i64 = conn
        .query_row("SELECT count(*) FROM tickets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tickets, 1);
    drop(conn);
    let backups = crate::backup::list_backups(&root.join("backups")).unwrap();
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].schema, 2);
    let _ = std::fs::remove_dir_all(&root);
}

/// A file from a newer program is refused with one sentence that names both versions, and is
/// not written to in any way.
#[test]
fn r05_a_newer_schema_is_refused_with_one_plain_sentence() {
    let root = temp_root("newer");
    drop(Store::open(&root, fast()).unwrap());
    let file = crate::store::Layout::new(&root).db_file;
    {
        let conn = Connection::open(&file).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 4)
            .unwrap();
    }
    let before = std::fs::read(&file).unwrap();
    for options in [fast(), migrating(5)] {
        let err = Store::open(&root, options).err().unwrap();
        assert!(
            matches!(err, StoreError::NewerSchema { found, known } if found == SCHEMA_VERSION + 4 && known == SCHEMA_VERSION)
        );
        let sentence = err.plain();
        assert!(
            sentence.ends_with('.') && !sentence.contains(". "),
            "one sentence: {sentence}"
        );
        assert!(sentence.contains(&(SCHEMA_VERSION + 4).to_string()));
        assert!(sentence.contains(&SCHEMA_VERSION.to_string()));
        assert!(sentence.contains("newer version"));
        assert_eq!(sentence, err.to_string());
    }
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "the file was not touched"
    );
    assert!(
        std::fs::read_dir(root.join("backups"))
            .unwrap()
            .next()
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn l01_a_second_opener_is_refused_until_the_first_lets_go() {
    let root = temp_root("lock");
    let first = Store::open(&root, fast()).unwrap();
    let err = Store::open(&root, fast()).err().unwrap();
    assert!(matches!(err, StoreError::Locked));
    assert!(err.plain().contains("Another copy"));
    drop(first);
    drop(Store::open(&root, fast()).unwrap());
    let _ = std::fs::remove_dir_all(&root);
}

/// Starting a program copies the open lock file to the new process for a moment. The lock is
/// let go of by name, not only by closing the file, so the next opener is never refused.
#[cfg(unix)]
#[test]
fn the_lock_is_free_at_once_while_other_programs_are_being_started() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let root = temp_root("lock-spawn");
    drop(Store::open(&root, fast()).unwrap());
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    let _ = std::process::Command::new("true").status();
                }
            });
        }
        let refused = (0..200)
            .filter(|_| Store::open(&root, fast()).is_err())
            .count();
        done.store(true, Ordering::SeqCst);
        assert_eq!(refused, 0);
    });
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_database_that_is_not_ours_is_left_alone() {
    let root = temp_root("notours");
    let layout = crate::store::Layout::new(&root);
    std::fs::create_dir_all(&layout.db_dir).unwrap();
    {
        let conn = Connection::open(&layout.db_file).unwrap();
        conn.execute("CREATE TABLE stranger (a TEXT)", []).unwrap();
    }
    let err = Store::open(&root, fast()).err().unwrap();
    assert!(matches!(err, StoreError::NotOurs));
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------ damage

fn assert_plain(err: &StoreError) {
    let words = err.plain().to_lowercase();
    for banned in [
        "sqlite",
        "schema",
        "wal",
        "outbox",
        "hash",
        "panick",
        ".rs",
        "quick_check",
        "rusqlite",
    ] {
        assert!(!words.contains(banned), "{banned} in: {words}");
    }
}

#[test]
fn a_file_of_garbage_is_reported_as_damaged_not_a_panic() {
    let root = temp_root("garbage");
    let layout = crate::store::Layout::new(&root);
    std::fs::create_dir_all(&layout.db_dir).unwrap();
    std::fs::write(&layout.db_file, vec![0x5Au8; 20_000]).unwrap();
    let err = Store::open(&root, fast()).err().unwrap();
    assert!(matches!(err, StoreError::Damaged(_)), "{err:?}");
    assert!(err.plain().contains("damaged"));
    assert_plain(&err);
    assert!(err.detail().is_some());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_file_with_damaged_pages_is_found_by_the_check_at_start() {
    let root = temp_root("pages");
    {
        let mut w = super::world::World::new(&root);
        let project = w.project("app", "APP");
        let runner = w.runner("r-1", 2);
        for i in 0..30 {
            w.ticket(
                &project,
                &format!("request {i} with some words to fill the pages up"),
            );
        }
        for _ in 0..10 {
            w.round(&runner, 0);
        }
    }
    let file = crate::store::Layout::new(&root).db_file;
    let mut bytes = std::fs::read(&file).unwrap();
    assert!(bytes.len() > 40_000, "the file is {} bytes", bytes.len());
    for b in &mut bytes[12_288..28_672] {
        *b = 0xFF;
    }
    std::fs::write(&file, bytes).unwrap();
    for suffix in ["-wal", "-shm"] {
        let mut p = file.clone().into_os_string();
        p.push(suffix);
        let _ = std::fs::remove_file(std::path::PathBuf::from(p));
    }
    let err = Store::open(&root, fast()).err().unwrap();
    assert!(matches!(err, StoreError::Damaged(_)), "{err:?}");
    assert_plain(&err);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_cut_short_file_is_found_too() {
    let root = temp_root("cut");
    {
        let mut w = super::world::World::new(&root);
        let project = w.project("app", "APP");
        for i in 0..40 {
            w.ticket(
                &project,
                &format!("request {i} with some words to fill the pages up"),
            );
        }
    }
    let file = crate::store::Layout::new(&root).db_file;
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(&file, &bytes[..bytes.len() / 2]).unwrap();
    let err = Store::open(&root, fast()).err().unwrap();
    assert!(
        matches!(err, StoreError::Damaged(_) | StoreError::Db(_)),
        "{err:?}"
    );
    assert_plain(&err);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn every_sentence_the_store_can_say_is_in_plain_words() {
    use domain::types::BlobHash;
    let all = [
        StoreError::Locked,
        StoreError::NewerSchema { found: 9, known: 1 },
        StoreError::NeedsMigration { found: 1, known: 2 },
        StoreError::Damaged("x".into()),
        StoreError::NotOurs,
        StoreError::MigrationFailed {
            to: 2,
            detail: "x".into(),
        },
        StoreError::BlobMissing(BlobHash::of(b"a")),
        StoreError::BlobCorrupt(BlobHash::of(b"a")),
        StoreError::BackupBad("its copy of the records is missing".into()),
        StoreError::RestoreRefused("that folder already holds records".into()),
        StoreError::KeyUsed("k".into()),
        StoreError::KeyConflict("k".into()),
        StoreError::DiskFull,
        StoreError::Unreadable("x".into()),
        StoreError::Io("x".into()),
        StoreError::Db("x".into()),
    ];
    for err in &all {
        let text = err.plain();
        assert!(text.ends_with('.'), "{text}");
        assert!(text.chars().next().unwrap().is_uppercase());
        assert_plain(err);
        assert!(!text.contains('/') && !text.contains('\\'));
    }
}
