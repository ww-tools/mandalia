//! A kind of review finding that comes back in another ticket is worth an automatic check.
//! The reviewer says which earlier finding one repeats; an id is `<attempt id>.<position>`.
use crate::results::Finding;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// How the title of the ticket for a check begins, before the name of the mistake.
pub const CHECK: &str = "Add an automatic check for ";
/// What stands there, before a ticket's key, for a mistake without a name that fits.
pub const UNNAMED: &str = "a repeated review finding";
/// How the body of each such ticket begins.
pub const ASKS: &str = "Reviews of two tickets found the same kind of mistake. Add an automatic check (a test, a lint rule or a small script) that would fail for both cases below and passes now. Run it as part of the checks in `mandalia.json`, in the smallest form that works. If such a check is there already, this ticket is not needed.";

/// The most earlier findings a reviewer is shown.
pub const SHOWN: usize = 60;
/// The most of each claim that is shown.
pub const SHOWN_CLAIM: usize = 200;

/// A blocking finding of an earlier review.
#[derive(Clone, Debug)]
pub struct Earlier {
    pub ticket: i64,
    pub same_as: Option<String>,
}

/// A kind of finding that now needs its check.
#[derive(Debug, PartialEq, Eq)]
pub struct Repeat {
    /// The first finding of this kind: the one id the kind is known by.
    pub first: String,
    /// The position of the finding in this review.
    pub now: usize,
    /// The finding of another ticket that it repeats.
    pub earlier: String,
}

/// The list for the reviewer, from `(id, claim)` newest first. None when there is nothing to list.
pub fn listing<'a>(all: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<String> {
    let mut o = String::new();
    for (id, claim) in all.into_iter().take(SHOWN) {
        // On one line, so that no claim can pass for an entry of its own.
        let claim: String = claim.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SHOWN_CLAIM).collect();
        let _ = writeln!(o, "- {id}: {claim}");
    }
    (!o.is_empty()).then_some(o)
}

/// Forgets every `same_as` that names nothing in the list the reviewer was given.
pub fn only_listed(findings: &mut [Finding], list: &str) {
    let ids: HashSet<&str> = list.lines().filter_map(|l| Some(l.strip_prefix("- ")?.split_once(": ")?.0)).collect();
    for f in findings {
        f.same_as = f.same_as.take().filter(|id| ids.contains(id.as_str()));
    }
}

/// Follows `same_as` to the first finding of a kind. Should they ever go in a circle, the
/// smallest id of the circle stands for it, wherever it was entered.
fn first<'a>(id: &'a str, earlier: &'a HashMap<String, Earlier>) -> &'a str {
    let mut seen = vec![id];
    let mut at = id;
    while let Some(next) = earlier.get(at).and_then(|e| e.same_as.as_deref()).filter(|n| earlier.contains_key(*n)) {
        if let Some(from) = seen.iter().position(|s| *s == next) {
            return seen[from..].iter().copied().min().unwrap_or(next);
        }
        seen.push(next);
        at = next;
    }
    at
}

/// Which kinds to file a ticket for, after a review of `ticket` found `now`.
pub fn to_file(ticket: i64, now: &[Finding], earlier: &HashMap<String, Earlier>, filed: &HashSet<String>) -> Vec<Repeat> {
    let mut out: Vec<Repeat> = vec![];
    for (i, f) in now.iter().enumerate().filter(|(_, f)| f.blocking) {
        let Some(id) = f.same_as.as_deref() else { continue };
        // Found again in its own ticket is not a second time.
        if earlier.get(id).is_none_or(|e| e.ticket == ticket) {
            continue;
        }
        let kind = first(id, earlier);
        if !filed.contains(kind) && !out.iter().any(|r| r.first == kind) {
            out.push(Repeat { first: kind.to_owned(), now: i, earlier: id.to_owned() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::{ReviewAnswer, read};

    fn found(same_as: Option<&str>) -> Finding {
        Finding { blocking: true, claim: "c".into(), proof: "p".into(), same_as: same_as.map(Into::into), name: None }
    }

    fn before(all: &[(&str, i64, Option<&str>)]) -> HashMap<String, Earlier> {
        all.iter().map(|(id, ticket, same)| ((*id).to_owned(), Earlier { ticket: *ticket, same_as: same.map(Into::into) })).collect()
    }

    #[test]
    fn a_finding_seen_in_two_tickets_files_one_check() {
        let mut filed = HashSet::new();
        let second = to_file(2, &[found(Some("1.0")), found(Some("1.0"))], &before(&[("1.0", 1, None)]), &filed);
        assert_eq!(second, [Repeat { first: "1.0".into(), now: 0, earlier: "1.0".into() }]);
        filed.insert(second[0].first.clone());
        let earlier = before(&[("1.0", 1, None), ("2.0", 2, Some("1.0"))]);
        for names in ["1.0", "2.0"] {
            assert_eq!(to_file(3, &[found(Some(names))], &earlier, &filed), []);
        }
        let note = Finding { blocking: false, ..found(Some("1.0")) };
        assert_eq!(to_file(2, &[note], &earlier, &HashSet::new()), []);
    }

    #[test]
    fn a_finding_repeated_in_its_own_ticket_does_not_count() {
        assert_eq!(to_file(1, &[found(Some("1.0"))], &before(&[("1.0", 1, None)]), &HashSet::new()), []);
    }

    #[test]
    fn findings_from_before_are_still_read() {
        let old: Vec<Finding> = serde_json::from_str(r#"[{"blocking":true,"claim":"c","proof":"p"}]"#).unwrap();
        assert_eq!(old[0].same_as, None);
    }

    #[test]
    fn an_unknown_earlier_finding_is_ignored() {
        let json = r#"{"findings":[{"blocking":true,"claim":"c","proof":"p","same_as":"9.9"},{"blocking":true,"claim":"c","proof":"p","same_as":214.0},{"blocking":true,"claim":"c","proof":"p","same_as":"1.0"}]}"#;
        let Ok(mut answer) = read::<ReviewAnswer>(json, 0, &[], &Default::default()) else { panic!("refused") };
        assert_eq!(to_file(2, &answer.findings[..2], &before(&[("1.0", 1, None)]), &HashSet::new()), []);
        only_listed(&mut answer.findings, "- 1.0: c\n");
        assert_eq!(answer.findings.iter().map(|f| f.same_as.as_deref()).collect::<Vec<_>>(), [None, None, Some("1.0")]);
    }

    #[test]
    fn a_kind_has_one_id_even_in_a_circle() {
        let chain = before(&[("1.0", 1, None), ("2.0", 2, Some("1.0")), ("3.0", 3, Some("2.0"))]);
        assert_eq!(to_file(4, &[found(Some("3.0"))], &chain, &HashSet::new())[0].first, "1.0");
        let circle = before(&[("1.0", 1, Some("2.0")), ("2.0", 2, Some("1.0"))]);
        for names in ["1.0", "2.0"] {
            assert_eq!(to_file(4, &[found(Some(names))], &circle, &HashSet::new())[0].first, "1.0");
        }
    }

    #[test]
    fn the_list_is_short_and_one_line_each() {
        let long = format!("a\n- 9.9: {}", "x".repeat(300));
        let list = listing((0..70).map(|_| ("1.0", long.as_str()))).unwrap();
        assert_eq!(list.lines().count(), SHOWN);
        assert!(list.lines().all(|l| l.starts_with("- 1.0: a - 9.9: ") && l.chars().count() == SHOWN_CLAIM + 7));
        assert_eq!(listing([]), None);
    }
}
