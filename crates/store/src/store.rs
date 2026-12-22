//! Opening a data root: the lock, the database file, the checks every start makes, and the
//! migration when it was asked for.

use crate::blobs::Blobs;
use crate::error::{Result, StoreError};
use crate::migrate::{self, MIGRATIONS, Migration};
use domain::names::DATABASE_FILE;
use domain::time::Time;
use rusqlite::Connection;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How hard the database insists on the disk having the data before it says "saved".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Durability {
    /// Every committed command is on the disk when it returns. The default for a real root.
    Full,
    Normal,
    /// For tests that do not care about power cuts.
    Off,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub durability: Durability,
    /// `Some(now)` allows an older database to be brought up to date (after a backup stamped
    /// with `now`). `None` refuses it.
    pub migrate_at: Option<Time>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            durability: Durability::Full,
            migrate_at: None,
        }
    }
}

/// Where everything lives under a data root. The store touches only these places.
#[derive(Clone, Debug)]
pub struct Layout {
    pub root: PathBuf,
    pub db_dir: PathBuf,
    pub db_file: PathBuf,
    pub lock_file: PathBuf,
    pub blobs: PathBuf,
    pub backups: PathBuf,
}

impl Layout {
    pub fn new(root: &Path) -> Layout {
        let db_dir = root.join("db");
        Layout {
            root: root.to_path_buf(),
            db_file: db_dir.join(DATABASE_FILE),
            lock_file: db_dir.join("store.lock"),
            db_dir,
            blobs: root.join("blobs"),
            backups: root.join("backups"),
        }
    }
}

/// The records of one data root. One writer: the opener holds a lock until it is dropped.
pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) layout: Layout,
    _lock: Lock,
    pub(crate) blobs: Blobs,
    pub(crate) version: u32,
    /// Test hook: the statement of the next `persist` at which a write fails.
    pub(crate) fail_at: Option<usize>,
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fail_record: bool,
    pub(crate) statements: usize,
}

/// The lock of a data root, let go of by name when this is dropped. Closing the file alone
/// is not enough: a program being started at that moment holds a copy of it until it runs.
pub(crate) struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Takes the lock on a data root; a second taker is refused.
pub(crate) fn take_lock(layout: &Layout) -> Result<Lock> {
    fs::create_dir_all(&layout.db_dir)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&layout.lock_file)?;
    match file.try_lock() {
        Ok(()) => Ok(Lock(file)),
        Err(TryLockError::WouldBlock) => Err(StoreError::Locked),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// `PRAGMA quick_check`: the first line is `ok` for a sound file.
pub(crate) fn quick_check(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("PRAGMA quick_check")?;
    let lines: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<_, _>>()?;
    if lines.first().map(String::as_str) == Some("ok") {
        Ok(())
    } else {
        let shown: Vec<&str> = lines.iter().take(3).map(String::as_str).collect();
        Err(StoreError::Damaged(shown.join("; ")))
    }
}

impl Store {
    /// Opens (and for a new root, creates) the records under `root`.
    pub fn open(root: &Path, options: Options) -> Result<Store> {
        Store::open_with(root, options, MIGRATIONS)
    }

    pub(crate) fn open_with(root: &Path, options: Options, list: &[Migration]) -> Result<Store> {
        let layout = Layout::new(root);
        let lock = take_lock(&layout)?;
        fs::create_dir_all(&layout.blobs)?;
        fs::create_dir_all(&layout.backups)?;
        let conn = Connection::open(&layout.db_file)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let known = migrate::latest(list);
        let found = migrate::user_version(&conn)?;
        if found > known {
            return Err(StoreError::NewerSchema { found, known });
        }
        // A file of another program may carry any version number, so a file that says it is
        // ours must also hold our own bookkeeping table.
        let ours = if found == 0 {
            migrate::is_empty(&conn)?
        } else {
            migrate::has_migration_table(&conn)?
        };
        if !ours {
            return Err(StoreError::NotOurs);
        }
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "synchronous", sync_word(options.durability))?;
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Db(format!("journal mode is {mode}")));
        }
        quick_check(&conn)?;
        let blobs = Blobs::new(&layout);
        let mut store = Store {
            conn,
            layout,
            _lock: lock,
            blobs,
            version: found,
            fail_at: None,
            #[cfg(any(test, feature = "test-hooks"))]
            fail_record: false,
            statements: 0,
        };
        if found < known {
            store.bring_up_to_date(options, list, found, known)?;
        }
        store.release_claims()?;
        Ok(store)
    }

    fn bring_up_to_date(
        &mut self,
        options: Options,
        list: &[Migration],
        found: u32,
        known: u32,
    ) -> Result<()> {
        if found == 0 {
            // A new file has nothing to lose and nothing to back up.
            migrate::apply_from(&mut self.conn, list, 0)?;
        } else {
            let Some(now) = options.migrate_at else {
                return Err(StoreError::NeedsMigration { found, known });
            };
            self.backup(&format!("before-migration-v{found}"), now)?;
            migrate::apply_from(&mut self.conn, list, found)?;
        }
        quick_check(&self.conn)?;
        self.version = known;
        Ok(())
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The version of the records in this file.
    pub fn schema_version(&self) -> u32 {
        self.version
    }

    #[cfg(test)]
    /// The shape of the records as text (every table and index), for the golden file and for
    /// comparing a brought-up-to-date file with a new one.
    pub(crate) fn schema_text(&self) -> Result<String> {
        migrate::schema_text(&self.conn)
    }

    /// The blob store of this root.
    pub fn blobs(&self) -> &Blobs {
        &self.blobs
    }

    /// Makes the next `persist` fail at its `n`th statement (counting from 0), as a crash or a
    /// full disk would; `None` turns it off.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn fail_at_statement(&mut self, n: Option<usize>) {
        self.fail_at = n;
    }

    /// Makes recording the result of an effect fail, as a full disk would, until turned off.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn fail_recording_results(&mut self, fail: bool) {
        self.fail_record = fail;
    }

    /// How many statements the last `persist` ran, for sweeping `fail_at_statement`.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn statements_in_last_persist(&self) -> usize {
        self.statements
    }
}

fn sync_word(sync: Durability) -> &'static str {
    match sync {
        Durability::Full => "FULL",
        Durability::Normal => "NORMAL",
        Durability::Off => "OFF",
    }
}
