//! How many tickets this computer can carry beside the apps that run on it.
use crate::docker::{Seen, Use};
use crate::{Engine, locked};
use anyhow::Result;
use domain::StepKind;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const GIB: u64 = 1 << 30;
/// Measuring takes a couple of seconds, so it is not done at every look.
const EVERY: Duration = Duration::from_secs(30);
/// An app counts with the most it used in this time, so that the number does not go up and down
/// with every rest it takes.
const KEPT: Duration = Duration::from_secs(5 * 60);

/// A running container that was given more than the ordinary.
pub(crate) struct Holder {
    pub name: String,
    /// Processors and gigabytes it was given.
    pub given: (u64, u64),
    /// None when it could not be measured: it then counts with all it was given.
    pub used: Option<Use>,
}

pub(crate) struct Count {
    pub room: usize,
    /// The room there would be with no app taking any.
    pub full: usize,
    pub spare_cpus: u64,
    /// So little memory is free that no new ticket is begun.
    pub tight: bool,
    /// The containers that take room, or that memory is being kept free for.
    pub takers: Vec<String>,
}

/// `size` is the processors and bytes of memory there are, `others` the bytes that everything but
/// the holders uses, None when not measured. An app takes only what it uses, and nothing while it
/// stays within the ordinary 1 processor and 1 GB. A quarter of the memory (at most 4 GB) is the
/// reserve for one that starts to calculate. It is kept also while an app given more than 1 GB is
/// idle: with less than that free, memory is tight, and stays so until a quarter more is free.
pub(crate) fn count(size: (u64, u64), holders: &[Holder], others: Option<u64>, was_tight: bool) -> Count {
    let (cpus, memory) = size;
    let used = holders.iter().fold(others, |all, h| all.zip(h.used).map(|(all, u)| all + u.memory));
    let line = (memory / 4).min(4 * GIB);
    let line = if was_tight { line + line / 4 } else { line };
    let low = used.is_some_and(|u| memory.saturating_sub(u) < line);
    let (mut taken_cpus, mut taken, mut takers, mut tight) = (0, 0, vec![], false);
    for h in holders {
        let (c, m) = match h.used {
            None => (h.given.0, h.given.1 * GIB),
            Some(u) => (if u.cpus > 1.0 { (u.cpus.ceil() as u64).min(h.given.0) } else { 0 }, if u.memory > GIB { u.memory.min(h.given.1 * GIB) } else { 0 }),
        };
        let takes = (c, m) != (0, 0);
        let kept_for = low && (h.given.1 > 1 || takes);
        tight |= kept_for;
        if takes || kept_for {
            takers.push(h.name.clone());
        }
        (taken_cpus, taken) = (taken_cpus + c, taken + m);
    }
    let spare_cpus = cpus.saturating_sub(taken_cpus);
    Count { room: room(spare_cpus, memory.saturating_sub(taken)), full: room(cpus, memory), spare_cpus, tight, takers }
}

/// Whether a step that belongs to no ticket takes one of the places.
pub(crate) fn holds_a_place(a: &store::Attempt) -> bool {
    a.plan_id.is_some() || matches!(a.kind, StepKind::Sort | StepKind::Hunt)
}

/// A building ticket takes about 2 GB and two processors, and the rest of mandalia about 1.5 GB.
fn room(cpus: u64, memory: u64) -> usize {
    let by_memory = memory.saturating_sub(1_500_000_000) / 2_000_000_000;
    by_memory.min(cpus / 2).clamp(1, 8) as usize
}

/// What was measured and what came of it.
#[derive(Default)]
pub(crate) struct Gauge {
    at: Option<Instant>,
    samples: HashMap<String, VecDeque<(Instant, Use)>>,
    others: Option<u64>,
    tight: bool,
    takers: Vec<String>,
    full: usize,
}

impl Gauge {
    fn due(&self, holders: &[Seen], now: Instant) -> bool {
        self.at.is_none_or(|at| now - at >= EVERY) || holders.iter().any(|h| !self.samples.contains_key(&h.name))
    }

    /// Takes in one measurement of every container, or forgets all when there is none.
    fn note(&mut self, all: Option<Vec<(String, Use)>>, holders: &[Seen], now: Instant) {
        self.at = Some(now);
        let Some(all) = all else {
            self.samples.clear();
            self.others = None;
            return;
        };
        let holds = |name: &str| holders.iter().any(|h| h.name == name);
        self.others = Some(all.iter().filter(|(n, _)| !holds(n)).map(|(_, u)| u.memory).sum());
        for (name, u) in all.into_iter().filter(|(n, _)| holds(n)) {
            self.samples.entry(name).or_default().push_back((now, u));
        }
        for s in self.samples.values_mut() {
            s.retain(|(at, _)| now - *at < KEPT);
        }
        self.samples.retain(|_, s| !s.is_empty());
    }

    fn holder(&self, h: &Seen) -> Holder {
        let peak = self.samples.get(&h.name).and_then(|s| s.iter().map(|(_, u)| *u).reduce(|a, b| Use { cpus: a.cpus.max(b.cpus), memory: a.memory.max(b.memory) }));
        Holder { name: h.name.clone(), given: h.holds, used: peak }
    }
}

impl Engine {
    /// Counts again how many tickets there is room for, with what apps and used products use.
    pub(crate) async fn recount(&self) -> Result<()> {
        let mut holders = vec![];
        for kind in ["app", "beside"] {
            holders.extend(self.docker.list(kind).await?.into_iter().filter(|c| c.running && c.holds != (0, 0)));
        }
        // Asking Docker anything more is only needed while something holds more, and once after.
        let held = !holders.is_empty();
        if self.held_room.swap(held, Ordering::Relaxed) || held {
            self.count_room(&holders).await;
        }
        Ok(())
    }

    pub(crate) async fn count_room(&self, holders: &[Seen]) {
        let Some(size) = self.docker.size().await else { return };
        let now = Instant::now();
        if !holders.is_empty() && locked(&self.gauge).due(holders, now) {
            let all = self.docker.stats().await;
            locked(&self.gauge).note(all, holders, now);
        }
        let changed = {
            let mut g = locked(&self.gauge);
            let held: Vec<Holder> = holders.iter().map(|h| g.holder(h)).collect();
            let c = count(size, &held, g.others, g.tight);
            self.spare_cpus.store(usize::try_from(c.spare_cpus).unwrap_or(usize::MAX), Ordering::Relaxed);
            let room = self.room.swap(c.room, Ordering::Relaxed) != c.room;
            let changed = room || g.tight != c.tight || g.takers != c.takers;
            (g.tight, g.takers, g.full) = (c.tight, c.takers, c.full);
            changed
        };
        // Open pages say when apps take room, or there is too little for every product.
        if changed {
            self.tell("state", None, None);
        }
    }

    /// Whether so little memory is free that no new ticket is begun. The person's own number wins.
    pub(crate) fn memory_tight(&self, s: &store::Settings) -> bool {
        s.tickets_at_once == 0 && locked(&self.gauge).tight
    }

    /// The names of the products whose apps are the reason that a ticket which is ready is not
    /// being built. Empty when apps are not the reason.
    pub async fn apps_in_the_way(&self, s: &store::Settings) -> Result<Vec<String>> {
        let (tight, takers, full) = {
            let g = locked(&self.gauge);
            (g.tight, g.takers.clone(), g.full)
        };
        if takers.is_empty() || s.tickets_at_once != 0 || s.paused || !self.sign_in.status().signed_in || self.held_until().await?.is_some() {
            return Ok(vec![]);
        }
        let (all, edges) = self.store.board().await?;
        let running = self.store.running().await?;
        let gate = self.gate(s).await?;
        let taken = all.values().filter(|t| t.under_way() && gate.open(t.id)).count() + running.iter().filter(|a| holds_a_place(a)).count();
        let waits = domain::tickets::ready(&all, &edges).iter().any(|t| gate.open(t.id)) && taken < full && (tight || taken >= self.room());
        if !waits {
            return Ok(vec![]);
        }
        let products = self.store.products().await?;
        let theirs = |c: &&store::ProductCard| {
            let app = self.app_name(&c.product);
            let beside = (format!("{}-beside-", self.config.name), format!("-{}", c.product.id));
            takers.iter().any(|t| *t == app || (t.starts_with(&beside.0) && t.ends_with(&beside.1)))
        };
        Ok(products.iter().filter(theirs).map(|c| c.product.name.clone()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Docker said on the computer this was found on.
    const SIZE: (u64, u64) = (24, 14_653_816_832);

    fn app(used: Option<(f64, u64)>) -> Holder {
        Holder { name: "m-app-nashor".into(), given: (16, 9), used: used.map(|(cpus, memory)| Use { cpus, memory }) }
    }

    fn of(used: Option<(f64, u64)>) -> Count {
        count(SIZE, &[app(used)], Some(GIB), false)
    }

    #[test]
    fn an_idle_apps_share_leaves_as_much_room_as_no_app() {
        let c = of(Some((0.0, 33 << 20)));
        assert_eq!((c.room, c.full, c.spare_cpus, c.tight, c.takers.len()), (6, 6, 24, false, 0));
    }

    #[test]
    fn an_app_that_uses_its_share_leaves_less_room() {
        let c = of(Some((15.2, 9 * GIB)));
        assert_eq!((c.room, c.spare_cpus, c.tight, c.takers), (1, 8, false, vec!["m-app-nashor".to_owned()]));
        assert_eq!(of(Some((0.0, 4 * GIB))).room, 4);
        // Never more than it was given.
        assert_eq!(of(Some((99.0, 99 * GIB))).spare_cpus, 8);
    }

    #[test]
    fn an_app_that_cannot_be_measured_counts_with_all_it_was_given() {
        let c = count(SIZE, &[app(None)], None, false);
        assert_eq!((c.room, c.spare_cpus, c.tight), (1, 8, false));
    }

    #[test]
    fn memory_is_tight_until_clearly_more_is_free() {
        let with = |others: u64, was| count(SIZE, &[app(Some((1.0, 3 * GIB)))], Some(others), was).tight;
        // About 13.6 GB there, 3.4 the line and 4.3 where it ends.
        assert_eq!([with(6 * GIB, false), with(8 * GIB, false), with(7 * GIB, false), with(7 * GIB, true), with(6 * GIB, true)], [false, true, false, true, false]);
    }

    #[test]
    fn a_reserve_is_kept_for_an_idle_app_with_a_large_share() {
        // Tickets at 2 GB each beside the rest of mandalia, on the computer this was found on.
        let with = |tickets: u64| count(SIZE, &[app(Some((0.0, 33 << 20)))], Some(1_500_000_000 + tickets * 2_000_000_000), false);
        assert_eq!([1, 4, 5, 6].map(|n| with(n).tight), [false, false, true, true]);
        assert_eq!((with(5).room, with(5).takers), (6, vec!["m-app-nashor".to_owned()]));
        assert!(with(1).takers.is_empty());
        // One that was given no more memory than the ordinary needs none while idle.
        let small = Holder { given: (8, 1), ..app(Some((0.0, 33 << 20))) };
        assert!(!count(SIZE, &[small], Some(13 * GIB), false).tight);
        // With no app given more, it is as it always was.
        assert!(!count(SIZE, &[], Some(13 * GIB), false).tight);
    }

    #[test]
    fn an_app_counts_with_the_most_it_used_lately() {
        let seen = [Seen { name: "m-app-nashor".into(), running: true, holds: (16, 9), keyed: false }];
        let at = |memory| Some(vec![("m-app-nashor".to_owned(), Use { cpus: 0.0, memory }), ("m-engine".to_owned(), Use { cpus: 0.0, memory: GIB })]);
        let (mut g, start) = (Gauge::default(), Instant::now());
        assert!(g.due(&seen, start));
        g.note(at(8 * GIB), &seen, start);
        assert!(!g.due(&seen, start + Duration::from_secs(10)) && g.due(&seen, start + EVERY));
        g.note(at(GIB), &seen, start + EVERY);
        assert_eq!((g.holder(&seen[0]).used.map(|u| u.memory), g.others), (Some(8 * GIB), Some(GIB)));
        g.note(at(GIB), &seen, start + KEPT);
        assert_eq!(g.holder(&seen[0]).used.map(|u| u.memory), Some(GIB));
        g.note(None, &seen, start + KEPT + EVERY);
        assert!(g.holder(&seen[0]).used.is_none() && g.others.is_none());
    }

    #[test]
    fn a_small_computer_is_not_overloaded_and_a_large_one_is_used() {
        assert_eq!([room(4, 4_000_000_000), room(8, 8_000_000_000), room(24, 14_653_816_832), room(64, 128_000_000_000)], [1, 3, 6, 8]);
    }
}
