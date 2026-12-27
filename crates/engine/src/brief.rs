//! Fills in the briefs. One pass: text from a person or a product is never read as a slot.
use domain::results::Criterion;
use std::fmt::Write;

pub const PLAN: &str = include_str!("../../../roles/plan.md");
pub const TICKETS: &str = include_str!("../../../roles/tickets.md");
pub const BUILD: &str = include_str!("../../../roles/build.md");
/// Added to the build brief of a product that is published as a Claude artifact.
pub const ARTIFACT: &str = "\n## This product is a Claude artifact\nThe finished pages are put into one page: one page, no server (nothing under /api/), no script that loads another script file, no files fetched while it runs, and nothing loaded from elsewhere.\n";
pub const REVIEW: &str = include_str!("../../../roles/review.md");
pub const DIAGNOSE: &str = include_str!("../../../roles/diagnose.md");
pub const SORT: &str = include_str!("../../../roles/sort.md");

pub fn fill(template: &str, slots: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 2000);
    let mut rest = template;
    while let Some(at) = rest.find("{{") {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find("}}") else { break };
        let name = &rest[at + 2..at + end];
        out.push_str(slots.iter().find(|(k, _)| *k == name).map_or("", |(_, v)| *v));
        rest = &rest[at + end + 2..];
    }
    out.push_str(rest);
    out
}

pub fn criteria(all: &[Criterion]) -> String {
    let mut o = String::new();
    for (i, c) in all.iter().enumerate() {
        let _ = match &c.run {
            Some(r) => writeln!(o, "{}. [{}] {} (`{r}`)", i + 1, c.kind, c.text),
            None => writeln!(o, "{}. [{}] {}", i + 1, c.kind, c.text),
        };
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_a_person_is_never_a_slot() {
        assert_eq!(fill("a {{x}} {{y}}", &[("x", "{{y}}"), ("y", "secret")]), "a {{y}} secret");
    }

    #[test]
    fn briefs_point_to_the_design_rules() {
        for b in [PLAN, TICKETS, BUILD, REVIEW] {
            assert!(b.contains("DESIGN.md"));
        }
        assert!(REVIEW.contains("weakens design/check.mjs"));
    }

    #[test]
    fn the_briefs_keep_the_map_true() {
        assert!(BUILD.contains("docs/map entries for what you touch"));
        assert!(BUILD.contains("update the map and CLAUDE.md's \"Learned here\""));
        assert!(REVIEW.contains("try what the docs/map entries"));
        assert!(DIAGNOSE.contains("two tries failed on the same assumption"));
        assert!(DIAGNOSE.contains("test it before proposing"));
    }

    #[test]
    fn a_new_product_starts_with_a_map_and_a_place_for_lessons() {
        let map = include_str!("../../../template/docs/map/README.md");
        for q in ["What is there?", "How does the person get to it?", "How to try it with Playwright?", "What easily goes wrong?"] {
            assert!(map.contains(q), "{q}");
        }
        let notes = include_str!("../../../template/CLAUDE.md");
        assert!(notes.contains("docs/map/README.md"));
        assert!(notes.contains("## Learned here"));
        assert!(notes.lines().count() <= 30);
    }

    #[test]
    fn every_brief_stays_short() {
        for (name, b) in [("plan", PLAN), ("tickets", TICKETS), ("build", BUILD), ("review", REVIEW), ("diagnose", DIAGNOSE), ("sort", SORT)] {
            assert!(b.len() <= 2600, "{name} has {} bytes", b.len());
        }
    }
}
