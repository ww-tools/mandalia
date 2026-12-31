//! The fields every ticket has: which one lacks, what Claude may answer for those that take
//! judgement, and when a ticket is due. Times are seconds; only their order and length count.
use crate::Priority;
use crate::versions::Number;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use ts_rs::TS;

/// Type and priority are not here: a ticket cannot be without them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Description,
    FinishedWhen,
    Size,
    Milestone,
    Release,
    Area,
    Due,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Has {
    pub epic: bool,
    /// In Done: its due date is left as it is.
    pub closed: bool,
    pub description: bool,
    pub finished_when: bool,
    pub size: bool,
    pub milestone: bool,
    pub release: bool,
    pub area: bool,
    pub due: bool,
}

/// The one rule of what a ticket lacks. An epic has no size of its own: its tickets carry it.
pub fn missing(h: &Has) -> Vec<Field> {
    [
        (h.description, Field::Description),
        (h.finished_when, Field::FinishedWhen),
        (h.size || h.epic, Field::Size),
        (h.milestone, Field::Milestone),
        (h.release, Field::Release),
        (h.area, Field::Area),
        (h.due || h.closed, Field::Due),
    ]
    .into_iter()
    .filter_map(|(there, f)| (!there).then_some(f))
    .collect()
}

/// A milestone, release or area in an answer: the id of one there is, or the name of a new one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Pick {
    Id(i64),
    New(String),
}

/// What a product has to choose from.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub milestones: Vec<(i64, String)>,
    /// Only those that still take tickets.
    pub releases: Vec<(i64, String)>,
    /// The highest number that is finished.
    pub finished: Option<Number>,
    pub areas: Vec<(i64, String)>,
}

/// The longest name of a new milestone or area.
pub const NAME: usize = 60;
/// The longest line on what belongs to an area.
pub const LINE: usize = 160;

#[derive(Clone, Copy)]
pub enum Choose {
    Milestone,
    Release,
    Area,
}

impl Known {
    fn of(&self, what: Choose) -> (&'static str, &[(i64, String)]) {
        match what {
            Choose::Milestone => ("milestone", &self.milestones),
            Choose::Release => ("release", &self.releases),
            Choose::Area => ("area", &self.areas),
        }
    }

    /// Why this answer is refused, if it is.
    pub fn refusal(&self, what: Choose, pick: Option<&Pick>) -> Option<String> {
        let (word, all) = self.of(what);
        match pick {
            None => Some(format!("`{word}` is missing.")),
            Some(Pick::Id(id)) => (!all.iter().any(|x| x.0 == *id)).then(|| format!("there is no {word} with the id {id}.")),
            Some(Pick::New(name)) => match what {
                Choose::Release => match Number::parse(name) {
                    None => Some("a new release is a version number such as 0.2.0.".into()),
                    Some(n) => self.finished.filter(|f| n <= *f).map(|f| format!("release {n} is not after {f}, which is finished.")),
                },
                Choose::Milestone | Choose::Area => (name.trim().is_empty() || name.chars().count() > NAME).then(|| format!("the name of a new {word} has 1 to {NAME} characters.")),
            },
        }
    }

    /// The number a chosen release stands for.
    pub fn number(&self, pick: &Pick) -> Option<Number> {
        match pick {
            Pick::Id(id) => self.releases.iter().find(|r| r.0 == *id).and_then(|r| Number::parse(&r.1)),
            Pick::New(name) => Number::parse(name),
        }
    }

    /// For a brief: what there is, with ids, and how to answer.
    pub fn rules(&self, milestones_too: bool) -> String {
        let list = |all: &[(i64, String)]| {
            if all.is_empty() { "none yet".to_owned() } else { all.iter().map(|(id, n)| format!("{id} = {}", n.split_whitespace().collect::<Vec<_>>().join(" "))).collect::<Vec<_>>().join("; ") }
        };
        let which = if milestones_too { "`milestone`, `release` and `area`" } else { "`release` and `area`" };
        let mut o = format!(
            "- Each of {which} is the id (a number) of one below. Prefer one that is there. Only when none fits, give a new name as a string (at most {NAME} characters); a new release is a version number such as \"0.2.0\", never a name.\n"
        );
        if milestones_too {
            o.push_str(&format!("- Milestones: {}\n", list(&self.milestones)));
        }
        let finished = self.finished.map_or_else(String::new, |n| format!(" (a new one comes after {n}, which is finished)"));
        o.push_str(&format!("- Releases still open: {}{finished}\n- Areas: {}\n", list(&self.releases), list(&self.areas)));
        o
    }
}

/// An open ticket that is not an epic, for working out due dates.
#[derive(Clone, Debug)]
pub struct Plan {
    pub id: i64,
    pub priority: Priority,
    pub rank: f64,
    pub size: Option<i32>,
    /// Claude is at it.
    pub under_way: bool,
    pub set_aside: bool,
    /// A date the person set, as a day number. It is kept.
    pub fixed: Option<i64>,
    /// The date of its milestone.
    pub not_after: Option<i64>,
    pub waits_for: Vec<i64>,
}

pub const DAY: i64 = 86_400;
/// The size taken for a ticket that has none yet.
const UNSIZED: i32 = 3;
/// Seconds a point takes while nothing of the product has been finished.
const FIRST_PACE: i64 = 4 * 3600;

/// Seconds a point took lately: the middle of (seconds from start to finish, size).
pub fn pace(finished: &[(i64, i32)]) -> i64 {
    let mut each: Vec<i64> = finished.iter().filter(|f| f.0 > 0).map(|&(took, size)| took / i64::from(size.max(1))).collect();
    each.sort_unstable();
    each.get(each.len() / 2).map_or(FIRST_PACE, |p| (*p).max(60))
}

/// A date mandalia worked out that has passed is worked out again at once, unless its milestone's
/// date has passed too: then the ticket really is late.
pub fn passed(due: i64, today: i64, not_after: Option<i64>) -> bool {
    due < today && not_after.is_none_or(|m| m >= today)
}

/// The day each ticket is due, from the order in which they will be built: what waits comes after
/// what it waits for, then priority, how many it unblocks and rank, as `tickets::ready` chooses.
/// What is set aside comes after all the rest. `earliest` holds the days of tickets that are
/// finished or otherwise not in `open` but waited for.
pub fn due(open: &[Plan], earliest: &HashMap<i64, i64>, now: i64, pace: i64, places: usize) -> HashMap<i64, i64> {
    let ids: HashSet<i64> = open.iter().map(|t| t.id).collect();
    let unblocks = |id: i64| open.iter().filter(|t| t.waits_for.contains(&id)).count();
    let mut order: Vec<&Plan> = open.iter().collect();
    order.sort_by(|a, b| b.under_way.cmp(&a.under_way).then(a.priority.cmp(&b.priority)).then(unblocks(b.id).cmp(&unblocks(a.id))).then(a.rank.total_cmp(&b.rank)).then(a.id.cmp(&b.id)));
    // What waits for something set aside cannot be built before it, so it counts as set aside too.
    let mut aside: HashSet<i64> = open.iter().filter(|t| t.set_aside).map(|t| t.id).collect();
    while let Some(t) = open.iter().find(|t| !aside.contains(&t.id) && t.waits_for.iter().any(|d| aside.contains(d))) {
        aside.insert(t.id);
    }
    let mut free = vec![now; places.max(1)];
    let mut ends: HashMap<i64, i64> = HashMap::new();
    let mut days: HashMap<i64, i64> = HashMap::new();
    for last in [false, true] {
        let after = if last { ends.values().copied().max().unwrap_or(now) } else { now };
        let mut left: Vec<&Plan> = order.iter().copied().filter(|t| aside.contains(&t.id) == last).collect();
        while !left.is_empty() {
            // Links never form a loop; the first is taken if they somehow do.
            let at = left.iter().position(|t| t.waits_for.iter().all(|d| !ids.contains(d) || days.contains_key(d))).unwrap_or(0);
            let t = left.remove(at);
            let place = free.iter().enumerate().min_by_key(|(_, f)| **f).map_or(0, |(i, _)| i);
            let start = t.waits_for.iter().filter_map(|d| ends.get(d).copied()).chain([free[place], after]).max().unwrap_or(now);
            let end = start + pace * i64::from(t.size.unwrap_or(UNSIZED));
            free[place] = end;
            ends.insert(t.id, end);
            let waited = t.waits_for.iter().filter_map(|d| days.get(d).or_else(|| earliest.get(d)).copied()).max();
            let day = t.fixed.unwrap_or_else(|| {
                let day = end.div_euclid(DAY);
                let day = t.not_after.map_or(day, |m| day.min(m));
                waited.map_or(day, |w| day.max(w))
            });
            days.insert(t.id, day);
        }
    }
    days
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(id: i64) -> Plan {
        Plan { id, priority: Priority::Medium, rank: id as f64, size: Some(1), under_way: false, set_aside: false, fixed: None, not_after: None, waits_for: vec![] }
    }

    #[test]
    fn an_empty_ticket_lacks_every_field_and_an_epic_no_size() {
        use Field::{Area, Description, Due, FinishedWhen, Milestone, Release, Size};
        assert_eq!(missing(&Has::default()), [Description, FinishedWhen, Size, Milestone, Release, Area, Due]);
        assert!(!missing(&Has { epic: true, ..Has::default() }).contains(&Size));
        assert!(!missing(&Has { closed: true, ..Has::default() }).contains(&Due));
    }

    #[test]
    fn an_answer_names_what_there_is_or_something_new() {
        let known = Known { areas: vec![(3, "Board".into())], finished: Number::parse("0.2.0"), ..Known::default() };
        let why = |what, p: Option<Pick>| known.refusal(what, p.as_ref());
        assert_eq!(why(Choose::Area, Some(Pick::Id(3))), None);
        assert_eq!(why(Choose::Area, Some(Pick::New("Settings".into()))), None);
        assert_eq!(why(Choose::Release, Some(Pick::New("0.3.0".into()))), None);
        for (what, bad) in [
            (Choose::Area, None),
            (Choose::Area, Some(Pick::Id(4))),
            (Choose::Area, Some(Pick::New(" ".into()))),
            (Choose::Release, Some(Pick::New("Summer".into()))),
            (Choose::Release, Some(Pick::New("0.2.0".into()))),
        ] {
            assert!(why(what, bad).is_some());
        }
    }

    #[test]
    fn dates_follow_the_order_of_building() {
        // One place, a day a point.
        let urgent = Plan { priority: Priority::High, ..plan(2) };
        let aside = Plan { set_aside: true, priority: Priority::Highest, ..plan(3) };
        let got = due(&[plan(1), urgent.clone(), aside], &HashMap::new(), 0, DAY, 1);
        assert_eq!([got[&2], got[&1], got[&3]], [1, 2, 3]);
        // Two places work side by side; one that waits comes after.
        let waits = Plan { waits_for: vec![1], priority: Priority::Highest, ..plan(4) };
        let got = due(&[plan(1), urgent, waits], &HashMap::new(), 0, DAY, 2);
        assert_eq!([got[&1], got[&2], got[&4]], [1, 1, 2]);
        // What waits for something set aside comes after it, and after the rest.
        let waits = Plan { waits_for: vec![1], ..plan(2) };
        let got = due(&[Plan { set_aside: true, ..plan(1) }, waits, plan(3)], &HashMap::new(), 0, DAY, 1);
        assert_eq!([got[&3], got[&1], got[&2]], [1, 2, 3]);
    }

    #[test]
    fn a_date_is_never_before_what_it_waits_for_nor_after_its_milestone() {
        let first = Plan { fixed: Some(9), ..plan(1) };
        let second = Plan { waits_for: vec![1], not_after: Some(5), ..plan(2) };
        let third = Plan { not_after: Some(0), size: Some(8), ..plan(3) };
        let got = due(&[first, second, third], &HashMap::new(), 0, DAY, 1);
        assert_eq!([got[&1], got[&2], got[&3]], [9, 9, 0]);
    }

    #[test]
    fn a_date_of_its_own_that_passed_is_worked_out_again() {
        assert!(passed(4, 5, None));
        assert!(passed(4, 5, Some(5)));
        assert!(!passed(5, 5, None));
        assert!(!passed(4, 5, Some(4)));
    }

    #[test]
    fn the_pace_is_the_middle_of_what_was_finished() {
        assert_eq!(pace(&[]), FIRST_PACE);
        assert_eq!(pace(&[(600, 1), (7200, 2), (999_999, 1)]), 3600);
    }
}
