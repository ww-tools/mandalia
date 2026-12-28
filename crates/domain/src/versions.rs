//! A product's versions: the numbers, which tickets go into which, and which one is finished next.
//! Times are microseconds; only their order counts.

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
    pub created: i64,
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

/// Which tickets go into which version. `since` is when mandalia began to keep versions for this
/// product: what was closed before belongs to no version unless the person had planned it.
pub fn place(versions: &[Version], items: &[Item], since: i64) -> Vec<(i64, To)> {
    let latest = latest(versions);
    let open = open(versions);
    // New work raises the middle number, so it joins no patch of the newest version.
    let patch = |n: Number| latest.is_some_and(|l| (n.0, n.1) == (l.0.0, l.0.1));
    let next = open.iter().find(|o| !patch(o.0)).map_or_else(|| To::New(versions.iter().filter_map(|v| v.number).max().map_or(Number::FIRST, |n| Number(n.0, n.1 + 1, 0))), |v| To::Version(v.1));
    let finished = |id: i64| versions.iter().any(|v| v.id == id && v.released_at.is_some());
    // Closed after the newest version, so no version holds it yet.
    let fresh = |i: &Item| i.done && i.merged && i.closed.is_some_and(|c| c >= since && latest.is_none_or(|l| c > l.1));
    let (mut moves, mut repairs, mut other) = (vec![], vec![], false);
    for i in items {
        match i.version {
            // A finished version takes no more tickets, also not one that was opened again.
            Some(v) if finished(v) => {
                if i.closed.is_none() && !i.backlog {
                    moves.push((i.id, next));
                }
            }
            Some(v) => other |= !i.repair && fresh(i) && open.iter().any(|o| o.1 == v),
            None if i.repair && latest.is_some() => {
                if fresh(i) {
                    repairs.push(i.id);
                }
            }
            None => {
                if (i.closed.is_none() && !i.backlog && i.created >= since) || fresh(i) {
                    other |= fresh(i);
                    moves.push((i.id, next));
                }
            }
        }
    }
    // Only repairs since the newest version: its last number goes up. With new work beside them,
    // they come with that.
    if let Some((l, _)) = latest.filter(|_| !repairs.is_empty()) {
        let to = if other { next } else { open.first().filter(|o| patch(o.0)).map_or(To::New(Number(l.0, l.1, l.2 + 1)), |o| To::Version(o.1)) };
        moves.extend(repairs.into_iter().map(|id| (id, to)));
    }
    moves
}

/// The version whose tickets are all closed and that no lower one waits before. Whether the product
/// runs with the work is for the caller to see.
pub fn due(versions: &[Version], items: &[Item]) -> Option<i64> {
    for (_, id) in open(versions) {
        let mut own = items.iter().filter(|i| i.version == Some(id)).peekable();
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
        Item { id, version, closed: None, done: false, backlog: false, repair: false, merged: false, created: 10 }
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

    #[test]
    fn new_work_goes_into_the_next_open_version_which_is_made_when_there_is_none() {
        assert_eq!(place(&[], &[open_in(1, None)], 0), [(1, To::New(Number(0, 1, 0)))]);
        // Set aside or not yet planned, or from before mandalia kept versions.
        let waiting = Item { backlog: true, ..open_in(1, None) };
        let old = Item { created: 1, ..open_in(2, None) };
        assert_eq!(place(&[], &[waiting, old, done_at(3, None, 2)], 5), []);
        let all = [v(1, "0.1.0", Some(20)), v(2, "0.3.0", None), v(3, "0.2.0", None), v(4, "Every card", None)];
        assert_eq!(place(&all, &[open_in(1, None)], 0), [(1, To::Version(3))]);
        // A finished one takes no more: what is opened again in it moves on, and the middle number goes up.
        let out = [v(1, "0.1.0", Some(20))];
        assert_eq!(place(&out, &[open_in(1, Some(1)), done_at(2, Some(1), 5)], 0), [(1, To::New(Number(0, 2, 0)))]);
        // The first number is the person's.
        assert_eq!(place(&[v(1, "1.0.0", Some(20))], &[open_in(1, None)], 0), [(1, To::New(Number(1, 1, 0)))]);
    }

    #[test]
    fn only_repairs_after_a_version_raise_its_last_number() {
        let out = [v(1, "0.2.0", Some(20))];
        let fix = repair(done_at(1, None, 30));
        assert_eq!(place(&out, &[fix], 0), [(1, To::New(Number(0, 2, 1)))]);
        // Not before it is finished, and not what the version already holds.
        assert_eq!(place(&out, &[repair(open_in(1, None)), repair(done_at(2, None, 15))], 0), []);
        // Beside new work it waits for that work's version.
        let planned = [v(1, "0.2.0", Some(20)), v(2, "0.3.0", None)];
        assert_eq!(place(&planned, &[fix, done_at(2, Some(2), 25)], 0), [(1, To::Version(2))]);
        // Open work does not hold it back.
        assert_eq!(place(&planned, &[fix, open_in(2, Some(2))], 0), [(1, To::New(Number(0, 2, 1)))]);
        assert_eq!(place(&[v(1, "0.2.0", Some(20)), v(2, "0.2.1", None)], &[fix], 0), [(1, To::Version(2))]);
        // New work never joins a patch: its middle number goes up.
        assert_eq!(place(&[v(1, "0.2.0", Some(20)), v(2, "0.2.1", None)], &[open_in(1, None)], 0), [(1, To::New(Number(0, 3, 0)))]);
        // Before the first version a repair is part of it.
        assert_eq!(place(&[], &[repair(open_in(1, None))], 0), [(1, To::New(Number(0, 1, 0)))]);
    }

    #[test]
    fn a_version_is_finished_when_its_tickets_are_closed_and_no_lower_one_is_open() {
        let all = [v(1, "0.1.0", None), v(2, "0.2.0", None)];
        let dropped = Item { done: false, ..done_at(9, Some(1), 30) };
        assert_eq!(due(&all, &[done_at(1, Some(1), 30), done_at(2, Some(2), 30)]), Some(1));
        assert_eq!(due(&all, &[open_in(1, Some(1)), done_at(2, Some(2), 30)]), None);
        assert_eq!(due(&all, &[Item { backlog: true, ..open_in(1, Some(1)) }, done_at(2, Some(2), 30)]), None);
        // Empty, or with nothing done, it holds nobody up.
        assert_eq!(due(&all, &[done_at(2, Some(2), 30)]), Some(2));
        assert_eq!(due(&all, &[dropped, done_at(2, Some(2), 30)]), Some(2));
        assert_eq!(due(&all, &[dropped]), None);
        assert_eq!(due(&[v(1, "0.1.0", Some(5)), v(2, "First version", None)], &[done_at(1, Some(2), 30)]), None);
    }
}
