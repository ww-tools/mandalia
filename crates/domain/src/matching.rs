//! Whether found work is in an open ticket already, judged by the words of the titles and by the
//! files and parts both name. Careful about `Clear`: a finding added to a ticket gets none of its own.
use crate::repeats::{ASKS, CHECK, UNNAMED};
use std::collections::BTreeSet;

/// Words that say nothing about what a ticket is for. "no" and "not" do.
const COMMON: &str =
    " a an and are as at be been by can does for from has have in into is it its of on one or so than that the their them then there they this to too was when where which while who will with ";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    Nothing,
    Unclear,
    Clear,
}

/// What a title and its text say.
pub struct Said {
    /// Whether it is the ticket for a check of a mistake that came back.
    pub check: bool,
    title: BTreeSet<String>,
    all: BTreeSet<String>,
    /// Files and parts: `steps.rs`, `web/src`, `found_depth`, `BackToTop`.
    names: BTreeSet<String>,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || "._/".contains(c))).map(|w| w.trim_matches(['.', '_', '/'])).filter(|w| !w.is_empty())
}

/// Small and without a plural's "s", so that "Button" and "buttons" are one word.
fn plain(word: &str) -> String {
    let w = word.to_lowercase();
    match w.strip_suffix('s') {
        Some(one) if one.len() > 2 && !one.ends_with('s') => one.to_owned(),
        _ => w,
    }
}

fn a_name(w: &str) -> bool {
    let inner_capital = w.chars().zip(w.chars().skip(1)).any(|(a, b)| a.is_lowercase() && b.is_uppercase());
    w.len() > 3 && (inner_capital || w.contains(['.', '_', '/']))
}

fn set<'a>(all: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    all.map(plain).filter(|w| !COMMON.contains(&format!(" {w} "))).collect()
}

impl Said {
    pub fn new(title: &str, text: &str) -> Said {
        let mistake = title.strip_prefix(CHECK);
        // What mandalia writes on every such ticket says nothing about the mistake.
        let title = mistake.map_or(title, |m| if m.starts_with(UNNAMED) { "" } else { m });
        let both = format!("{title}\n{}", text.replace(ASKS, ""));
        Said { check: mistake.is_some(), title: set(words(title)), all: set(words(&both)), names: words(&both).filter(|w| a_name(w)).map(plain).collect() }
    }

    /// Whether the title of `new` says something this one does not.
    pub fn lacks(&self, new: &Said) -> bool {
        !new.title.is_subset(&self.all)
    }

    /// How well `new` fits, and the share of title words the two have in common.
    pub fn fit(&self, new: &Said) -> (Fit, f64) {
        let share = |a: &BTreeSet<String>, b: &BTreeSet<String>| a.intersection(b).count() as f64 / a.union(b).count().max(1) as f64;
        let (titles, texts) = (share(&self.title, &new.title), share(&self.all, &new.all));
        let shared = self.title.intersection(&new.title).count();
        let named = !self.names.is_disjoint(&new.names);
        let same = !new.title.is_empty() && self.title == new.title;
        let close = titles >= 0.75 || named && titles >= 0.65 || titles >= 0.5 && texts >= 0.5 && new.all.len() >= 8;
        // A reviewer already told the mistakes of two checks apart, so only one and the same name
        // makes them one. A check for a mistake and the mending of it are two pieces of work.
        let clear = if self.check || new.check { same && self.check == new.check } else { same || shared >= 3 && close };
        let fit = if clear {
            Fit::Clear
        } else if shared >= 2 && titles >= 0.3 || shared >= 1 && named {
            Fit::Unclear
        } else {
            Fit::Nothing
        };
        (fit, titles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(old: (&str, &str), new: (&str, &str)) -> Fit {
        Said::new(old.0, old.1).fit(&Said::new(new.0, new.1)).0
    }

    #[test]
    fn the_same_fault_in_other_words_is_a_clear_match() {
        let old = ("Reduce the Learned here notes in CLAUDE.md", "They are too long to read.");
        assert_eq!(fit(old, ("Reduce Learned here notes in CLAUDE.md", "")), Fit::Clear);
        assert_eq!(fit(old, ("reduce the learned here note in CLAUDE.md.", "x")), Fit::Clear);
        assert_eq!(fit(("Fix BackToTop covering the Save button", ""), ("Fix the Save button covered by BackToTop", "")), Fit::Clear);
        assert_eq!(fit(("Fix BackToTop covering the Save button", ""), ("Fix BackToTop covering a Save button", "")), Fit::Clear);
    }

    #[test]
    fn a_near_but_other_fault_is_not_taken_for_it() {
        assert_eq!(fit(("Fix the Save button on the ticket page", ""), ("Fix the Delete button on the ticket page", "")), Fit::Unclear);
        assert_eq!(fit(("Fix Save button in Ticket.tsx", ""), ("Fix Delete button in Ticket.tsx", "")), Fit::Unclear);
        assert_eq!(fit(("Fix BackToTop covering the Save button", ""), ("Fix BackToTop hiding the last card", "")), Fit::Unclear);
        assert_eq!(fit(("Add an automatic check for unlabelled buttons", ""), ("Add an automatic check for unsaved drafts", "")), Fit::Nothing);
        assert_eq!(fit(("Fix the export button", "In web/src/App.tsx."), ("Speed up the word list", "In web/src/App.tsx.")), Fit::Nothing);
    }

    #[test]
    fn checks_are_one_only_when_they_name_the_same_mistake() {
        let check = |name: &str| format!("{CHECK}{name}");
        let fits = |old: &str, new: &str| fit((old, ASKS), (new, ASKS));
        // Without a name nothing is known, not even that two are related.
        let (one, two) = (check(&format!("{UNNAMED} (KEY-12)")), check(&format!("{UNNAMED} (KEY-31)")));
        assert_eq!((fits(&one, &two), fits(&one, &one)), (Fit::Nothing, Fit::Nothing));
        assert_eq!(fits(&check("half typed dates lost on reload"), &check("half typed names lost on reload")), Fit::Unclear);
        assert_eq!(fits(&check("dates lost on reload"), &check("passwords in reload logs")), Fit::Nothing);
        assert_eq!(fits(&check("unlabelled export buttons"), &check("unlabelled export button")), Fit::Clear);
        assert_eq!(fits("Fix the unlabelled export button", &check("unlabelled export button")), Fit::Unclear);
        assert_eq!(fits(&check("unlabelled export button"), "Fix the unlabelled export button"), Fit::Unclear);
    }

    #[test]
    fn a_title_that_says_something_new_is_told_apart() {
        let old = Said::new("Fix the export button", "It does nothing on a phone.");
        assert!(!old.lacks(&Said::new("Fix export buttons on a phone", "")));
        assert!(old.lacks(&Said::new("Fix the export button by lamplight", "")));
    }
}
