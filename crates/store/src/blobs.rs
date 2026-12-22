//! The blob store: content-addressed files under the data root, `blobs/<aa>/<hash>`, where
//! the hash is the SHA-256 of the content. A blob is written to a temporary name and renamed,
//! so a reader never sees half of one, and it is checked against its name every time it is
//! read, so a damaged file is found and not used.

use crate::error::{Result, StoreError};
use crate::store::Layout;
use domain::types::BlobHash;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A temporary file untouched for this long is no write in progress, whoever made it.
const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(3600);

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct Blobs {
    dir: PathBuf,
    /// Files a read found damaged and nobody has been told of yet; shared by every copy.
    damaged: Arc<Mutex<BTreeSet<BlobHash>>>,
}

/// What a scan of every blob found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlobReport {
    pub checked: u64,
    /// Files whose content does not match their name.
    pub damaged: Vec<BlobHash>,
    /// Leftovers of writes that never finished; they are removed by the scan.
    pub leftovers_removed: u64,
}

impl Blobs {
    pub(crate) fn new(layout: &Layout) -> Blobs {
        Blobs {
            dir: layout.blobs.clone(),
            damaged: Arc::default(),
        }
    }

    fn path_of(&self, hash: &BlobHash) -> PathBuf {
        let name = hash.as_str();
        self.dir.join(name.get(..2).unwrap_or("00")).join(name)
    }

    /// Keeps the bytes and returns their hash. Keeping the same bytes twice is free.
    pub fn put(&self, bytes: &[u8]) -> Result<BlobHash> {
        let hash = BlobHash::of(bytes);
        let path = self.path_of(&hash);
        if fs::read(&path).is_ok_and(|have| BlobHash::of(&have) == hash) {
            return Ok(hash);
        }
        let shard = path
            .parent()
            .ok_or_else(|| StoreError::Io("no folder for a blob".to_string()))?;
        fs::create_dir_all(shard)?;
        let temp_dir = self.dir.join(".tmp");
        fs::create_dir_all(&temp_dir)?;
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = temp_dir.join(format!("{}.{}.{n}", hash.as_str(), std::process::id()));
        let written = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(&temp, &path)
        })();
        if let Err(e) = written {
            let _ = fs::remove_file(&temp);
            return Err(e.into());
        }
        // Best effort: not every system lets a folder be opened to flush it.
        if let Ok(dir) = fs::File::open(shard) {
            let _ = dir.sync_all();
        }
        Ok(hash)
    }

    /// The bytes of a blob, checked against its hash.
    pub fn get(&self, hash: &BlobHash) -> Result<Vec<u8>> {
        let bytes = match fs::read(self.path_of(hash)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(StoreError::BlobMissing(hash.clone()));
            }
            Err(e) => return Err(e.into()),
        };
        if BlobHash::of(&bytes) == *hash {
            Ok(bytes)
        } else {
            self.found().insert(hash.clone());
            Err(StoreError::BlobCorrupt(hash.clone()))
        }
    }

    /// The size of a blob in bytes; `None` when there is none.
    pub fn size(&self, hash: &BlobHash) -> Option<u64> {
        std::fs::metadata(self.path_of(hash)).ok().map(|m| m.len())
    }

    fn found(&self) -> MutexGuard<'_, BTreeSet<BlobHash>> {
        self.damaged.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The files found damaged since this was last asked, by any read or scan.
    pub fn take_damaged(&self) -> Vec<BlobHash> {
        std::mem::take(&mut *self.found()).into_iter().collect()
    }

    pub fn has(&self, hash: &BlobHash) -> bool {
        self.path_of(hash).is_file()
    }

    /// Removes a blob; true when there was one.
    pub fn remove(&self, hash: &BlobHash) -> Result<bool> {
        match fs::remove_file(self.path_of(hash)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Every blob that is stored, in name order.
    pub fn list(&self) -> Result<Vec<BlobHash>> {
        let mut out = Vec::new();
        for shard in read_dir_sorted(&self.dir)? {
            if shard.file_name().is_some_and(|n| n == ".tmp") || !shard.is_dir() {
                continue;
            }
            for file in read_dir_sorted(&shard)? {
                let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if let Ok(hash) = BlobHash::parse(name) {
                    out.push(hash);
                }
            }
        }
        Ok(out)
    }

    /// Reads every blob and checks it; removes the leftovers of unfinished writes.
    pub fn check_all(&self) -> Result<BlobReport> {
        let mut report = BlobReport::default();
        for hash in self.list()? {
            report.checked += 1;
            match self.get(&hash) {
                Ok(_) => {}
                Err(StoreError::BlobCorrupt(h)) => report.damaged.push(h),
                Err(StoreError::BlobMissing(_)) => {}
                Err(e) => return Err(e),
            }
        }
        for leftover in read_dir_sorted(&self.dir.join(".tmp"))? {
            if !is_in_progress(&leftover) && fs::remove_file(&leftover).is_ok() {
                report.leftovers_removed += 1;
            }
        }
        Ok(report)
    }
}

/// A temporary file of this program's own, recently touched, belongs to a write that is still
/// running on another thread: a scan must not delete it. Anything else is a leftover.
fn is_in_progress(temp: &Path) -> bool {
    let name = temp.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let mut parts = name.rsplitn(3, '.');
    let _counter = parts.next();
    let pid = parts.next().and_then(|p| p.parse::<u32>().ok());
    let recent = fs::metadata(temp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < STALE_AFTER);
    pid == Some(std::process::id()) && recent
}

fn read_dir_sorted(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    out.sort();
    Ok(out)
}
