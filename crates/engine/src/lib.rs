//! The engine: one loop that decides, and the steps it starts.
mod artifact;
pub mod backup;
mod before;
mod blame;
pub mod brief;
mod checks;
pub mod claude;
pub mod docker;
mod fields;
pub mod git;
pub mod github;
mod installing;
mod libraries;
pub mod manifest;
mod pictures;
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
mod sources;
pub mod steps;
pub mod tick;
pub mod update;
mod uses;
mod versions;

pub use uses::{Closed, Way};

use anyhow::Result;
use docker::Docker;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use store::Store;
use tokio::sync::{Notify, broadcast, watch};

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
    pub github: github::GitHub,
    pub updates: update::Updates,
    pub(crate) wake: Notify,
    /// The table the relay was last given; none when that is not known. Held while one is sent, so
    /// that an older one never arrives after a newer one.
    pub(crate) relay_has: tokio::sync::Mutex<Option<relay::Table>>,
    /// Attempts this process is looking after.
    pub(crate) live: Mutex<HashSet<i64>>,
    /// One turn a product, for what must not happen side by side.
    turns: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// Tickets this computer can carry at once.
    room: AtomicUsize,
    /// Processors that no running app holds above the ordinary.
    spare_cpus: AtomicUsize,
    /// Whether `room` was last counted with something held by apps.
    pub(crate) held_room: AtomicBool,
    /// One app is given its share at a time, so that two do not both take what is left.
    pub(crate) starting: tokio::sync::Mutex<()>,
    /// Held while a file of a ticket is written or removed, so that removing one never takes
    /// what another is just adding.
    pub files: tokio::sync::Mutex<()>,
    containers: uses::Known,
    /// Ports on which used products are reached.
    ways: watch::Sender<BTreeSet<u16>>,
    /// Held while a product that uses others lands, so that two cannot close a circle together.
    pub(crate) landing: tokio::sync::Mutex<()>,
    /// Update tickets for libraries are looked after one at a time, so that none is filed twice.
    pub(crate) updating: tokio::sync::Mutex<()>,
    /// One look for leftovers at a time.
    pub(crate) looking: tokio::sync::Mutex<()>,
}

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    pub fn new(store: Store, config: Config) -> Arc<Engine> {
        let docker = Docker { name: config.name.clone(), program: vec!["docker".into()] };
        Arc::new(Engine {
            store,
            docker,
            notes: broadcast::channel(256).0,
            sign_in: sign_in::SignIn::default(),
            publisher: publish::Publisher::default(),
            github: github::GitHub::default(),
            updates: update::Updates::default(),
            wake: Notify::new(),
            relay_has: tokio::sync::Mutex::default(),
            live: Mutex::default(),
            turns: Mutex::default(),
            room: AtomicUsize::new(2),
            spare_cpus: AtomicUsize::new(0),
            held_room: AtomicBool::new(false),
            starting: tokio::sync::Mutex::default(),
            files: tokio::sync::Mutex::default(),
            containers: uses::Known::default(),
            ways: watch::Sender::default(),
            landing: tokio::sync::Mutex::default(),
            updating: tokio::sync::Mutex::default(),
            looking: tokio::sync::Mutex::default(),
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

    pub(crate) fn spare_cpus(&self) -> usize {
        self.spare_cpus.load(Ordering::Relaxed)
    }

    /// Room for this many tickets, plans and sorting steps at once, with so many products.
    pub fn places(&self, s: &store::Settings, products: usize) -> usize {
        domain::tickets::places(s.tickets_at_once.max(0) as usize, self.room(), products)
    }

    /// `held` is the processors and gigabytes that running apps were given above the ordinary.
    pub(crate) async fn count_room(&self, held: (u64, u64)) {
        if let Some((cpus, memory)) = self.docker.size().await {
            let spare = cpus.saturating_sub(held.0);
            self.spare_cpus.store(usize::try_from(spare).unwrap_or(usize::MAX), Ordering::Relaxed);
            let now = room(spare, memory.saturating_sub(held.1 << 30));
            // Open pages say when this is too little for every product.
            if self.room.swap(now, Ordering::Relaxed) != now {
                self.tell("state", None, None);
            }
        }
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
        self.count_room((0, 0)).await;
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

/// The processors and gigabytes for an app that asks: what it asks for, cut so that 2 processors and
/// 4 GB stay for mandalia and the person beside what other apps hold. Never less than the ordinary
/// 1 and 1, which is also what one that asks for nothing gets.
fn share(asked: (Option<u32>, Option<u32>), size: Option<(u64, u64)>, held: (u64, u64)) -> (u32, u32) {
    let (cpus, memory) = size.unwrap_or_default();
    let cut = |asked: Option<u32>, has: u64, kept: u64, held: u64| {
        let left = u32::try_from(has.saturating_sub(kept + held)).unwrap_or(u32::MAX);
        asked.unwrap_or(1).min(left).max(1)
    };
    (cut(asked.0, cpus, 2, held.0), cut(asked.1, memory >> 30, 4, held.1))
}

#[cfg(test)]
mod tests {
    use super::{room, share};

    #[test]
    fn an_app_gets_no_more_than_the_computer_can_give() {
        let size = Some((16, 32 << 30));
        assert_eq!(share((None, None), size, (0, 0)), (1, 1));
        assert_eq!(share((Some(4), Some(8)), size, (0, 0)), (4, 8));
        assert_eq!(share((Some(64), Some(500)), size, (0, 0)), (14, 28));
        // What another app holds is not given twice.
        assert_eq!(share((Some(64), Some(500)), size, (8, 20)), (6, 8));
        assert_eq!(share((Some(8), Some(8)), size, (14, 28)), (1, 1));
        // Docker reports a little less than the computer has; a small computer keeps the ordinary.
        assert_eq!(share((Some(8), Some(16)), Some((2, 3_900_000_000)), (0, 0)), (1, 1));
        assert_eq!(share((Some(8), Some(16)), None, (0, 0)), (1, 1));
    }

    #[test]
    fn what_running_apps_hold_leaves_less_room_for_tickets() {
        assert_eq!([room(16, 32 << 30), room(16 - 14, (32 << 30) - (28 << 30)), room(16 - 8, (32 << 30) - (16 << 30))], [8, 1, 4]);
    }

    #[test]
    fn a_small_computer_is_not_overloaded_and_a_large_one_is_used() {
        assert_eq!([room(4, 4_000_000_000), room(8, 8_000_000_000), room(24, 14_653_816_832), room(64, 128_000_000_000)], [1, 3, 6, 8]);
    }
}
