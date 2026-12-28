//! A product's versions: the numbers, which tickets go into which, and which one is finished next.
//! Times are microseconds; only their order counts.
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Number(pub u64, pub u64, pub u64);

impl Number {
    pub const FIRST: Number = Number(0, 1, 0);

    /// "0.2.0", also written "v0.2" or "0.2". Nothing for a name that is not a number.
    pub fn parse(name: &str) -> Option<Number> {
        let name = name.trim();
        let parts: Vec<&str> = name.strip_prefix('v').unwrap_or(name).split('.').collect();
        if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || p.len() > 9 || !p.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let n = |i: usize| parts.get(i).map_or(Some(0), |p| p.parse().ok());
        Some(Number(n(0)?, n(1)?, n(2)?))
    }
}

impl std::fmt::Display for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Version {
    pub id: i64,
    /// None for a name that is not a number. mandalia leaves those alone.
    pub number: Option<Number>,
    pub released_at: Option<i64>,
}

/// A ticket that is not an epic.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub id: i64,
    pub version: Option<i64>,
    /// In Done, however it was closed.
    pub closed: Option<i64>,
    /// Closed as finished, not dropped.
    pub done: bool,
    pub backlog: bool,
    /// Puts right something that was broken.
    pub repair: bool,
    /// Its work is on main.
    pub merged: bool,
    /// mandalia put it into its version, not the person.
    pub auto: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Version(i64),
    /// A version that has to be made first.
    New(Number),
}

/// The newest finished version: its number and when it was finished.
pub fn latest(versions: &[Version]) -> Option<(Number, i64)> {
    versions.iter().filter_map(|v| Some((v.number?, v.released_at?))).max()
}

/// The versions that can still be finished, lowest first: not finished, and after the newest one.
fn open(versions: &[Version]) -> Vec<(Number, i64)> {
    let after = latest(versions).map(|l| l.0);
    let mut all: Vec<(Number, i64)> = versions.iter().filter(|v| v.released_at.is_none()).filter_map(|v| Some((v.number?, v.id))).filter(|v| after.is_none_or(|a| v.0 > a)).collect();
    all.sort_unstable();
    all
}

/// Which tickets go into which version. Every ticket goes into one: a finished one into the version
/// that was finished next after it, any other into the lowest open one that new work can join and
/// that is not before the version of a ticket it waits for. `waits` pairs (ticket, waited for).
pub fn place(versions: &[Version], items: &[Item], waits: &[(i64, i64)], since: i64) -> Vec<(i64, To)> {
    let latest = latest(versions);
    let open = open(versions);
    // New work raises the middle number, so it joins no patch of the newest version.
    let patch = |n: Number| latest.is_some_and(|l| (n.0, n.1) == (l.0.0, l.0.1));
    let after = versions.iter().filter_map(|v| v.number).max().map_or(Number::FIRST, |n| Number(n.0, n.1 + 1, 0));
    let next = open.iter().find(|o| !patch(o.0)).map_or_else(|| To::New(after), |v| To::Version(v.1));
    let number = |to: To| match to {
        To::New(n) => Some(n),
        To::Version(id) => versions.iter().find(|v| v.id == id).and_then(|v| v.number),
    };
    let finished = |id: i64| versions.iter().any(|v| v.id == id && v.released_at.is_some());
    // Closed after the newest version, so no version holds it yet.
    let fresh = |i: &Item| i.done && i.merged && i.closed.is_some_and(|c| c >= since && latest.is_none_or(|l| c > l.1));
    let (mut moves, mut repairs, mut other) = (BTreeMap::new(), vec![], false);
    for i in items {
        match i.version {
            // A finished version takes no more tickets, also not one that was opened again.
            Some(v) if finished(v) => {
                if i.closed.is_none() {
                    moves.insert(i.id, next);
                }
            }
            Some(v) if open.iter().any(|o| o.1 == v) => {
                // A repair mandalia planned is planned anew once it is finished: it may stand alone.
                if i.repair && i.auto && latest.is_some() && fresh(i) && open.iter().any(|o| o.1 == v && !patch(o.0)) {
                    repairs.push(i.id);
                } else {
                    other |= !i.repair && fresh(i);
                }
            }
            // A version with a name of the person's own.
            Some(_) => {}
            None if i.repair && fresh(i) && latest.is_some() => repairs.push(i.id),
            None => {
                other |= !i.repair && fresh(i);
                let then = i.closed.and_then(|c| versions.iter().filter(|v| v.released_at.is_some_and(|r| r >= c)).min_by_key(|v| v.released_at));
                moves.insert(i.id, then.map_or(next, |v| To::Version(v.id)));
            }
        }
    }
    // Only repairs since the newest version: its last number goes up. With new work beside them,
    // they come with that.
    if let Some((l, _)) = latest.filter(|_| !repairs.is_empty()) {
        let to = if other { next } else { open.first().filter(|o| patch(o.0)).map_or(To::New(Number(l.0, l.1, l.2 + 1)), |o| To::Version(o.1)) };
        for id in repairs {
            if items.iter().find(|i| i.id == id).and_then(|i| i.version).map(To::Version) != Some(to) {
                moves.insert(id, to);
            }
        }
    }
    // Never earlier than what it waits for. Once more for each link of a chain.
    let by_id: HashMap<i64, &Item> = items.iter().map(|i| (i.id, i)).collect();
    for _ in 0..items.len() {
        let mut changed = false;
        for (from, on) in waits {
            let (Some(i), Some(dep)) = (by_id.get(from), by_id.get(on)) else { continue };
            if i.closed.is_some() || !(i.auto || i.version.is_none()) {
                continue;
            }
            let at = |x: &Item| moves.get(&x.id).copied().or(x.version.map(To::Version));
            let (Some(mine), Some(theirs)) = (at(i), at(dep)) else { continue };
            if number(theirs) > number(mine) && !matches!(theirs, To::Version(v) if finished(v)) {
                moves.insert(*from, theirs);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    moves.into_iter().collect()
}

/// The version whose tickets are all closed and that no lower one waits before. Whether the product
/// runs with the work is for the caller to see.
pub fn due(versions: &[Version], items: &[Item]) -> Option<i64> {
    for (_, id) in open(versions) {
        // What waits in the backlog where mandalia put it holds no version up: it moves on.
        let mut own = items.iter().filter(|i| i.version == Some(id) && !(i.backlog && i.closed.is_none() && i.auto)).peekable();
        if own.peek().is_none() {
            continue;
        }
        let mut done = false;
        for i in own {
            i.closed?;
            done |= i.done;
        }
        if done {
            return Some(id);
        }
    }
    None
}

/// "0.2.0", or "0.2.0 and 3 later changes" while work after it is in use.
pub fn label(version: &str, later: i64) -> String {
    match later {
        0 => version.to_owned(),
        1 => format!("{version} and 1 later change"),
        n => format!("{version} and {n} later changes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(id: i64, name: &str, released_at: Option<i64>) -> Version {
        Version { id, number: Number::parse(name), released_at }
    }
    fn open_in(id: i64, version: Option<i64>) -> Item {
        Item { id, version, closed: None, done: false, backlog: false, repair: false, merged: false, auto: true }
    }
    fn done_at(id: i64, version: Option<i64>, at: i64) -> Item {
        Item { closed: Some(at), done: true, merged: true, ..open_in(id, version) }
    }
    fn repair(i: Item) -> Item {
        Item { repair: true, ..i }
    }

    #[test]
    fn numbers_are_read_and_written() {
        assert_eq!(Number::parse(" v0.2 "), Some(Number(0, 2, 0)));
        assert_eq!(Number::parse("1.10.3").map(|n| n.to_string()), Some("1.10.3".into()));
        for bad in ["First version", "Every card", "1", "1.2.3.4", "1.x", "1..2", "-1.0", ""] {
            assert_eq!(Number::parse(bad), None, "{bad:?}");
        }
        assert!(Number(0, 10, 0) > Number(0, 9, 9));
        assert_eq!(label("0.2.0", 3), "0.2.0 and 3 later changes");
        assert_eq!(label("0.2.0", 1), "0.2.0 and 1 later change");
        assert_eq!(label("0.2.0", 0), "0.2.0");
    }

    fn placed(versions: &[Version], items: &[Item], since: i64) -> Vec<(i64, To)> {
        place(versions, items, &[], since)
    }

    #[test]
    fn every_ticket_goes_into_a_version_which_is_made_when_there_is_none() {
        assert_eq!(placed(&[], &[open_in(1, None)], 0), [(1, To::New(Number(0, 1, 0)))]);
        // Also one that is set aside.
        assert_eq!(placed(&[], &[Item { backlog: true, ..open_in(1, None) }], 5), [(1, To::New(Number(0, 1, 0)))]);
        let all = [v(1, "0.1.0", Some(20)), v(2, "0.3.0", None), v(3, "0.2.0", None), v(4, "Every card", None)];
        assert_eq!(placed(&all, &[open_in(1, None)], 0), [(1, To::Version(3))]);
        // A finished ticket went out with the version finished after it.
        assert_eq!(placed(&all, &[done_at(1, None, 2)], 5), [(1, To::Version(1))]);
        // A finished one takes no more: what is opened again in it moves on, and the middle number goes up.
        let out = [v(1, "0.1.0", Some(20))];
        assert_eq!(placed(&out, &[open_in(1, Some(1)), done_at(2, Some(1), 5)], 0), [(1, To::New(Number(0, 2, 0)))]);
        // The first number is the person's.
        assert_eq!(placed(&[v(1, "1.0.0", Some(20))], &[open_in(1, None)], 0), [(1, To::New(Number(1, 1, 0)))]);
    }

    #[test]
    fn a_ticket_is_never_in_an_earlier_version_than_one_it_waits_for() {
        let all = [v(1, "0.2.0", None), v(2, "0.3.0", None)];
        let items = [open_in(1, Some(2)), open_in(2, None), open_in(3, Some(1))];
        assert_eq!(place(&all, &items, &[(2, 1), (3, 2)], 0), [(2, To::Version(2)), (3, To::Version(2))]);
        // Where the person put it, it stays.
        let theirs = Item { auto: false, ..open_in(3, Some(1)) };
        assert_eq!(place(&all, &[items[0], theirs], &[(3, 1)], 0), []);
    }

    #[test]
    fn only_repairs_after_a_version_raise_its_last_number() {
        let out = [v(1, "0.2.0", Some(20))];
        let fix = repair(done_at(1, None, 30));
        assert_eq!(placed(&out, &[fix], 0), [(1, To::New(Number(0, 2, 1)))]);
        // Not before it is finished, and not what the version already holds.
        assert_eq!(placed(&out, &[repair(open_in(1, None)), repair(done_at(2, None, 15))], 0), [(1, To::New(Number(0, 3, 0))), (2, To::Version(1))]);
        // Planned with the next version while open, and finished alone it gets its own number.
        let next = [v(1, "0.2.0", Some(20)), v(2, "0.3.0", None)];
        assert_eq!(placed(&next, &[repair(done_at(1, Some(2), 30))], 0), [(1, To::New(Number(0, 2, 1)))]);
        // Beside new work it waits for that work's version.
        let planned = [v(1, "0.2.0", Some(20)), v(2, "0.3.0", None)];
        assert_eq!(placed(&planned, &[fix, done_at(2, Some(2), 25)], 0), [(1, To::Version(2))]);
        // Open work does not hold it back.
        assert_eq!(placed(&planned, &[fix, open_in(2, Some(2))], 0), [(1, To::New(Number(0, 2, 1)))]);
        assert_eq!(placed(&[v(1, "0.2.0", Some(20)), v(2, "0.2.1", None)], &[fix], 0), [(1, To::Version(2))]);
        // New work never joins a patch: its middle number goes up.
        assert_eq!(placed(&[v(1, "0.2.0", Some(20)), v(2, "0.2.1", None)], &[open_in(1, None)], 0), [(1, To::New(Number(0, 3, 0)))]);
        // Before the first version a repair is part of it.
        assert_eq!(placed(&[], &[repair(open_in(1, None))], 0), [(1, To::New(Number(0, 1, 0)))]);
    }

    #[test]
    fn a_version_is_finished_when_its_tickets_are_closed_and_no_lower_one_is_open() {
        let all = [v(1, "0.1.0", None), v(2, "0.2.0", None)];
        let dropped = Item { done: false, ..done_at(9, Some(1), 30) };
        assert_eq!(due(&all, &[done_at(1, Some(1), 30), done_at(2, Some(2), 30)]), Some(1));
        assert_eq!(due(&all, &[open_in(1, Some(1)), done_at(2, Some(2), 30)]), None);
        let aside = Item { backlog: true, ..open_in(1, Some(1)) };
        assert_eq!(due(&all, &[Item { auto: false, ..aside }, done_at(2, Some(2), 30)]), None);
        assert_eq!(due(&all, &[aside, done_at(2, Some(2), 30)]), Some(2));
        // Empty, or with nothing done, it holds nobody up.
        assert_eq!(due(&all, &[done_at(2, Some(2), 30)]), Some(2));
        assert_eq!(due(&all, &[dropped, done_at(2, Some(2), 30)]), Some(2));
        assert_eq!(due(&all, &[dropped]), None);
        assert_eq!(due(&[v(1, "0.1.0", Some(5)), v(2, "First version", None)], &[done_at(1, Some(2), 30)]), None);
    }
}
