//! The engine: one loop that decides, and the steps it starts.
mod artifact;
pub mod backup;
mod before;
mod blame;
pub mod brief;
mod checks;
pub mod claude;
pub mod docker;
pub mod git;
mod installing;
pub mod manifest;
pub mod planning;
pub mod products;
pub mod publish;
pub mod relay;
mod repeats;
pub mod rules;
pub mod run;
pub mod schedule;
pub mod sign_in;
mod sorting;
pub mod steps;
pub mod tick;
pub mod update;

use anyhow::Result;
use docker::Docker;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use store::Store;
use tokio::sync::{Notify, broadcast};

#[derive(Clone, Debug)]
pub struct Config {
    /// Names every container, network and volume.
    pub name: String,
    pub data: PathBuf,
    /// The person's products folder, as seen from inside the engine.
    pub products: PathBuf,
    pub step_image: String,
    pub template: PathBuf,
    /// Plays a script instead of Claude. For tests only.
    pub scripted: bool,
    pub port: u16,
    /// Whose Claude Code and sign-in to use. A test instance borrows the person's own.
    pub claude_of: String,
}

/// Tells open pages what to fetch again.
#[derive(Clone, Debug, Serialize)]
pub struct Note {
    pub topic: &'static str,
    pub product: Option<i64>,
    pub id: Option<i64>,
}

pub struct Engine {
    pub store: Store,
    pub config: Config,
    pub docker: Docker,
    pub notes: broadcast::Sender<Note>,
    pub sign_in: sign_in::SignIn,
    pub publisher: publish::Publisher,
    pub updates: update::Updates,
    pub(crate) wake: Notify,
    /// Attempts this process is looking after.
    pub(crate) live: Mutex<HashSet<i64>>,
    /// One turn a product, for what must not happen side by side.
    turns: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// Tickets this computer can carry at once.
    room: AtomicUsize,
}

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    pub fn new(store: Store, config: Config) -> Arc<Engine> {
        let docker = Docker { name: config.name.clone() };
        Arc::new(Engine {
            store,
            docker,
            notes: broadcast::channel(256).0,
            sign_in: sign_in::SignIn::default(),
            publisher: publish::Publisher::default(),
            updates: update::Updates::default(),
            wake: Notify::new(),
            live: Mutex::default(),
            turns: Mutex::default(),
            room: AtomicUsize::new(2),
            config,
        })
    }

    pub fn tell(&self, topic: &'static str, product: Option<i64>, id: Option<i64>) {
        // Nobody listening is fine.
        let _ = self.notes.send(Note { topic, product, id });
    }

    pub(crate) async fn turn(&self, product: i64) -> tokio::sync::OwnedMutexGuard<()> {
        let m = locked(&self.turns).entry(product).or_default().clone();
        m.lock_owned().await
    }

    pub fn room(&self) -> usize {
        self.room.load(Ordering::Relaxed)
    }

    /// Look again now instead of at the next beat.
    pub fn nudge(&self) {
        self.wake.notify_one();
    }

    pub fn volume(&self, what: &str) -> String {
        let owner = if matches!(what, "programs" | "claude") { &self.config.claude_of } else { &self.config.name };
        format!("{owner}-{what}")
    }

    pub fn repo(&self, slug: &str) -> PathBuf {
        self.config.data.join("repos").join(format!("{slug}.git"))
    }

    pub(crate) fn run_dir(&self, attempt: i64) -> PathBuf {
        self.config.data.join("runs").join(attempt.to_string())
    }

    pub fn log_path(&self, attempt: i64) -> PathBuf {
        self.config.data.join("logs").join(format!("{attempt}.log"))
    }

    pub(crate) fn tree_dir(&self, tree: &str) -> PathBuf {
        self.config.data.join("trees").join(tree)
    }

    /// Folders, volumes and the relay. Safe to repeat.
    pub async fn prepare(&self) -> Result<()> {
        git::prepare().await?;
        if let Some((cpus, memory)) = self.docker.size().await {
            self.room.store(room(cpus, memory), Ordering::Relaxed);
        }
        for d in ["repos", "work", "runs", "trees", "logs", "attachments", "backups", "secrets", "update"] {
            tokio::fs::create_dir_all(self.config.data.join(d)).await?;
        }
        let own: &[&str] = if self.config.claude_of == self.config.name { &["programs", "claude", "cache"] } else { &["cache"] };
        for v in own {
            self.docker.volume(&self.volume(v)).await?;
        }
        Ok(())
    }
}

/// A building ticket takes about 2 GB and two processors, and the rest of mandalia about 1.5 GB.
fn room(cpus: u64, memory: u64) -> usize {
    let by_memory = memory.saturating_sub(1_500_000_000) / 2_000_000_000;
    by_memory.min(cpus / 2).clamp(1, 8) as usize
}

#[cfg(test)]
mod tests {
    use super::room;

    #[test]
    fn a_small_computer_is_not_overloaded_and_a_large_one_is_used() {
        assert_eq!([room(4, 4_000_000_000), room(8, 8_000_000_000), room(24, 14_653_816_832), room(64, 128_000_000_000)], [1, 3, 6, 8]);
    }
}
