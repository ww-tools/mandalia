//! A product's key: the letters in front of its ticket numbers, MAND in MAND-12.

/// Whether these letters may be a product's key.
pub fn is_key(key: &str) -> bool {
    (2..=3).contains(&key.len()) && key.chars().all(|c| c.is_ascii_uppercase())
}

/// The wanted key, or when that does not fit or `taken` has it, one from the letters of the name,
/// always the same way. `taken` answers for every key that is used now or ever was.
pub fn choose(wanted: &str, name: &str, taken: impl Fn(&str) -> bool) -> String {
    let free = |k: &str| is_key(k) && !taken(k);
    if free(wanted) {
        return wanted.to_owned();
    }
    let mut words: Vec<Vec<char>> = name.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).map(|w| w.to_ascii_uppercase().chars().collect()).collect();
    // A name of digits alone has no letters of its own.
    if words.is_empty() {
        words.push("PRODUCT".chars().collect());
    }
    let initials: String = words.iter().take(3).map(|w| w[0]).collect();
    let all: Vec<char> = words.concat();
    let first = all[0];
    // What is left without the vowels reads most like the name.
    let bones: Vec<char> = std::iter::once(first).chain(all[1..].iter().copied().filter(|c| !"AEIOU".contains(*c))).collect();
    let mut tries = vec![initials.clone(), initials.chars().take(2).collect()];
    for letters in [&bones, &all] {
        for i in 1..letters.len() {
            tries.extend(letters[i + 1..].iter().map(|c| String::from_iter([first, letters[i], *c])));
        }
    }
    tries.extend(all[1..].iter().map(|c| String::from_iter([first, *c])));
    // Every letter of the name is used up: its first one, then any.
    let any = || 'A'..='Z';
    let after = any().flat_map(|a| any().map(move |b| String::from_iter([first, a, b])));
    let at_all = any().flat_map(move |a| any().flat_map(move |b| any().map(move |c| String::from_iter([a, b, c]))));
    // 26 × 26 × 26 keys: more products than one computer ever holds.
    tries.into_iter().chain(after).chain(at_all).find(|k| free(k)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn pick(wanted: &str, name: &str, taken: &[&str]) -> String {
        choose(wanted, name, |k| taken.contains(&k))
    }

    #[test]
    fn a_key_is_two_or_three_capital_letters() {
        for good in ["AB", "ABC"] {
            assert!(is_key(good), "{good}");
        }
        for bad in ["", "A", "ABCD", "AB1", "ab", "ÄB"] {
            assert!(!is_key(bad), "{bad}");
        }
    }

    #[test]
    fn a_wanted_key_that_fits_and_is_free_stays() {
        assert_eq!(pick("PDF", "PDF Binder", &[]), "PDF");
    }

    #[test]
    fn a_key_that_is_too_long_or_has_a_digit_comes_from_the_name() {
        assert_eq!(pick("PAPER", "Paper Trail Notes", &[]), "PTN");
        assert_eq!(pick("RIFT2", "Recipes", &[]), "RCP");
    }

    #[test]
    fn a_taken_key_gets_other_letters_and_never_a_number() {
        assert_eq!(pick("REC", "Recipes", &["REC"]), "RCP");
        assert_eq!(pick("REC", "Recipes", &["REC", "RCP"]), "RCS");
        // What was ever used is asked about the same way as what is used now.
        assert_eq!(pick("RCP", "Recipes", &["RCP", "RCS"]), "RPS");
    }

    #[test]
    fn a_one_word_name_and_a_very_short_one() {
        assert_eq!(pick("", "Porodex", &[]), "PRD");
        assert_eq!(pick("", "Go", &[]), "GO");
        assert_eq!(pick("", "Go", &["GO"]), "GAA");
        assert_eq!(pick("", "X", &[]), "XAA");
    }

    #[test]
    fn a_name_of_digits_still_gets_letters() {
        let k = pick("2048", "2048", &[]);
        assert_eq!(k, "PRD");
        assert_ne!(pick("", "2048", &["PRD"]), "PRD");
        assert!(is_key(&pick("", "2048", &["PRD"])));
    }

    #[test]
    fn two_products_never_share_a_key() {
        let mut taken = HashSet::new();
        for _ in 0..800 {
            let k = choose("GO", "Go", |k| taken.contains(k));
            assert!(is_key(&k), "{k}");
            assert!(taken.insert(k));
        }
    }
}
