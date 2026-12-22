//! Breadth-first explicit-state explorer for the formal models (ADR 0004).
//!
//! A model is a state type, a function listing every successor of a state (each with a
//! label that names the step), named safety predicates, and a predicate that says which
//! terminal states are acceptable. `explore` visits every reachable state up to a bound
//! and either reports the size of what it checked or the shortest labelled trace to a
//! violation. It checks, in this order of discovery: a safety predicate false on a
//! reachable state; a terminal state (no successors) that is not accepting; a reachable
//! state from which no terminal state can be reached (a livelock: a trap with no exit); a
//! reachable cycle even when an exit exists (a run that may never end); and the bound being
//! exceeded, which is a failure. Liveness is only the bounded form above: every maximal
//! path ends in an accepting state, and every reachable state can still get there.

use std::collections::{HashMap, VecDeque};
use std::fmt::Debug;
use std::hash::Hash;

/// A named property that must hold on every reachable state.
pub struct Safety<S> {
    pub name: &'static str,
    pub holds: fn(&S) -> bool,
}

/// What a successful exploration covered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checked {
    pub states: usize,
    pub transitions: usize,
    /// Length of the longest shortest-path from the initial state.
    pub depth: usize,
    /// States with no successors; all of them were accepting.
    pub terminal: usize,
}

/// Why a check failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure<S, L> {
    /// A safety predicate is false on a reachable state.
    Safety {
        name: &'static str,
        trace: Trace<S, L>,
    },
    /// A state with no successors that is not accepting.
    BadTerminal { trace: Trace<S, L> },
    /// A reachable state from which no terminal state can be reached: the run is trapped.
    /// The trace reaches the first such state in discovery order.
    Livelock { trace: Trace<S, L> },
    /// A cycle is reachable: some run never ends. The trace reaches a state on or after it.
    Cycle { trace: Trace<S, L> },
    /// More states than the bound allows were reachable.
    BoundExceeded { bound: usize },
}

/// The shortest path from the initial state: each step is a label and the state it reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace<S, L> {
    pub initial: S,
    pub steps: Vec<(L, S)>,
}

impl<S: Debug, L: Debug> Trace<S, L> {
    #[cfg(test)]
    /// The labels only, in order.
    pub fn labels(&self) -> Vec<&L> {
        self.steps.iter().map(|(l, _)| l).collect()
    }

    /// A readable rendering for a failing test.
    pub fn render(&self) -> String {
        let mut out = format!("start: {:?}\n", self.initial);
        for (i, (label, state)) in self.steps.iter().enumerate() {
            out.push_str(&format!("{:>3}. {:?}\n     -> {:?}\n", i + 1, label, state));
        }
        out
    }
}

impl<S: Debug, L: Debug> Failure<S, L> {
    /// A readable rendering for a failing test: what failed and the shortest trace to it.
    pub fn render(&self) -> String {
        match self {
            Failure::Safety { name, trace } => {
                format!("safety property false: {name}\n{}", trace.render())
            }
            Failure::BadTerminal { trace } => {
                format!("terminal state is not accepting\n{}", trace.render())
            }
            Failure::Livelock { trace } => {
                format!(
                    "no terminal state is reachable from here\n{}",
                    trace.render()
                )
            }
            Failure::Cycle { trace } => format!("a run can go on forever\n{}", trace.render()),
            Failure::BoundExceeded { bound } => format!("more than {bound} states are reachable"),
        }
    }
}

struct Graph<S, L> {
    states: Vec<S>,
    parent: Vec<Option<(usize, L)>>,
    edges: Vec<Vec<usize>>,
}

impl<S: Clone, L: Clone> Graph<S, L> {
    fn trace(&self, mut at: usize) -> Trace<S, L> {
        let mut steps = Vec::new();
        while let Some((from, label)) = &self.parent[at] {
            steps.push((label.clone(), self.states[at].clone()));
            at = *from;
        }
        steps.reverse();
        Trace {
            initial: self.states[at].clone(),
            steps,
        }
    }
}

/// Explore every state reachable from `initial` (at most `bound` of them).
pub fn explore<S, L>(
    initial: S,
    successors: fn(&S) -> Vec<(L, S)>,
    safety: &[Safety<S>],
    accepting: fn(&S) -> bool,
    bound: usize,
) -> Result<Checked, Failure<S, L>>
where
    S: Clone + Eq + Hash + Debug,
    L: Clone + Debug,
{
    let mut index: HashMap<S, usize> = HashMap::new();
    let mut g = Graph {
        states: vec![initial.clone()],
        parent: vec![None],
        edges: vec![vec![]],
    };
    index.insert(initial, 0);
    let mut depth_of = vec![0usize];
    let mut queue = VecDeque::from([0usize]);
    let (mut transitions, mut depth) = (0, 0);
    let mut terminals: Vec<usize> = Vec::new();
    while let Some(at) = queue.pop_front() {
        let state = g.states[at].clone();
        for rule in safety {
            if !(rule.holds)(&state) {
                return Err(Failure::Safety {
                    name: rule.name,
                    trace: g.trace(at),
                });
            }
        }
        let next = successors(&state);
        if next.is_empty() {
            terminals.push(at);
            if !accepting(&state) {
                return Err(Failure::BadTerminal { trace: g.trace(at) });
            }
        }
        for (label, to) in next {
            transitions += 1;
            let target = match index.get(&to) {
                Some(&known) => known,
                None => {
                    if g.states.len() >= bound {
                        return Err(Failure::BoundExceeded { bound });
                    }
                    let id = g.states.len();
                    index.insert(to.clone(), id);
                    g.states.push(to);
                    g.parent.push(Some((at, label)));
                    g.edges.push(vec![]);
                    depth_of.push(depth_of[at] + 1);
                    depth = depth.max(depth_of[at] + 1);
                    queue.push_back(id);
                    id
                }
            };
            g.edges[at].push(target);
        }
    }
    if let Some(trapped) = cannot_finish(&g.edges, &terminals) {
        return Err(Failure::Livelock {
            trace: g.trace(trapped),
        });
    }
    if let Some(stuck) = on_or_after_cycle(&g.edges) {
        return Err(Failure::Cycle {
            trace: g.trace(stuck),
        });
    }
    Ok(Checked {
        states: g.states.len(),
        transitions,
        depth,
        terminal: terminals.len(),
    })
}

/// Backward reachability from the terminal states: the first state (in discovery order)
/// from which no terminal state can be reached, if any.
fn cannot_finish(edges: &[Vec<usize>], terminals: &[usize]) -> Option<usize> {
    let mut back: Vec<Vec<usize>> = vec![vec![]; edges.len()];
    for (from, tos) in edges.iter().enumerate() {
        for to in tos {
            back[*to].push(from);
        }
    }
    let mut reaches = vec![false; edges.len()];
    let mut work: Vec<usize> = terminals.to_vec();
    for t in terminals {
        reaches[*t] = true;
    }
    while let Some(n) = work.pop() {
        for from in &back[n] {
            if !reaches[*from] {
                reaches[*from] = true;
                work.push(*from);
            }
        }
    }
    reaches.iter().position(|r| !*r)
}

/// Kahn's algorithm: the first state (in discovery order) that is left over, if any.
fn on_or_after_cycle(edges: &[Vec<usize>]) -> Option<usize> {
    let mut indegree = vec![0usize; edges.len()];
    for to in edges.iter().flatten() {
        indegree[*to] += 1;
    }
    let mut ready: Vec<usize> = (0..edges.len()).filter(|i| indegree[*i] == 0).collect();
    let mut removed = 0;
    while let Some(n) = ready.pop() {
        removed += 1;
        for to in &edges[n] {
            indegree[*to] -= 1;
            if indegree[*to] == 0 {
                ready.push(*to);
            }
        }
    }
    if removed == edges.len() {
        None
    } else {
        (0..edges.len()).find(|i| indegree[*i] > 0)
    }
}

#[cfg(test)]
#[allow(clippy::wildcard_enum_match_arm)]
mod tests {
    use super::*;

    /// A counter that may add 1 or 2 up to a limit of 5.
    fn counter(n: &u8) -> Vec<(String, u8)> {
        let mut out = Vec::new();
        for by in [1u8, 2] {
            if n + by <= 5 {
                out.push((format!("+{by}"), n + by));
            }
        }
        out
    }

    fn ends_at_five(n: &u8) -> bool {
        *n == 5
    }

    #[test]
    fn a_correct_toy_system_is_checked_and_counted() {
        let ok = Safety {
            name: "at most five",
            holds: |n: &u8| *n <= 5,
        };
        let got = explore(0u8, counter, &[ok], ends_at_five, 100).unwrap();
        // States 0..=5; edges: 0->1,2 1->2,3 2->3,4 3->4,5 4->5 (4+2 too big) 5 none.
        assert_eq!(
            got,
            Checked {
                states: 6,
                transitions: 9,
                depth: 3,
                terminal: 1
            }
        );
    }

    #[test]
    fn a_violation_is_reported_with_the_shortest_trace() {
        let never_four = Safety {
            name: "never four",
            holds: |n: &u8| *n != 4,
        };
        let err = explore(0u8, counter, &[never_four], ends_at_five, 100).unwrap_err();
        match err {
            Failure::Safety { name, trace } => {
                assert_eq!(name, "never four");
                // 0 -> 2 -> 4 is two steps; 0 -> 1 -> 3 -> 4 is three.
                assert_eq!(trace.labels(), vec!["+2", "+2"]);
                assert_eq!(trace.initial, 0);
                assert_eq!(trace.steps.last().map(|s| s.1), Some(4));
                assert!(trace.render().contains("+2"));
            }
            other => panic!("expected a safety failure, got {other:?}"),
        }
    }

    #[test]
    fn a_terminal_state_that_is_not_accepting_fails() {
        let err = explore(0u8, counter, &[], |n| *n == 4, 100).unwrap_err();
        match err {
            Failure::BadTerminal { trace } => assert_eq!(trace.steps.last().map(|s| s.1), Some(5)),
            other => panic!("expected a bad terminal, got {other:?}"),
        }
    }

    #[test]
    fn exceeding_the_bound_is_a_failure_not_a_pass() {
        let err = explore(0u8, counter, &[], ends_at_five, 3).unwrap_err();
        assert_eq!(err, Failure::BoundExceeded { bound: 3 });
    }

    /// 0 -> 1 -> {0, 2}; 2 is terminal. The loop 0 -> 1 -> 0 has an exit.
    fn loop_with_exit(n: &u8) -> Vec<(&'static str, u8)> {
        match n {
            0 => vec![("go", 1)],
            1 => vec![("back", 0), ("out", 2)],
            _ => vec![],
        }
    }

    #[test]
    fn a_reachable_cycle_with_an_exit_is_a_failure() {
        let err = explore(0u8, loop_with_exit, &[], |n| *n == 2, 100).unwrap_err();
        assert!(matches!(err, Failure::Cycle { .. }), "{err:?}");
    }

    #[test]
    fn a_cycle_with_no_exit_is_a_livelock() {
        fn wrap(n: &u8) -> Vec<(&'static str, u8)> {
            vec![("step", (n + 1) % 3)]
        }
        let err = explore(0u8, wrap, &[], |_| true, 100).unwrap_err();
        assert!(matches!(err, Failure::Livelock { .. }), "{err:?}");
    }

    #[test]
    fn a_trap_next_to_a_good_exit_is_a_livelock_with_the_shortest_trace() {
        // 0 -> 1 (terminal, accepting) or 0 -> 2 <-> 3. Every terminal state is accepting,
        // yet a run can be trapped for ever in 2 and 3.
        fn trap(n: &u8) -> Vec<(&'static str, u8)> {
            match n {
                0 => vec![("good", 1), ("bad", 2)],
                2 => vec![("to3", 3)],
                3 => vec![("to2", 2)],
                _ => vec![],
            }
        }
        let err = explore(0u8, trap, &[], |_| true, 100).unwrap_err();
        match err {
            Failure::Livelock { trace } => {
                assert_eq!(trace.labels(), vec![&"bad"]);
                assert_eq!(trace.steps.last().map(|s| s.1), Some(2));
                assert!(Failure::Livelock { trace }.render().contains("terminal"));
            }
            other => panic!("expected a livelock, got {other:?}"),
        }
    }

    #[test]
    fn a_terminal_state_is_counted_once_even_when_reached_by_two_paths() {
        let got = explore(0u8, counter, &[], ends_at_five, 100).unwrap();
        assert_eq!(got.terminal, 1);
    }

    #[test]
    fn the_initial_state_is_checked_too() {
        let never_zero = Safety {
            name: "never zero",
            holds: |n: &u8| *n != 0,
        };
        let err = explore(0u8, counter, &[never_zero], ends_at_five, 100).unwrap_err();
        match err {
            Failure::Safety { trace, .. } => assert!(trace.steps.is_empty()),
            other => panic!("expected a safety failure, got {other:?}"),
        }
    }
}
