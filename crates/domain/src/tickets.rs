//! Ticket moves, dependencies and what to build next.
use crate::results::Criterion;
use crate::{Assignee, CriterionKind, Priority, Resolution, Status};
use std::collections::{HashMap, HashSet};

/// Moves a person may make by hand. The engine's own moves go through `ladder`.
pub fn person_may_move(from: Status, to: Status, assignee: Assignee) -> Result<(), String> {
    use Status::*;
    let own = assignee == Assignee::Person;
    let allowed = match (from, to) {
        (a, b) if a == b => true,
        (Backlog, Todo) | (Todo, Backlog) | (Done, Todo) => true,
        (Backlog | Todo | InProgress | InReview | NeedsYou, Done) => true,
        // Putting it back in line stops the work on it.
        (InProgress | InReview, Todo | Backlog) => true,
        (Todo, InProgress) | (InProgress, InReview) | (InReview, InProgress) => own,
        (NeedsYou, Todo | Backlog) => !own,
        (Backlog, _) | (Todo, _) | (InProgress, _) | (InReview, _) | (NeedsYou, _) | (Done, _) => false,
    };
    if allowed { Ok(()) } else { Err(format!("A ticket cannot go from {} to {}.", plain(from), plain(to))) }
}

pub fn plain(s: Status) -> &'static str {
    match s {
        Status::Backlog => "Backlog",
        Status::Todo => "To do",
        Status::InProgress => "In progress",
        Status::InReview => "In review",
        Status::NeedsYou => "Needs you",
        Status::Done => "Done",
    }
}

/// Whether there is something that can be tried to tell that it is done.
fn tryable(criteria: &[Criterion]) -> bool {
    criteria.iter().any(|c| c.kind != CriterionKind::Judgement)
}

/// The criteria to keep. Where nothing can be tried, the ticket is also judged on screen against
/// its own title. Not for epics, which stay as they are.
pub fn with_something_to_try(title: &str, criteria: &[Criterion]) -> Vec<Criterion> {
    let mut kept = criteria.to_vec();
    if !tryable(criteria) {
        kept.push(Criterion { kind: CriterionKind::Screen, text: title.trim().to_owned(), run: None });
    }
    kept
}

/// Whether Claude can ever build it. Holds and dependencies only make it wait.
pub fn can_be_built(epic: bool, criteria: &[Criterion]) -> bool {
    !epic && tryable(criteria)
}

/// A ticket of Claude's in To do that would stay there for ever without saying why.
pub fn never_starts(status: Status, assignee: Assignee, epic: bool, criteria: &[Criterion]) -> bool {
    status == Status::Todo && assignee == Assignee::Claude && !epic && !can_be_built(epic, criteria)
}

/// What scheduling needs to know about one ticket.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: i64,
    pub product: i64,
    pub status: Status,
    pub resolution: Option<Resolution>,
    pub assignee: Assignee,
    pub priority: Priority,
    pub rank: f64,
    pub buildable: bool,
    /// Only gathers other tickets; never built itself.
    pub epic: bool,
}

/// `depends_on` pairs: (ticket, the ticket it waits for).
pub type Edges = [(i64, i64)];

/// The tickets forming a loop if `from` were made to wait for `to`.
pub fn cycle(edges: &Edges, from: i64, to: i64) -> Option<Vec<i64>> {
    let mut next: HashMap<i64, Vec<i64>> = HashMap::new();
    for (a, b) in edges {
        next.entry(*a).or_default().push(*b);
    }
    let mut seen = HashSet::new();
    let mut stack = vec![(to, vec![from, to])];
    while let Some((at, path)) = stack.pop() {
        if at == from {
            return Some(path);
        }
        if seen.insert(at) {
            for n in next.get(&at).into_iter().flatten() {
                let mut p = path.clone();
                p.push(*n);
                stack.push((*n, p));
            }
        }
    }
    None
}

impl Candidate {
    /// Claude has begun this and not finished it, also while it is on hold.
    pub fn under_way(&self) -> bool {
        !self.epic && self.assignee == Assignee::Claude && matches!(self.status, Status::InProgress | Status::InReview)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Ready,
    For(i64),
    /// The ticket it waited for was dropped, so nobody will ever finish it.
    Lost(i64),
}

pub fn waiting(t: i64, all: &HashMap<i64, Candidate>, edges: &Edges) -> Wait {
    let mut answer = Wait::Ready;
    for (_, dep) in edges.iter().filter(|(a, _)| *a == t) {
        match all.get(dep).map(|d| (d.status, d.resolution)) {
            Some((Status::Done, Some(Resolution::Done))) => {}
            Some((Status::Done, _)) | None => return Wait::Lost(*dep),
            Some(_) => answer = Wait::For(*dep),
        }
    }
    answer
}

/// Tickets to start now, side by side: every one that waits for nothing, up to `free`.
pub fn choose(all: &HashMap<i64, Candidate>, edges: &Edges, free: usize) -> Vec<i64> {
    let unblocks = |id: i64| edges.iter().filter(|(_, d)| *d == id).count();
    let mut ready: Vec<&Candidate> = all.values().filter(|c| c.status == Status::Todo && c.assignee == Assignee::Claude && c.buildable && waiting(c.id, all, edges) == Wait::Ready).collect();
    ready.sort_by(|a, b| a.priority.cmp(&b.priority).then(unblocks(b.id).cmp(&unblocks(a.id))).then(a.rank.total_cmp(&b.rank)).then(a.id.cmp(&b.id)));
    ready.into_iter().take(free).map(|c| c.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ticket(id: i64, product: i64, priority: Priority) -> Candidate {
        Candidate { id, product, status: Status::Todo, resolution: None, assignee: Assignee::Claude, priority, rank: id as f64, buildable: true, epic: false }
    }

    fn criterion(kind: CriterionKind, text: &str) -> Criterion {
        Criterion { kind, text: text.into(), run: None }
    }

    fn said(criteria: &[Criterion]) -> Vec<(CriterionKind, &str)> {
        criteria.iter().map(|c| (c.kind, c.text.as_str())).collect()
    }

    #[test]
    fn a_ticket_always_gets_something_that_can_be_tried() {
        use CriterionKind::{Command, Judgement, Screen, Test};
        let judged = [criterion(Judgement, "It reads well"), criterion(Judgement, "It is calm")];
        let kept = with_something_to_try("  Show words \n", &judged);
        assert_eq!(said(&kept), [(Judgement, "It reads well"), (Judgement, "It is calm"), (Screen, "Show words")]);
        assert_eq!(said(&with_something_to_try("Show words", &kept)), said(&kept));
        let none = with_something_to_try("Show words", &[]);
        assert_eq!(said(&none), [(Screen, "Show words")]);
        assert_eq!(said(&with_something_to_try("Show words", &none)), said(&none));
        for kind in [Command, Test, Screen] {
            let enough = [criterion(Judgement, "Calm"), criterion(kind, "Tried")];
            assert_eq!(said(&with_something_to_try("Show words", &enough)), said(&enough));
        }
    }

    #[test]
    fn only_a_ticket_of_claudes_in_to_do_that_can_never_be_built_is_named() {
        let judged = [criterion(CriterionKind::Judgement, "Calm")];
        assert!(never_starts(Status::Todo, Assignee::Claude, false, &judged));
        assert!(never_starts(Status::Todo, Assignee::Claude, false, &[]));
        assert!(!never_starts(Status::Todo, Assignee::Claude, true, &judged));
        assert!(!never_starts(Status::Todo, Assignee::Person, false, &judged));
        assert!(!never_starts(Status::Backlog, Assignee::Claude, false, &judged));
        assert!(!never_starts(Status::Todo, Assignee::Claude, false, &with_something_to_try("A", &judged)));
    }

    #[test]
    fn a_ticket_claude_works_on_can_be_put_back_but_not_pushed_on() {
        assert!(person_may_move(Status::InProgress, Status::Todo, Assignee::Claude).is_ok());
        assert!(person_may_move(Status::Todo, Status::InProgress, Assignee::Claude).is_err());
    }

    #[test]
    fn a_dropped_dependency_is_reported_and_never_waited_for() {
        let mut a = ticket(1, 1, Priority::High);
        a.status = Status::Done;
        a.resolution = Some(Resolution::Dropped);
        let all = HashMap::from([(1, a), (2, ticket(2, 1, Priority::High))]);
        assert_eq!(waiting(2, &all, &[(2, 1)]), Wait::Lost(1));
    }

    #[test]
    fn urgent_goes_first_then_what_unblocks_most() {
        let all = HashMap::from([(1, ticket(1, 1, Priority::Low)), (2, ticket(2, 1, Priority::High)), (3, ticket(3, 1, Priority::High)), (4, ticket(4, 1, Priority::Low))]);
        assert_eq!(choose(&all, &[(4, 3)], 1), vec![3]);
    }

    proptest! {
        #[test]
        fn links_that_pass_the_check_never_form_a_loop(tries in prop::collection::vec((0i64..8, 0i64..8), 0..40)) {
            let mut edges: Vec<(i64, i64)> = vec![];
            for (a, b) in tries {
                if a != b && cycle(&edges, a, b).is_none() { edges.push((a, b)); }
            }
            // A graph without loops can always be emptied by removing tickets that wait for nothing.
            let mut left = edges.clone();
            while !left.is_empty() {
                let before = left.len();
                let waiting: HashSet<i64> = left.iter().map(|e| e.0).collect();
                left.retain(|(_, d)| waiting.contains(d));
                prop_assert!(left.len() < before);
            }
        }

        /// Independent tickets go side by side, and one that waits never starts before its turn.
        #[test]
        fn everything_that_can_start_does(n in 1usize..12, free in 0usize..15, links in prop::collection::vec((0i64..12, 0i64..12), 0..10)) {
            let all: HashMap<i64, Candidate> = (0..n as i64).map(|i| (i, ticket(i, i % 3, Priority::Medium))).collect();
            let edges: Vec<(i64, i64)> = links.into_iter().filter(|(a, b)| a > b && *a < n as i64).collect();
            let can = all.keys().filter(|i| !edges.iter().any(|(a, _)| a == *i)).count();
            let got = choose(&all, &edges, free);
            prop_assert_eq!(got.len(), can.min(free));
            prop_assert!(got.iter().all(|i| !edges.iter().any(|(a, _)| a == i)));
        }
    }
}
