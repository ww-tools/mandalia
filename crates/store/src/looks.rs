//! The themes of the Petal built into the program, read from its package's `ui/look.js`.
use crate::Settings;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

pub struct Choice {
    pub all: Vec<String>,
    pub usual: String,
}

pub struct Looks {
    pub colors: Choice,
    pub typefaces: Choice,
    pub text_size: Choice,
}

/// The tests read this very text, so a Petal that cannot be read is never built into a release.
#[allow(clippy::expect_used)]
pub static LOOKS: LazyLock<Looks> = LazyLock::new(|| read(include_str!("../../../web/node_modules/petal/ui/look.js")).expect("Petal's ui/look.js could not be understood"));

/// None unless all three groups were read whole, each with its usual one among them.
pub fn read(text: &str) -> Option<Looks> {
    let all: HashMap<String, HashMap<String, String>> = serde_json::from_value(object(text, "lookChoices")?).ok()?;
    let usual = object(text, "usual")?;
    let choice = |name: &str| {
        let all: Vec<String> = all.get(name)?.keys().cloned().collect();
        let usual = usual.get(name)?.as_str()?.to_string();
        all.contains(&usual).then_some(Choice { all, usual })
    };
    Some(Looks { colors: choice("colors")?, typefaces: choice("type")?, text_size: choice("size")? })
}

/// The object given to `const <name>`, made into JSON: keys quoted, without comments and last commas.
/// Anything JSON has no form for stays as it is, so that the whole is refused and no part of it is lost.
fn object(text: &str, name: &str) -> Option<Value> {
    let (_, mut rest) = text.split_once(&format!("const {name}"))?.1.split_once('=')?;
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (mut json, mut depth) = (String::new(), 0);
    loop {
        rest = rest.trim_start();
        let first = rest.chars().next()?;
        let length = match first {
            '"' => rest[1..].find('"')? + 2,
            '/' if rest.starts_with("//") => rest.find('\n')?,
            '/' if rest.starts_with("/*") => rest.find("*/")? + 2,
            c if word(c) => rest.find(|c| !word(c))?,
            c => c.len_utf8(),
        };
        let (token, after) = rest.split_at(length);
        rest = after;
        if token.starts_with("//") || token.starts_with("/*") {
            continue;
        }
        if token == "}" && json.ends_with(',') {
            json.pop();
        }
        depth += i32::from(token == "{") - i32::from(token == "}");
        if word(first) && after.trim_start().starts_with(':') {
            json += &format!("\"{token}\"");
        } else {
            json += token;
        }
        if depth <= 0 {
            return serde_json::from_str(&json).ok();
        }
    }
}

impl Settings {
    /// A theme that Petal no longer has becomes its usual one, each by itself.
    pub fn keep_to(&mut self, petal: &Looks) {
        for (chosen, choice) in [(&mut self.colors, &petal.colors), (&mut self.typefaces, &petal.typefaces), (&mut self.text_size, &petal.text_size)] {
            if !choice.all.contains(chosen) {
                chosen.clone_from(&choice.usual);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const TOKENS: &str = include_str!("../../../web/node_modules/petal/tokens.css");
    /// Both ways of writing a key, a group on one line and one on several.
    const MADE_UP: &str = r#"
export const lookChoices = {
  colors: { "night-and-day": "Night and day", moss: "Moss" }, // a comment with a } and a "
  type: {
    /* another */
    plain: "Plain: the { simple } one",
    "fancy-one": "Fancy",
  },
  size: { tiny: "Tiny", huge: "Huge" },
} as const;

const usual: Look = { colors: "moss", type: "fancy-one", size: "huge", still: false };
"#;

    fn chosen(colors: &str, typefaces: &str, text_size: &str) -> Settings {
        Settings { colors: colors.into(), typefaces: typefaces.into(), text_size: text_size.into(), ..Settings::default() }
    }

    /// The values tokens.css has a rule for.
    fn named(attribute: &str) -> BTreeSet<String> {
        TOKENS.split(&format!("[{attribute}=\"")).skip(1).filter_map(|s| Some(s.split_once('"')?.0.to_string())).collect()
    }

    #[test]
    fn every_theme_of_petal_is_accepted() {
        for (attribute, choice) in [("data-colors", &LOOKS.colors), ("data-type", &LOOKS.typefaces), ("data-size", &LOOKS.text_size)] {
            let mut styled = named(attribute);
            // The usual colors and typeface have no rule of their own.
            styled.insert(choice.usual.clone());
            // This stops the check before the browser tests run, so it names the theme itself.
            let bare: Vec<_> = choice.all.iter().filter(|c| !styled.contains(*c)).collect();
            assert!(bare.is_empty(), "{bare:?}: in lookChoices, but tokens.css has nothing for {attribute}");
            assert_eq!(choice.all.iter().cloned().collect::<BTreeSet<_>>(), styled, "{attribute}");
        }
        for colors in &LOOKS.colors.all {
            for typefaces in &LOOKS.typefaces.all {
                for text_size in &LOOKS.text_size.all {
                    assert_eq!(chosen(colors, typefaces, text_size).check(&LOOKS), Ok(()));
                }
            }
        }
    }

    #[test]
    fn a_theme_new_in_petal_is_accepted_without_a_list() {
        let petal = read(MADE_UP).unwrap();
        assert_eq!(chosen("night-and-day", "plain", "tiny").check(&petal), Ok(()));
        assert_eq!(chosen("plum", "plain", "tiny").check(&petal), Err("plum is not one of the choices for colors.".into()));
        assert_eq!(chosen("moss", "averia", "tiny").check(&petal), Err("averia is not one of the choices for typefaces.".into()));
        assert_eq!(chosen("moss", "plain", "large").check(&petal), Err("large is not one of the choices for text size.".into()));
    }

    #[test]
    fn a_chosen_theme_that_is_gone_becomes_the_usual_one() {
        let petal = read(MADE_UP).unwrap();
        let saved = Settings { person_name: "Ada".into(), light: "lamplight".into(), still: true, ..chosen("night-and-day", "plain", "tiny") };
        for (gone, then) in [
            (Settings { colors: "gone".into(), ..saved.clone() }, Settings { colors: "moss".into(), ..saved.clone() }),
            (Settings { typefaces: "gone".into(), ..saved.clone() }, Settings { typefaces: "fancy-one".into(), ..saved.clone() }),
            (Settings { text_size: "gone".into(), ..saved.clone() }, Settings { text_size: "huge".into(), ..saved.clone() }),
            (saved.clone(), saved.clone()),
        ] {
            let mut now = gone;
            now.keep_to(&petal);
            assert_eq!(now, then);
        }
    }

    #[test]
    fn a_petal_that_cannot_be_understood_gives_no_list() {
        for (from, to) in [
            ("lookChoices", "choices"),
            ("const usual", "const other"),
            ("moss: \"Moss\"", "...more"),
            ("moss: \"Moss\"", "moss"),
            ("moss: \"Moss\"", "[moss]: \"Moss\""),
            ("moss: \"Moss\"", "moss: 'Moss'"),
            ("{ tiny: \"Tiny\", huge: \"Huge\" }", "sizes"),
            ("{ tiny: \"Tiny\", huge: \"Huge\" }", "{}"),
            ("colors: \"moss\"", "colors: \"gone\""),
            ("} as const;", ""),
        ] {
            assert!(MADE_UP.contains(from));
            assert!(read(&MADE_UP.replace(from, to)).is_none(), "{to}");
        }
    }
}
