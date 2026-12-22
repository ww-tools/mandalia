//! Who may call: bearer tokens (kept only as hashes), the window session of the native app
//! (a single-use address that turns into a cookie) and the shell's session secret.
//!
//! Token and session hashes are one owner-only file under the data root, so that the window
//! stays signed in over a restart. No plain secret is ever written, logged or answered,
//! except the one time a new token or code is handed out.

use domain::time::{Span, Time};
use domain::types::{RunnerId, sha256_hex};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) const CODE_LIFE: Span = Span::from_secs(60);
pub(crate) const SESSION_LIFE: Span = Span::from_days(30);
/// How long a new runner token may wait for its worker to register.
pub(crate) const RUNNER_TOKEN_LIFE: Span = Span::from_hours(1);
const MAX_CODES: usize = 32;
const MAX_SESSIONS: usize = 16;
const FILE: &str = "api-auth.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenRole {
    Admin,
    Runner,
    Module,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Token {
    hash: String,
    role: TokenRole,
    /// The one worker a runner token belongs to, once it has registered.
    #[serde(default)]
    runner: Option<RunnerId>,
    /// A runner token nobody has registered with stops working then.
    #[serde(default)]
    expires: Option<Time>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Session {
    hash: String,
    expires: Time,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    tokens: Vec<Token>,
    sessions: Vec<Session>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenInfo {
    pub role: TokenRole,
    pub runner: Option<RunnerId>,
    pub hash: String,
}

struct Inner {
    saved: Saved,
    /// Single-use codes of the window: hash to the moment they stop working.
    codes: BTreeMap<String, Time>,
}

pub struct Auth {
    path: PathBuf,
    shell_secret: Option<String>,
    inner: Mutex<Inner>,
}

/// 32 random bytes as hexadecimal.
pub(crate) fn random_secret() -> std::io::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Compares two texts in a time that does not depend on where they differ.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut differ = a.len() ^ b.len();
    for (i, byte) in a.iter().enumerate() {
        differ |= usize::from(byte ^ b.get(i).copied().unwrap_or(0));
    }
    std::hint::black_box(differ) == 0
}

fn hash(secret: &str) -> String {
    sha256_hex(secret.as_bytes())
}

/// Writes a file only its owner can read, all at once.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = path.with_extension("new");
    let _ = std::fs::remove_file(&temp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&temp, path)
}

impl Auth {
    pub fn open(root: &Path, shell_secret: Option<String>) -> std::io::Result<Auth> {
        let path = root.join(FILE);
        let saved = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| std::io::Error::other("the sign-in records cannot be read"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(e),
        };
        Ok(Auth {
            path,
            shell_secret: shell_secret.filter(|s| !s.is_empty()),
            inner: Mutex::new(Inner {
                saved,
                codes: BTreeMap::new(),
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, saved: &Saved) -> std::io::Result<()> {
        write_private(&self.path, &serde_json::to_vec(saved)?)
    }

    /// Keeps the hash of a token the caller chose.
    pub fn add_token(
        &self,
        role: TokenRole,
        secret: &str,
        runner: Option<RunnerId>,
        expires: Option<Time>,
    ) -> std::io::Result<()> {
        let mut inner = self.lock();
        let digest = hash(secret);
        // There is one admin key, and one key for a worker that is named when the key is made:
        // a new one ends the one before it.
        let replaced = |t: &Token| {
            t.role == role && (role == TokenRole::Admin || runner.is_some() && t.runner == runner)
        };
        inner
            .saved
            .tokens
            .retain(|t| t.hash != digest && !replaced(t));
        inner.saved.tokens.push(Token {
            hash: digest,
            role,
            runner,
            expires,
        });
        self.save(&inner.saved)
    }

    pub fn issue_token(
        &self,
        role: TokenRole,
        runner: Option<RunnerId>,
        expires: Option<Time>,
    ) -> std::io::Result<String> {
        let secret = random_secret()?;
        self.add_token(role, &secret, runner, expires)?;
        Ok(secret)
    }

    /// The token this bearer text is, if it still works.
    pub fn token(&self, secret: &str, now: Time) -> Option<TokenInfo> {
        let digest = hash(secret);
        let inner = self.lock();
        let mut found = None;
        // Every entry is compared, so the time taken says nothing about which one matched.
        for t in &inner.saved.tokens {
            if same(&t.hash, &digest) && t.expires.is_none_or(|end| now < end) {
                found = Some(TokenInfo {
                    role: t.role,
                    runner: t.runner.clone(),
                    hash: t.hash.clone(),
                });
            }
        }
        found
    }

    /// Forgets the tokens nobody registered with in time.
    pub(crate) fn prune(&self, now: Time) -> std::io::Result<()> {
        let mut inner = self.lock();
        let before = inner.saved.tokens.len();
        inner
            .saved
            .tokens
            .retain(|t| t.expires.is_none_or(|end| now < end));
        if inner.saved.tokens.len() == before {
            return Ok(());
        }
        self.save(&inner.saved)
    }

    /// The worker a token belongs to now.
    pub(crate) fn runner_of(&self, token_hash: &str) -> Option<RunnerId> {
        let inner = self.lock();
        let found = inner.saved.tokens.iter().find(|t| t.hash == token_hash);
        found.and_then(|t| t.runner.clone())
    }

    /// Ties a runner token to the worker that registered with it; it no longer expires.
    pub(crate) fn bind_runner(&self, token_hash: &str, runner: &RunnerId) -> std::io::Result<()> {
        let mut inner = self.lock();
        for t in &mut inner.saved.tokens {
            if t.hash == token_hash {
                t.runner = Some(runner.clone());
                t.expires = None;
            }
        }
        self.save(&inner.saved)
    }

    /// The runner names that tokens already belong to.
    pub(crate) fn bound_runners(&self) -> Vec<RunnerId> {
        let inner = self.lock();
        inner
            .saved
            .tokens
            .iter()
            .filter_map(|t| t.runner.clone())
            .collect()
    }

    pub(crate) fn is_shell_secret(&self, presented: &str) -> bool {
        self.shell_secret
            .as_ref()
            .is_some_and(|s| same(&hash(s), &hash(presented)))
    }

    /// A new single-use code for `/enter`.
    pub(crate) fn new_code(&self, now: Time) -> std::io::Result<String> {
        let code = random_secret()?;
        let mut inner = self.lock();
        inner.codes.retain(|_, end| now < *end);
        while inner.codes.len() >= MAX_CODES {
            inner.codes.pop_first();
        }
        inner.codes.insert(hash(&code), now.plus(CODE_LIFE));
        Ok(code)
    }

    /// Uses a code up and gives the session cookie's value; `None` when the code does not work.
    pub(crate) fn enter(&self, code: &str, now: Time) -> std::io::Result<Option<String>> {
        let session = random_secret()?;
        let mut inner = self.lock();
        match inner.codes.remove(&hash(code)) {
            Some(end) if now < end => {}
            Some(_) | None => return Ok(None),
        }
        inner.saved.sessions.retain(|s| now < s.expires);
        while inner.saved.sessions.len() >= MAX_SESSIONS {
            inner.saved.sessions.remove(0);
        }
        inner.saved.sessions.push(Session {
            hash: hash(&session),
            expires: now.plus(SESSION_LIFE),
        });
        self.save(&inner.saved)?;
        Ok(Some(session))
    }

    pub(crate) fn has_session(&self, cookie: &str, now: Time) -> bool {
        let digest = hash(cookie);
        let inner = self.lock();
        inner.saved.sessions.iter().fold(false, |found, s| {
            found | (same(&s.hash, &digest) && now < s.expires)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("api-auth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn comparison_is_exact() {
        assert!(same("abc", "abc"));
        for other in ["abd", "ab", "abcd", ""] {
            assert!(!same("abc", other), "{other}");
        }
    }

    #[test]
    fn tokens_and_sessions_are_kept_only_as_hashes_and_survive_a_restart() {
        let dir = folder("hashes");
        let auth = Auth::open(&dir, None).unwrap();
        let token = auth.issue_token(TokenRole::Admin, None, None).unwrap();
        let code = auth.new_code(Time::EPOCH).unwrap();
        let session = auth.enter(&code, Time::EPOCH).unwrap().unwrap();
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        for secret in [&token, &code, &session] {
            assert!(!text.contains(secret.as_str()));
        }
        let again = Auth::open(&dir, None).unwrap();
        assert!(again.token(&token, Time::EPOCH).is_some());
        assert!(again.has_session(&session, Time::EPOCH));
        assert!(!again.has_session(&session, Time::EPOCH.plus(SESSION_LIFE)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_code_works_once_and_not_after_its_minute() {
        let dir = folder("codes");
        let auth = Auth::open(&dir, None).unwrap();
        let code = auth.new_code(Time::EPOCH).unwrap();
        assert!(auth.enter(&code, Time::EPOCH).unwrap().is_some());
        assert!(auth.enter(&code, Time::EPOCH).unwrap().is_none());
        let late = auth.new_code(Time::EPOCH).unwrap();
        assert!(
            auth.enter(&late, Time::EPOCH.plus(CODE_LIFE))
                .unwrap()
                .is_none()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
