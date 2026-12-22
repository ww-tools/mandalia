//! Backups of the database: a file made with SQLite's online backup, a small description next
//! to it (what it was made from, its size and a digest of the file and of every table), a way
//! to restore it into a root, a check that restores into a scratch root and compares, and
//! the rule for how many to keep. Only the database is in a backup: never `secrets/`, and
//! the blobs are files of their own.

use crate::error::{Result, StoreError};
use crate::migrate;
use crate::store::{Layout, Store, take_lock};
use domain::time::Time;
use rusqlite::backup::Backup;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The label of a backup made just before the records are brought up to date.
pub(crate) const BEFORE_MIGRATION: &str = "before-migration";

/// How a backup describes itself, in `<name>.json` beside `<name>.sqlite`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    /// The name without an extension. It starts with the number of the backup, so names sort
    /// in the order the backups were made, whatever the clock said.
    pub name: String,
    /// The place of the backup in the order they were made, counted by the store. Backups made
    /// before the counter existed have 0 and are ordered by their names.
    #[serde(default)]
    pub number: u64,
    pub label: String,
    pub made: Time,
    /// The version of the records in the backup.
    pub schema: u32,
    pub bytes: u64,
    /// SHA-256 of the database file.
    pub digest: String,
    /// Rows and a digest of the content, for every table.
    pub tables: BTreeMap<String, TableSum>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSum {
    pub rows: u64,
    pub digest: String,
}

/// What a check of a backup found out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub name: String,
    pub tables: usize,
    pub rows: u64,
}

fn db_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.sqlite"))
}

fn info_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.json"))
}

fn bad(why: impl Into<String>) -> StoreError {
    StoreError::BackupBad(why.into())
}

impl Store {
    /// Makes a backup now, into the backups folder of this root. The file is complete before
    /// it gets its name: a crash in the middle leaves only a leftover that is never listed.
    pub fn backup(&self, label: &str, now: Time) -> Result<BackupInfo> {
        let dir = &self.layout.backups;
        fs::create_dir_all(dir)?;
        let highest = list_backups(dir)?.last().map_or(0, |b| b.number);
        let number = self.next_backup_number(highest)?;
        let name = fresh_name(dir, number, label, now);
        let temp = dir.join(format!("{name}.partial"));
        let _ = fs::remove_file(&temp);
        let made = copy_database(&self.conn, &temp)
            .and_then(|()| describe(&temp, &name, number, label, now));
        let info = match made {
            Ok(info) => info,
            Err(e) => {
                let _ = fs::remove_file(&temp);
                return Err(e);
            }
        };
        let manifest = serde_json::to_string_pretty(&info)?;
        let placed = fs::rename(&temp, db_path(dir, &name))
            .and_then(|()| write_atomic(&info_path(dir, &name), manifest.as_bytes()));
        if let Err(e) = placed {
            let _ = fs::remove_file(&temp);
            let _ = fs::remove_file(db_path(dir, &name));
            return Err(e.into());
        }
        Ok(info)
    }

    /// Takes the next number of a backup from the counter in the records. The counter is
    /// raised before the copy is made, so the copy holds it and a restored root goes on from it.
    /// `highest` is the largest number already in the folder: records put back from an older
    /// copy hold an older counter, and their next backup must still be the newest.
    fn next_backup_number(&self, highest: u64) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            "UPDATE counters SET value = max(value, ?1) + 1 WHERE name = 'backup' RETURNING value",
            [i64::try_from(highest).unwrap_or(i64::MAX - 1)],
            |r| r.get(0),
        )?;
        u64::try_from(n).map_err(|_| StoreError::Db("a negative backup number".to_string()))
    }

    /// The backups of this root, oldest first: in the order they were made, not by their clock.
    pub fn backups(&self) -> Result<Vec<BackupInfo>> {
        list_backups(&self.layout.backups)
    }

    /// Restores into a scratch root and compares it, table by table, with what the backup
    /// says it holds. Nothing in this root changes.
    pub fn verify_backup(&self, name: &str, scratch: &Path) -> Result<Verified> {
        verify_backup(&self.layout.backups, name, scratch)
    }

    /// Keeps the newest `keep` backups, and the newest one made before a migration, whatever
    /// its age. Returns the names removed.
    pub fn prune_backups(&self, keep: usize) -> Result<Vec<String>> {
        let all = self.backups()?;
        let protected = all
            .iter()
            .rev()
            .find(|b| b.label.starts_with(BEFORE_MIGRATION))
            .map(|b| b.name.clone());
        let surplus = all.len().saturating_sub(keep);
        let mut removed = Vec::new();
        for info in all.iter().take(surplus) {
            if protected.as_deref() == Some(info.name.as_str()) {
                continue;
            }
            let dir = &self.layout.backups;
            fs::remove_file(info_path(dir, &info.name))?;
            let _ = fs::remove_file(db_path(dir, &info.name));
            removed.push(info.name.clone());
        }
        clear_leftovers(&self.layout.backups)?;
        Ok(removed)
    }
}

/// Removes what a crash left in the backups folder: half-written files, and a copy of the
/// records whose description was never written. A backup is never in either state while the
/// one writer (this store) is running, so nothing in use is touched.
fn clear_leftovers(dir: &Path) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let stem = name.strip_suffix(".sqlite");
        let half_written = name.ends_with(".partial");
        let undescribed = stem.is_some_and(|s| !info_path(dir, s).exists());
        if half_written || undescribed {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// The backups in a folder, oldest first. A description that cannot be read is skipped here
/// and refused when that backup is asked for.
pub(crate) fn list_backups(dir: &Path) -> Result<Vec<BackupInfo>> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out: Vec<BackupInfo> = Vec::new();
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Some(info) = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<BackupInfo>(&text).ok())
        {
            out.push(info);
        }
    }
    out.sort_by(|a, b| a.number.cmp(&b.number).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

fn read_info(dir: &Path, name: &str) -> Result<BackupInfo> {
    let text =
        fs::read_to_string(info_path(dir, name)).map_err(|_| bad("its description is missing"))?;
    let info: BackupInfo =
        serde_json::from_str(&text).map_err(|_| bad("its description cannot be read"))?;
    if info.name != name {
        return Err(bad("its description belongs to another backup"));
    }
    Ok(info)
}

/// Size and SHA-256 of a file, read once, in pieces (a file may be larger than memory).
fn file_digest(path: &Path) -> std::io::Result<(u64, String)> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok((len, hex_of(hasher)));
        }
        hasher.update(&buf[..n]);
        len += n as u64;
    }
}

fn hex_of(hasher: Sha256) -> String {
    let mut out = String::with_capacity(64);
    for byte in hasher.finalize() {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 15), 16).unwrap_or('0'));
    }
    out
}

/// Copies the backup's file to `to`, hashing the very bytes it writes, and keeps the copy only
/// if they are the bytes the description names. The file is read once, so it cannot change
/// between being checked and being used.
fn copy_verified(dir: &Path, info: &BackupInfo, to: &Path) -> Result<()> {
    let missing = || bad("its copy of the records is missing");
    let mut from = fs::File::open(db_path(dir, &info.name)).map_err(|_| missing())?;
    let result = (|| -> Result<()> {
        let mut out = fs::File::create(to)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut len = 0u64;
        loop {
            let n = from.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            len += n as u64;
        }
        out.sync_all()?;
        if len != info.bytes || hex_of(hasher) != info.digest {
            return Err(bad("its copy of the records was changed or damaged"));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(to);
    }
    result
}

/// Puts a backup in place as the database of `into_root`, which must not have one.
/// Takes the root's lock while it does, so a running program is never written under.
pub fn restore(backups: &Path, name: &str, into_root: &Path) -> Result<BackupInfo> {
    let info = read_info(backups, name)?;
    let layout = Layout::new(into_root);
    let _lock = take_lock(&layout)?;
    // A log file left beside a missing database would be replayed over the restored copy.
    let leftover = |suffix: &str| {
        let mut p = layout.db_file.clone().into_os_string();
        p.push(suffix);
        PathBuf::from(p).exists()
    };
    if layout.db_file.exists() || leftover("-wal") || leftover("-shm") {
        return Err(StoreError::RestoreRefused(
            "that folder already holds records and this would overwrite them".to_string(),
        ));
    }
    let mut temp = layout.db_file.clone().into_os_string();
    temp.push(".partial");
    let temp = PathBuf::from(temp);
    copy_verified(backups, &info, &temp)?;
    if let Err(e) = fs::rename(&temp, &layout.db_file) {
        let _ = fs::remove_file(&temp);
        return Err(e.into());
    }
    Ok(info)
}

/// Restores a backup into `scratch` (a folder that does not hold records yet), opens the
/// copy, and compares every table with the description.
pub fn verify_backup(backups: &Path, name: &str, scratch: &Path) -> Result<Verified> {
    let info = restore(backups, name, scratch)?;
    let layout = Layout::new(scratch);
    let outcome = compare(&layout.db_file, &info);
    for suffix in ["", "-wal", "-shm"] {
        let mut path = layout.db_file.clone().into_os_string();
        path.push(suffix);
        let _ = fs::remove_file(PathBuf::from(path));
    }
    outcome
}

fn compare(file: &Path, info: &BackupInfo) -> Result<Verified> {
    let conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    crate::store::quick_check(&conn).map_err(|_| bad("the copy restored from it is damaged"))?;
    let version = migrate::user_version(&conn)?;
    if version != info.schema {
        return Err(bad("the version of its records is not the one it says"));
    }
    let sums = table_sums(&conn)?;
    if sums != info.tables {
        return Err(bad(
            "the copy restored from it is not what it says it holds",
        ));
    }
    Ok(Verified {
        name: info.name.clone(),
        tables: sums.len(),
        rows: sums.values().map(|s| s.rows).sum(),
    })
}

fn fresh_name(dir: &Path, number: u64, label: &str, now: Time) -> String {
    let c = now.civil();
    let label: String = label
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let base = format!(
        "{number:08}-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}-{label}",
        c.year, c.month, c.day, c.hour, c.minute, c.second, c.millis
    );
    let mut name = base.clone();
    let mut n = 1;
    while db_path(dir, &name).exists() || info_path(dir, &name).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

/// SQLite's online backup into a plain single file (no log file beside it).
fn copy_database(from: &Connection, to: &Path) -> Result<()> {
    {
        let mut dest = Connection::open(to)?;
        let backup = Backup::new(from, &mut dest)?;
        backup.run_to_completion(256, Duration::from_millis(5), None)?;
    }
    let dest = Connection::open(to)?;
    let mode: String =
        dest.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("delete") {
        return Err(StoreError::Db(format!("backup journal mode is {mode}")));
    }
    Ok(())
}

fn describe(file: &Path, name: &str, number: u64, label: &str, now: Time) -> Result<BackupInfo> {
    let (bytes, digest) = file_digest(file)?;
    let conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    crate::store::quick_check(&conn)?;
    Ok(BackupInfo {
        name: name.to_string(),
        number,
        label: label.to_string(),
        made: now,
        schema: migrate::user_version(&conn)?,
        bytes,
        digest,
        tables: table_sums(&conn)?,
    })
}

/// Row count and content digest of every table, by name.
pub(crate) fn table_sums(conn: &Connection) -> Result<BTreeMap<String, TableSum>> {
    let mut names = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let tables: Vec<String> = names
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    let mut out = BTreeMap::new();
    for table in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid"))?;
        let width = stmt.column_count();
        let mut rows = stmt.query([])?;
        let mut text = Sha256::new();
        let mut count = 0u64;
        while let Some(row) = rows.next()? {
            count += 1;
            for i in 0..width {
                match row.get_ref(i)? {
                    ValueRef::Null => text.update(b"n;"),
                    ValueRef::Integer(v) => text.update(format!("i{v};").as_bytes()),
                    ValueRef::Real(v) => text.update(format!("r{v};").as_bytes()),
                    ValueRef::Text(t) => {
                        text.update(format!("t{}:", t.len()).as_bytes());
                        text.update(t);
                    }
                    ValueRef::Blob(b) => {
                        text.update(format!("b{}:", b.len()).as_bytes());
                        text.update(b);
                    }
                }
            }
            text.update(b"\n");
        }
        out.insert(
            table,
            TableSum {
                rows: count,
                digest: hex_of(text),
            },
        );
    }
    Ok(out)
}

/// A file written whole or not at all: to a temporary name, flushed, then renamed.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".partial");
    let temp = PathBuf::from(temp);
    let written = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

impl Store {
    /// The same row counts and digests the backups carry, for the live records.
    #[cfg(test)]
    pub(crate) fn table_sums(&self) -> Result<BTreeMap<String, TableSum>> {
        table_sums(&self.conn)
    }
}
