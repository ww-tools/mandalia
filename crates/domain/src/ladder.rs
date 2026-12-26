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
    /// Every approach was tried. Ask: keep trying, simplify or drop.
    AskPerson,
    Finished,
}

/// How a check ends that found the product itself at fault. It counts for nothing on the ladder.
pub const MAINS_FAULT: Outcome = Outcome::Stopped;
/// The label of a ticket that repairs the product itself.
pub const REPAIRS_MAIN: &str = "repairs-main";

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
    let diagnose = (DIAGNOSE..RUNGS).contains(&at) && start <= DIAGNOSE && !settled.iter().any(|p| p.kind == StepKind::Diagnose);
    let Some(last) = settled.last() else { return if diagnose { Next::Diagnose } else { build(at, at >= 2) } };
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
            StepKind::Diagnose | StepKind::Plan | StepKind::Tickets | StepKind::Sort => build(at, true),
        };
    }
    if at >= RUNGS {
        Next::AskPerson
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
    fn a_rewritten_ticket_that_still_fails_reaches_the_person() {
        for start in [0, DIAGNOSE] {
            let (mut past, mut start, mut tries) = (vec![], start, 0);
            loop {
                tries += 1;
                assert!(tries < 12, "goes round for ever");
                match next(&past, start) {
                    Next::AskPerson => break,
                    Next::Diagnose => (past, start) = (vec![], DIAGNOSE + 1),
                    Next::Build { .. } => past.push(p(StepKind::Build, Outcome::Work, "x")),
                    Next::Check | Next::Review | Next::Merge | Next::Release | Next::Finished => panic!("nothing passed yet"),
                }
            }
        }
    }

    proptest! {
        #[test]
        fn failing_forever_always_reaches_the_person(names in prop::collection::vec("[a-c]", 1..30)) {
            let mut past: Vec<Past> = vec![];
            let mut asked = false;
            for n in names.iter().cycle().take(40) {
                match next(&past, 0) {
                    Next::AskPerson => { asked = true; break; }
                    Next::Diagnose => past.push(p(StepKind::Diagnose, Outcome::Ok, "")),
                    Next::Build { .. } => past.push(p(StepKind::Build, Outcome::Work, n)),
                    Next::Check | Next::Review | Next::Merge | Next::Release | Next::Finished => prop_assert!(false),
                }
            }
            prop_assert!(asked);
        }
    }
}
