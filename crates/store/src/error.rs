//! What can go wrong, in words a person can read. `Display` is one plain sentence; the
//! technical detail (the file, the database's own message) is kept apart in `detail()` for
//! the log and the Advanced views.

use domain::types::BlobHash;
use std::fmt;

#[derive(Debug)]
pub enum StoreError {
    /// Another process holds this data folder.
    Locked,
    /// The saved records come from a newer version of the program than this one.
    NewerSchema {
        found: u32,
        known: u32,
    },
    /// The saved records are older than this program needs and nobody asked to update them.
    NeedsMigration {
        found: u32,
        known: u32,
    },
    /// The database file is damaged.
    Damaged(String),
    /// The database file was made by something else.
    NotOurs,
    /// A migration failed; the records are as they were and a backup was made first.
    MigrationFailed {
        to: u32,
        detail: String,
    },
    BlobMissing(BlobHash),
    BlobCorrupt(BlobHash),
    /// A backup that cannot be used (missing description, wrong digest, damaged copy).
    BackupBad(String),
    /// A restore that would overwrite something and was not told to.
    RestoreRefused(String),
    /// The request key was already used for this same request: the command was done before.
    KeyUsed(String),
    /// The request key was already used for a different request: a mistake of the caller.
    KeyConflict(String),
    /// The disk has no room left for the records.
    DiskFull,
    /// A stored row could not be understood.
    Unreadable(String),
    Io(String),
    Db(String),
}

impl StoreError {
    /// One sentence in plain words.
    pub fn plain(&self) -> String {
        match self {
            StoreError::Locked => "Another copy of this program is already using this data folder, so this copy cannot open it.".to_string(),
            StoreError::NewerSchema { found, known } => format!(
                "The saved records come from a newer version of this program (their version is {found}, while this one only understands up to version {known}), so they were left untouched."
            ),
            StoreError::NeedsMigration { found, known } => format!(
                "The saved records are from an older version of this program (their version is {found}, while this one needs version {known}), so they must be brought up to date first and nothing was changed."
            ),
            StoreError::Damaged(_) => "The saved records are damaged, so the program stopped before using them; restoring a recent backup is the way on.".to_string(),
            StoreError::NotOurs => "This data folder holds saved records that this program did not make, so it was left alone.".to_string(),
            StoreError::MigrationFailed { .. } => "Bringing the saved records up to date failed, so they were left as they were and a backup was made first.".to_string(),
            StoreError::BlobMissing(_) => "A saved file that this work refers to is missing.".to_string(),
            StoreError::BlobCorrupt(_) => "A saved file was damaged on the disk, so it was not used.".to_string(),
            StoreError::BackupBad(why) => format!("This backup cannot be used: {why}."),
            StoreError::RestoreRefused(why) => format!("Nothing was restored: {why}."),
            StoreError::KeyUsed(_) => "That request was already carried out once.".to_string(),
            StoreError::KeyConflict(_) => "That request number was already used for a different request, so nothing was done.".to_string(),
            StoreError::DiskFull => "The disk is full, so nothing could be saved; free some space and try again.".to_string(),
            StoreError::Unreadable(_) => "A saved record could not be understood, so it was not used.".to_string(),
            StoreError::Io(_) => "The program could not read or write a file in its data folder.".to_string(),
            StoreError::Db(_) => "The saved records could not be read or written.".to_string(),
        }
    }

    /// The technical part, for logs; never shown in a simple view.
    pub fn detail(&self) -> Option<String> {
        match self {
            StoreError::Damaged(d)
            | StoreError::Unreadable(d)
            | StoreError::Io(d)
            | StoreError::Db(d)
            | StoreError::KeyUsed(d)
            | StoreError::KeyConflict(d) => Some(d.clone()),
            StoreError::MigrationFailed { to, detail } => {
                Some(format!("migration to version {to}: {detail}"))
            }
            StoreError::BlobMissing(h) | StoreError::BlobCorrupt(h) => Some(h.as_str().to_string()),
            StoreError::Locked
            | StoreError::DiskFull
            | StoreError::NewerSchema { .. }
            | StoreError::NeedsMigration { .. }
            | StoreError::NotOurs
            | StoreError::BackupBad(_)
            | StoreError::RestoreRefused(_) => None,
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.plain())
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        let detail = e.to_string();
        let code = e.sqlite_error_code();
        let is = |wanted: rusqlite::ErrorCode| code == Some(wanted);
        if is(rusqlite::ErrorCode::DiskFull) {
            StoreError::DiskFull
        } else if is(rusqlite::ErrorCode::NotADatabase) || is(rusqlite::ErrorCode::DatabaseCorrupt)
        {
            StoreError::Damaged(detail)
        } else if is(rusqlite::ErrorCode::DatabaseBusy) || is(rusqlite::ErrorCode::DatabaseLocked) {
            StoreError::Locked
        } else {
            StoreError::Db(detail)
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> StoreError {
        if e.kind() == std::io::ErrorKind::StorageFull {
            return StoreError::DiskFull;
        }
        StoreError::Io(e.to_string())
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> StoreError {
        StoreError::Unreadable(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;
