//! The logs of attempts, under the data root. A worker sends raw bytes at an offset; a stored
//! secret's value is replaced before a line is kept, so a line is held in memory until it is
//! whole (a secret cut in two by two sends would otherwise get past).

use crate::settings::{self, CONFIG_FILE};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The most bytes of one attempt's log that are kept.
const MAX_LOG: u64 = 16 * 1024 * 1024;
/// A line longer than this is stored in pieces.
const MAX_HELD: usize = 64 * 1024;
const REMOVED: &[u8] = b"[removed]";
const SECRET_MIN: usize = 6;
const SECRET_FILE_MAX: u64 = 64 * 1024;

#[derive(Default)]
struct Held {
    /// Bytes of the worker's stream that are in the file (after redaction).
    taken: u64,
    /// The unfinished line, raw, in memory only.
    pending: Vec<u8>,
}

pub struct Logs {
    dir: PathBuf,
    secrets_dir: PathBuf,
    settings_file: PathBuf,
    env: Vec<(String, String)>,
    /// Every value seen since the start. A step that is running still holds a key that was
    /// replaced or removed, so none is forgotten.
    seen: Mutex<BTreeSet<String>>,
    held: Mutex<BTreeMap<String, Held>>,
}

fn collect_secrets(dir: &Path, depth: u32, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() && depth < 3 {
            collect_secrets(&entry.path(), depth + 1, out);
        } else if meta.is_file()
            // The store's list of names holds no value.
            && entry.file_name() != "index.json"
            && meta.len() <= SECRET_FILE_MAX
            && let Ok(text) = std::fs::read_to_string(entry.path())
        {
            out.extend(text.lines().map(|l| l.trim().to_string()));
        }
    }
}

/// The values the settings name outside the store: `env:` and `file:`.
fn named(settings_file: &Path, env: &[(String, String)], out: &mut Vec<String>) {
    let Ok(text) = std::fs::read_to_string(settings_file) else {
        return;
    };
    for (_, reference) in settings::references(&config::parse(&text).config) {
        if let Some(name) = reference.strip_prefix("env:") {
            let found = env.iter().filter(|(k, _)| k == name);
            out.extend(found.map(|(_, v)| v.trim().to_string()));
        } else if let Some(path) = reference.strip_prefix("file:")
            && std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= SECRET_FILE_MAX)
            && let Ok(value) = std::fs::read_to_string(path)
        {
            out.extend(value.lines().map(|l| l.trim().to_string()));
        }
    }
}

/// Replaces every occurrence of every secret; the longest secrets first.
pub(crate) fn redact(bytes: &[u8], secrets: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match secrets
            .iter()
            .find(|s| bytes[at..].starts_with(s.as_bytes()))
        {
            Some(secret) => {
                out.extend_from_slice(REMOVED);
                at += secret.len();
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    out
}

/// Where a too long unfinished line can be cut without cutting a secret in two.
fn safe_cut(bytes: &[u8], secrets: &[String]) -> usize {
    let longest = secrets.first().map_or(0, String::len);
    let mut cut = bytes.len().saturating_sub(longest);
    // A secret that starts before the cut moves the cut past its end, and so on from there.
    let mut start = cut.saturating_sub(longest);
    while start < cut {
        for secret in secrets {
            if bytes[start..].starts_with(secret.as_bytes()) {
                cut = cut.max(start + secret.len());
            }
        }
        start += 1;
    }
    cut
}

impl Logs {
    /// `extra` are values to remove that are in no file; `env` is what `env:` names.
    pub fn new(
        root: &Path,
        extra: Vec<String>,
        env: Vec<(String, String)>,
    ) -> std::io::Result<Logs> {
        let dir = root.join("logs");
        std::fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        Ok(Logs {
            dir,
            secrets_dir: root.join("secrets"),
            settings_file: root.join(CONFIG_FILE),
            env,
            seen: Mutex::new(extra.into_iter().collect()),
            held: Mutex::new(BTreeMap::new()),
        })
    }

    /// Every secret seen since the start, longest first.
    pub fn secrets(&self) -> Vec<String> {
        let mut now = Vec::new();
        collect_secrets(&self.secrets_dir, 0, &mut now);
        named(&self.settings_file, &self.env, &mut now);
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.extend(now);
        let mut all: Vec<String> = seen
            .iter()
            .filter(|s| s.len() >= SECRET_MIN)
            .cloned()
            .collect();
        all.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        all
    }

    fn file(&self, attempt: &str) -> PathBuf {
        self.dir.join(format!("{attempt}.log"))
    }

    fn mark(&self, attempt: &str) -> PathBuf {
        self.dir.join(format!("{attempt}.taken"))
    }

    fn committed(&self, attempt: &str) -> u64 {
        std::fs::read_to_string(self.mark(attempt))
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0)
    }

    fn keep(
        &self,
        attempt: &str,
        held: &mut Held,
        raw: usize,
        secrets: &[String],
    ) -> std::io::Result<()> {
        if raw == 0 {
            return Ok(());
        }
        let clean = redact(&held.pending[..raw], secrets);
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.file(attempt))?;
        if file.metadata()?.len() < MAX_LOG {
            file.write_all(&clean)?;
        }
        held.pending.drain(..raw);
        held.taken += raw as u64;
        std::fs::write(self.mark(attempt), held.taken.to_string())
    }

    /// Takes the bytes the worker says start at `offset`. A repeat changes nothing; a gap
    /// changes nothing. The answer is how many bytes are now held, where the next send starts.
    /// `attempt` must be an attempt id (the caller has checked it).
    pub(crate) fn append(&self, attempt: &str, offset: u64, bytes: &[u8]) -> std::io::Result<u64> {
        let secrets = self.secrets();
        let mut all = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let held = all.entry(attempt.to_string()).or_insert_with(|| Held {
            taken: self.committed(attempt),
            pending: Vec::new(),
        });
        let have = held.taken + held.pending.len() as u64;
        if offset <= have
            && let Some(new) = bytes.get(usize::try_from(have - offset).unwrap_or(usize::MAX)..)
        {
            held.pending.extend_from_slice(new);
            if let Some(end) = held.pending.iter().rposition(|b| *b == b'\n') {
                self.keep(attempt, held, end + 1, &secrets)?;
            }
            if held.pending.len() > MAX_HELD {
                let cut = safe_cut(&held.pending, &secrets);
                self.keep(attempt, held, cut, &secrets)?;
            }
        }
        Ok(held.taken + held.pending.len() as u64)
    }

    /// Stores what is left of an attempt that has ended.
    pub fn finish(&self, attempt: &str) -> std::io::Result<()> {
        let secrets = self.secrets();
        let mut all = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(mut held) = all.remove(attempt) {
            let rest = held.pending.len();
            self.keep(attempt, &mut held, rest, &secrets)?;
        }
        Ok(())
    }

    /// Stores what is left of every attempt that is not among the `live` ones, so that an
    /// attempt which ended some other way holds no memory and loses no line.
    pub(crate) fn finish_all_but(&self, live: &BTreeSet<String>) -> std::io::Result<()> {
        let ended: Vec<String> = {
            let all = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            all.keys().filter(|a| !live.contains(*a)).cloned().collect()
        };
        ended.iter().try_for_each(|attempt| self.finish(attempt))
    }

    /// Text from the byte `from` of the kept log, at most `max` bytes, cut between characters:
    /// (start, next, text, whether that is the end of what is kept).
    pub fn read(
        &self,
        attempt: &str,
        from: u64,
        max: usize,
    ) -> std::io::Result<(u64, u64, String, bool)> {
        let mut file = match std::fs::File::open(self.file(attempt)) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((0, 0, String::new(), true));
            }
            Err(e) => return Err(e),
        };
        let length = file.metadata()?.len();
        let from = from.min(length);
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.take(max as u64).read_to_end(&mut bytes)?;
        if from + (bytes.len() as u64) < length
            && let Err(e) = std::str::from_utf8(&bytes)
            && e.error_len().is_none()
            && e.valid_up_to() > 0
        {
            bytes.truncate(e.valid_up_to());
        }
        let next = from + bytes.len() as u64;
        Ok((
            from,
            next,
            String::from_utf8_lossy(&bytes).into_owned(),
            next == length,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("api-logs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("secrets")).unwrap();
        dir
    }

    #[test]
    fn a_secret_split_over_two_sends_and_a_long_line_is_still_removed() {
        let dir = folder("split");
        std::fs::write(dir.join("secrets/one"), "canary-value-123\n").unwrap();
        let logs = Logs::new(&dir, vec![], vec![]).unwrap();
        assert_eq!(logs.append("a-1", 0, b"x canary-va").unwrap(), 11);
        assert_eq!(logs.append("a-1", 11, b"lue-123 y\n").unwrap(), 21);
        let long = [
            vec![b'z'; MAX_HELD - 4],
            b"canary-value-123".to_vec(),
            vec![b'q'; 40],
        ]
        .concat();
        let end = logs.append("a-1", 21, &long).unwrap();
        logs.finish("a-1").unwrap();
        let (_, _, text, done) = logs.read("a-1", 0, usize::MAX).unwrap();
        assert!(done && !text.contains("canary"), "secret kept");
        assert!(text.starts_with("x [removed] y\n"));
        assert_eq!(logs.committed("a-1"), end);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_repeat_and_a_gap_change_nothing() {
        let dir = folder("repeat");
        let logs = Logs::new(&dir, vec![], vec![]).unwrap();
        assert_eq!(logs.append("a-2", 0, b"one\n").unwrap(), 4);
        assert_eq!(logs.append("a-2", 0, b"one\n").unwrap(), 4);
        assert_eq!(logs.append("a-2", 9, b"far\n").unwrap(), 4);
        assert_eq!(logs.append("a-2", 2, b"e\ntwo\n").unwrap(), 8);
        assert_eq!(logs.read("a-2", 0, 100).unwrap().2, "one\ntwo\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_read_does_not_cut_a_character() {
        let dir = folder("chars");
        let logs = Logs::new(&dir, vec![], vec![]).unwrap();
        logs.append("a-3", 0, "ab\u{e9}\n".as_bytes()).unwrap();
        let (_, next, text, done) = logs.read("a-3", 0, 3).unwrap();
        assert_eq!((next, text.as_str(), done), (2, "ab", false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
