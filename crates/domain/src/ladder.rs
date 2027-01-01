//! What a ticket does next, worked out only from what it has already done.
use crate::{Model, Outcome, StepKind};

/// One finished attempt, oldest first.
#[derive(Clone, Debug)]
pub struct Past {
    pub kind: StepKind,
    pub outcome: Outcome,
    /// What failed, with paths and numbers removed.
    pub fingerprint: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Build {
        model: Model,
        fresh: bool,
    },
    Check,
    Review,
    Merge,
    Release,
    Diagnose,
    /// Every approach was tried. Make it simpler, or set it aside when that was done already.
    GiveUp,
    Finished,
}

/// How a check ends that found the product itself at fault. It counts for nothing on the ladder.
pub const MAINS_FAULT: Outcome = Outcome::Stopped;
/// The label of a ticket that repairs the product itself.
pub const REPAIRS_MAIN: &str = "repairs-main";
/// The label of the ticket that checks and starts what was brought in from GitHub. Like an update,
/// it begins with the checks (`next_update`).
pub const FROM_GITHUB: &str = "from-github";

/// Reviews after one build that may end without a result without it counting.
const LATE_REVIEWS: usize = 2;

/// Whether this failure was running out of time, going by its fingerprint.
pub fn ran_out_of_time(fingerprint: Option<&str>) -> bool {
    fingerprint.is_some_and(|f| f.starts_with("time:"))
}

/// Whether this check or start found a tool that does not exist, going by its fingerprint.
pub fn no_such_tool(fingerprint: Option<&str>) -> bool {
    fingerprint.is_some_and(|f| f.starts_with("tools:"))
}

/// Returns to the builder for a tool that does not exist, after which the ticket is given up.
const NO_TOOL_RETURNS: usize = 3;

/// Whether this review did not show what it saw, going by its fingerprint.
pub fn showed_nothing(fingerprint: Option<&str>) -> bool {
    fingerprint.is_some_and(|f| f.starts_with("pictures:"))
}

/// The attempts since the last build that did its work, newest first.
fn since_built<'a>(past: impl DoubleEndedIterator<Item = &'a Past>) -> impl Iterator<Item = &'a Past> {
    past.rev().take_while(|p| !(p.kind == StepKind::Build && p.outcome == Outcome::Ok))
}

/// How a review ends that ran out of time or showed nothing. Nobody found anything, so the work is
/// read over again, until that has happened so often since the last build that it has to count, or
/// nothing would end.
pub fn late_review(past: &[Past]) -> Outcome {
    let late = since_built(past.iter()).filter(|p| p.kind == StepKind::Review && (ran_out_of_time(p.fingerprint.as_deref()) || showed_nothing(p.fingerprint.as_deref()))).count();
    // `next` passes over a stopped attempt, so the same work is reviewed again.
    if late < LATE_REVIEWS { Outcome::Stopped } else { Outcome::Work }
}

/// How a review ends whose pictures are missing or bad, and whether its answer is handed back.
/// That happens once after each build, and then it ends like one that ran out of time. `every`
/// holds each finished attempt with whether its answer was handed back.
pub fn without_pictures(every: &[(Past, bool)]) -> (Outcome, bool) {
    let built = every.iter().rposition(|(p, _)| p.kind == StepKind::Build && p.outcome == Outcome::Ok).map_or(0, |i| i + 1);
    if !every[built..].iter().any(|(p, returned)| *returned && showed_nothing(p.fingerprint.as_deref())) {
        return (Outcome::Work, true);
    }
    let counted: Vec<Past> = every.iter().filter(|(_, returned)| !returned).map(|(p, _)| p.clone()).collect();
    (late_review(&counted), false)
}

pub const RUNGS: usize = 6;
/// Where a troubleshooter looks at it. What it rewrites starts one rung higher.
pub const DIAGNOSE: usize = 3;

/// The rung a ticket stands on: one for each failure of the work, and one more each time the
/// same failure comes back.
pub fn rung(past: &[Past]) -> usize {
    let mut n = 0;
    let mut last: Option<&str> = None;
    for p in past.iter().filter(|p| p.outcome == Outcome::Work) {
        n += 1;
        if p.fingerprint.is_some() && p.fingerprint.as_deref() == last {
            n += 1;
        }
        last = p.fingerprint.as_deref();
    }
    n
}

/// `past` holds the attempts since the ticket was last started, rewritten or told to keep trying.
/// `start` is the rung it began on.
pub fn next(past: &[Past], start: usize) -> Next {
    decide(past, start, true)
}

/// The same for a ticket from a performance hunt. No troubleshooter looks at it: the parts of a split
/// ticket would be merged unmeasured, and what it might ask is no matter for the person.
pub fn next_measured(past: &[Past], start: usize) -> Next {
    decide(past, start, false)
}

/// The same for a ticket that takes in a newer library. It begins with the checks, and only when
/// they fail does Claude write (`written`); until then there is nothing to review either. No
/// troubleshooter rewrites it: what it asks for is fixed.
pub fn next_update(past: &[Past], start: usize, written: bool) -> Next {
    let last = past.iter().rev().find(|p| matches!(p.outcome, Outcome::Ok | Outcome::Work | Outcome::Conflict));
    if last.is_none_or(|p| !written && p.outcome == Outcome::Conflict && !no_such_tool(p.fingerprint.as_deref())) {
        return Next::Check;
    }
    let next = decide(past, start, false);
    if next == Next::Review && !written { Next::Merge } else { next }
}

fn decide(past: &[Past], start: usize, troubleshooter: bool) -> Next {
    let settled: Vec<&Past> = past
        .iter()
        .filter(|p| match p.outcome {
            Outcome::Ok | Outcome::Work | Outcome::Conflict => true,
            Outcome::Environment | Outcome::Usage | Outcome::SignIn | Outcome::Question | Outcome::Stopped => false,
        })
        .collect();
    let at = start + rung(past);
    // A ticket that starts above this rung already has a troubleshooter's plan. Asking for another
    // after every failure would go round for ever.
    let diagnose = troubleshooter && (DIAGNOSE..RUNGS).contains(&at) && start <= DIAGNOSE && !settled.iter().any(|p| p.kind == StepKind::Diagnose);
    let Some(last) = settled.last() else { return if diagnose { Next::Diagnose } else { build(at, at >= 2) } };
    // It is no failed try, and so it needs an end of its own.
    if past.iter().filter(|p| p.outcome == Outcome::Conflict && no_such_tool(p.fingerprint.as_deref())).count() >= NO_TOOL_RETURNS {
        return Next::GiveUp;
    }
    // Two tickets changed the same lines. That is nobody's failure, so the rung stays.
    if last.outcome == Outcome::Conflict {
        return build(at, false);
    }
    if last.outcome == Outcome::Ok {
        return match last.kind {
            StepKind::Build => Next::Check,
            StepKind::Check => Next::Review,
            StepKind::Review => Next::Merge,
            StepKind::Merge => Next::Release,
            StepKind::Release => Next::Finished,
            StepKind::Diagnose | StepKind::Plan | StepKind::Tickets | StepKind::Sort | StepKind::Version | StepKind::Fill | StepKind::Hunt => build(at, true),
        };
    }
    if at >= RUNGS {
        Next::GiveUp
    } else if diagnose {
        Next::Diagnose
    } else {
        build(at, at >= 2)
    }
}

fn build(at: usize, fresh: bool) -> Next {
    let model = match at {
        0 | 1 => Model::Sonnet,
        2 | 3 => Model::Opus,
        _ => Model::Fable,
    };
    Next::Build { model, fresh }
}

/// Seconds to wait after the `n`th trouble in a row that was not the work's fault.
pub fn backoff(n: usize) -> i64 {
    (30i64 << n.min(6)).min(1800)
}

/// The same failure gives the same text, whatever its line numbers, times and paths.
pub fn fingerprint(step: &str, detail: &str) -> String {
    let mut out = String::from(step);
    out.push(':');
    for word in detail.split_whitespace().take(60) {
        if word.contains('/') || word.contains('\\') {
            continue;
        }
        let w: String = word.chars().filter(|c| c.is_alphabetic()).collect();
        if !w.is_empty() {
            out.push(' ');
            out.push_str(&w.to_lowercase());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn p(kind: StepKind, outcome: Outcome, f: &str) -> Past {
        Past { kind, outcome, fingerprint: (!f.is_empty()).then(|| f.into()) }
    }

    #[test]
    fn a_tool_that_does_not_exist_goes_back_to_the_builder_and_in_the_end_stops() {
        let no = p(StepKind::Check, Outcome::Conflict, "tools: there is no python");
        let mut past = vec![p(StepKind::Build, Outcome::Ok, ""), no.clone()];
        // No failed try: the rung stays.
        assert_eq!((next(&past, 0), rung(&past)), (Next::Build { model: Model::Sonnet, fresh: false }, 0));
        assert_eq!(next_update(&past, 0, false), Next::Build { model: Model::Sonnet, fresh: false });
        past.extend([no.clone(), no]);
        assert_eq!(next(&past, 0), Next::GiveUp);
    }

    #[test]
    fn a_smooth_ticket_goes_straight_through() {
        let mut past = vec![];
        for (step, want) in [(StepKind::Build, Next::Check), (StepKind::Check, Next::Review), (StepKind::Review, Next::Merge), (StepKind::Merge, Next::Release), (StepKind::Release, Next::Finished)] {
            past.push(p(step, Outcome::Ok, ""));
            assert_eq!(next(&past, 0), want);
        }
    }

    #[test]
    fn trouble_that_is_not_the_works_fault_never_raises_the_model() {
        let past = vec![p(StepKind::Build, Outcome::Environment, "x"); 9];
        assert_eq!(next(&past, 0), Next::Build { model: Model::Sonnet, fresh: false });
    }

    #[test]
    fn a_clash_with_another_ticket_is_not_a_failure() {
        let past = vec![p(StepKind::Merge, Outcome::Conflict, ""); 9];
        assert_eq!(next(&past, 0), Next::Build { model: Model::Sonnet, fresh: false });
    }

    #[test]
    fn a_check_that_was_mains_fault_leaves_the_rung_alone() {
        let mut past = vec![p(StepKind::Build, Outcome::Ok, "")];
        past.extend(vec![p(StepKind::Check, MAINS_FAULT, ""); 9]);
        assert_eq!(rung(&past), 0);
        assert_eq!(next(&past, 0), Next::Check);
    }

    /// A review of `past` that runs out of time, recorded the way the engine records it.
    fn run_out(past: &mut Vec<Past>) -> Outcome {
        let outcome = late_review(past);
        past.push(p(StepKind::Review, outcome, &fingerprint("time", "It took longer than 20 minutes.")));
        outcome
    }

    fn built_and_checked() -> [Past; 2] {
        [p(StepKind::Build, Outcome::Ok, ""), p(StepKind::Check, Outcome::Ok, "")]
    }

    #[test]
    fn a_review_that_runs_out_of_time_is_done_again() {
        let mut past = built_and_checked().to_vec();
        for _ in 0..2 {
            run_out(&mut past);
            assert_eq!(next(&past, 0), Next::Review);
            assert_eq!(rung(&past), 0);
        }
    }

    #[test]
    fn reviews_that_always_run_out_of_time_come_to_an_end() {
        let mut past = built_and_checked().to_vec();
        assert_eq!([run_out(&mut past), run_out(&mut past)], [Outcome::Stopped; 2]);
        // Other trouble in between does not start the count afresh.
        past.push(p(StepKind::Review, Outcome::Environment, ""));
        assert_eq!(run_out(&mut past), Outcome::Work);
        assert_eq!(rung(&past), 1);
        assert!(matches!(next(&past, 0), Next::Build { .. }));
        past.extend(built_and_checked());
        assert_eq!(run_out(&mut past), Outcome::Stopped);

        let (mut past, mut start) = (vec![], 0);
        for _ in 0..60 {
            match next(&past, start) {
                Next::GiveUp => return,
                Next::Build { .. } => past.push(p(StepKind::Build, Outcome::Ok, "")),
                Next::Check => past.push(p(StepKind::Check, Outcome::Ok, "")),
                Next::Review => _ = run_out(&mut past),
                // The most hopeful thing a troubleshooter can do: rewrite, which clears the history.
                Next::Diagnose => (past, start) = (vec![], DIAGNOSE + 1),
                Next::Merge | Next::Release | Next::Finished => panic!("no review passed"),
            }
        }
        panic!("goes round for ever");
    }

    /// A review without pictures, recorded the way the engine records it.
    fn showing_nothing(every: &mut Vec<(Past, bool)>) -> (Outcome, bool) {
        let (outcome, returned) = without_pictures(every);
        every.push((p(StepKind::Review, outcome, &fingerprint("pictures", "no picture")), returned));
        (outcome, returned)
    }

    #[test]
    fn reviews_without_pictures_or_time_end() {
        let built = || built_and_checked().map(|p| (p, false));
        let counted = |every: &[(Past, bool)]| every.iter().filter(|(_, returned)| !returned).map(|(p, _)| p.clone()).collect::<Vec<_>>();
        let mut every = built().to_vec();
        // Handed back once, then the same work is reviewed again.
        assert_eq!(showing_nothing(&mut every), (Outcome::Work, true));
        assert_eq!(next(&counted(&every), 0), Next::Review);
        assert_eq!(rung(&counted(&every)), 0);
        assert_eq!(showing_nothing(&mut every), (Outcome::Stopped, false));
        // Running out of time is counted with it.
        let mut past = counted(&every);
        assert_eq!(run_out(&mut past), Outcome::Stopped);
        every.push((past[past.len() - 1].clone(), false));
        assert_eq!(next(&counted(&every), 0), Next::Review);
        assert_eq!(showing_nothing(&mut every), (Outcome::Work, false));
        assert!(matches!(next(&counted(&every), 0), Next::Build { .. }));
        // A new build starts afresh.
        every.extend(built());
        assert_eq!(showing_nothing(&mut every), (Outcome::Work, true));
        assert_eq!(showing_nothing(&mut every), (Outcome::Stopped, false));
        assert_eq!(showing_nothing(&mut every), (Outcome::Stopped, false));
        assert_eq!(showing_nothing(&mut every), (Outcome::Work, false));

        let (mut every, mut start) = (vec![], 0);
        for _ in 0..80 {
            match next(&counted(&every), start) {
                Next::GiveUp => return,
                Next::Build { .. } => every.push((p(StepKind::Build, Outcome::Ok, ""), false)),
                Next::Check => every.push((p(StepKind::Check, Outcome::Ok, ""), false)),
                Next::Review => _ = showing_nothing(&mut every),
                Next::Diagnose => (every, start) = (vec![], DIAGNOSE + 1),
                Next::Merge | Next::Release | Next::Finished => panic!("no review passed"),
            }
        }
        panic!("goes round for ever");
    }

    #[test]
    fn the_same_failure_twice_moves_up_at_once() {
        let past = [p(StepKind::Check, Outcome::Work, "lint: a"), p(StepKind::Check, Outcome::Work, "lint: a")];
        assert_eq!(next(&past, 0), Next::Diagnose);
    }

    #[test]
    fn a_failure_reads_the_same_when_only_lines_and_paths_differ() {
        assert_eq!(fingerprint("test", "expected 3 at /a/b.ts:14 found 4"), fingerprint("test", "expected 9 at /c/d.ts:2 found 1"));
    }

    /// Once ran for ever: each rewrite cleared the history, so each failure asked for another one.
    #[test]
    fn a_rewritten_ticket_that_still_fails_is_given_up() {
        for start in [0, DIAGNOSE] {
            let (mut past, mut start, mut tries) = (vec![], start, 0);
            loop {
                tries += 1;
                assert!(tries < 12, "goes round for ever");
                match next(&past, start) {
                    Next::GiveUp => break,
                    Next::Diagnose => (past, start) = (vec![], DIAGNOSE + 1),
                    Next::Build { .. } => past.push(p(StepKind::Build, Outcome::Work, "x")),
                    Next::Check | Next::Review | Next::Merge | Next::Release | Next::Finished => panic!("nothing passed yet"),
                }
            }
        }
    }

    proptest! {
        #[test]
        fn failing_forever_always_ends(names in prop::collection::vec("[a-c]", 1..30)) {
            let mut past: Vec<Past> = vec![];
            let mut ended = false;
            for n in names.iter().cycle().take(40) {
                match next(&past, 0) {
                    Next::GiveUp => { ended = true; break; }
                    Next::Diagnose => past.push(p(StepKind::Diagnose, Outcome::Ok, "")),
                    Next::Build { .. } => past.push(p(StepKind::Build, Outcome::Work, n)),
                    Next::Check | Next::Review | Next::Merge | Next::Release | Next::Finished => prop_assert!(false),
                }
            }
            prop_assert!(ended);
        }
    }
}
