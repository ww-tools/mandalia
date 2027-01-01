//! One product using another: which may, and under what name it is reached.
use crate::ProductKind;
use std::collections::{BTreeMap, BTreeSet};

/// The variable under which a used product is reached: `nashor` is `NASHOR_URL`.
pub fn variable(slug: &str) -> String {
    format!("{}_URL", slug.to_uppercase().replace('-', "_"))
}

/// Whether `text` holds one of these as whole words, in any case.
pub fn names(text: &str, wanted: &[String]) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    let text = text.to_lowercase();
    wanted.iter().map(|w| w.to_lowercase()).any(|w| !w.is_empty() && text.match_indices(&w).any(|(at, _)| !text[..at].ends_with(part) && !text[at + w.len()..].starts_with(part)))
}

/// Why the product `slug` may not use `uses`, in words for a person. `all` holds every product
/// there is, by its short name, with the ones it uses itself.
pub fn refusal(slug: &str, kind: ProductKind, uses: &[String], all: &BTreeMap<String, Vec<String>>) -> Option<String> {
    if uses.is_empty() {
        return None;
    }
    if kind != ProductKind::App {
        let what = if kind == ProductKind::Artifact { "A Claude artifact" } else { "A website" };
        return Some(format!("{what} cannot use another product. Take \"uses\" out of mandalia.json."));
    }
    for used in uses {
        if used == slug {
            return Some(format!("The product {slug} cannot use itself."));
        }
        if !all.contains_key(used) {
            return Some(format!("There is no product called {used}, so it cannot be used."));
        }
        // A way from the used product back to this one.
        let (mut seen, mut ways) = (BTreeSet::new(), vec![vec![slug, used.as_str()]]);
        while let Some(way) = ways.pop() {
            let last = way.last().copied().unwrap_or(slug);
            for next in all.get(last).into_iter().flatten() {
                if next == slug {
                    return Some(format!("These products would use each other in a circle: {}, {slug}.", way.join(", ")));
                }
                if seen.insert(next.as_str()) {
                    ways.push([way.as_slice(), &[next.as_str()]].concat());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(of: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        of.iter().map(|(a, b)| ((*a).to_owned(), b.iter().map(|b| (*b).to_owned()).collect())).collect()
    }

    fn why(slug: &str, kind: ProductKind, uses: &[&str], of: &[(&str, &[&str])]) -> Option<String> {
        refusal(slug, kind, &uses.iter().map(|u| (*u).to_owned()).collect::<Vec<_>>(), &all(of))
    }

    #[test]
    fn a_product_cannot_use_unknown_ones_or_go_in_circles() {
        use ProductKind::{App, Artifact, Website};
        let three: &[(&str, &[&str])] = &[("rift", &[]), ("nashor", &["baron"]), ("baron", &[])];
        assert_eq!(why("rift", App, &["nashor", "baron"], three), None);
        assert_eq!(why("rift", App, &[], three), None);
        assert_eq!(why("rift", Website, &[], three), None);
        assert_eq!(why("rift", App, &["nobody"], three).unwrap(), "There is no product called nobody, so it cannot be used.");
        assert_eq!(why("rift", App, &["rift"], three).unwrap(), "The product rift cannot use itself.");
        for kind in [Artifact, Website] {
            assert!(why("rift", kind, &["nashor"], three).unwrap().contains("cannot use another product"));
        }
        assert_eq!(why("baron", App, &["nashor"], three).unwrap(), "These products would use each other in a circle: baron, nashor, baron.");
        let longer: &[(&str, &[&str])] = &[("a", &[]), ("b", &["c"]), ("c", &["d"]), ("d", &["a"])];
        assert_eq!(why("a", App, &["b"], longer).unwrap(), "These products would use each other in a circle: a, b, c, d, a.");
        // A circle among others, which this product is no part of, ends the search all the same.
        let beside: &[(&str, &[&str])] = &[("a", &[]), ("b", &["c"]), ("c", &["b"])];
        assert_eq!(why("a", App, &["b"], beside), None);
    }

    #[test]
    fn a_product_is_named_only_by_whole_words() {
        let nashor = ["nash".to_owned(), "NASH_URL".to_owned(), "Small Nashor".to_owned()];
        for text in ["Ask nash.", "Read `NASH_URL`", "with small nashor, please", "(Nash)"] {
            assert!(names(text, &nashor), "{text}");
        }
        for text in ["Nashor", "nash-study", "MY_NASH_URL", "Small Nashorn", ""] {
            assert!(!names(text, &nashor), "{text}");
        }
    }

    #[test]
    fn the_variable_is_named_after_the_product() {
        assert_eq!(variable("nashor"), "NASHOR_URL");
        assert_eq!(variable("rift-study-2"), "RIFT_STUDY_2_URL");
    }
}
