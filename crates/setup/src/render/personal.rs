//! `personal.toml` from the answers (3.7). Never read by the engine, never in
//! the fingerprint. The name goes here and nowhere else.

use crate::model::Answers;
use config::Personal;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The four choices of the Look step that can change from run to run. The name
/// is not among them: it is written when the file is made and never again by
/// setup, so there is nothing of it to remember.
pub type Look = BTreeMap<String, String>;

pub fn look_of(answers: &Answers) -> Look {
    let look = &answers.look;
    BTreeMap::from([
        ("look.colours".to_string(), look.colours.clone()),
        ("look.light".to_string(), look.light.clone()),
        ("look.text_size".to_string(), look.text_size.clone()),
        ("look.typefaces".to_string(), look.typefaces.clone()),
    ])
}

/// The whole file, from the defaults and the answers.
pub fn render_personal(answers: &Answers) -> Result<Personal, String> {
    let mut value = serde_json::to_value(Personal::defaults()).map_err(|e| e.to_string())?;
    let put = |value: &mut Value, group: &str, key: &str, new: Value| {
        if let Some(slot) = value.get_mut(group).and_then(|g| g.get_mut(key)) {
            *slot = new;
        }
    };
    put(&mut value, "you", "name", json!(answers.look.name));
    for (path, text) in look_of(answers) {
        if let Some(key) = path.strip_prefix("look.") {
            put(&mut value, "look", key, json!(text));
        }
    }
    serde_json::from_value(value).map_err(|_| "the look answers are not valid".to_string())
}

/// The text of `personal.toml` for a first write, read back before it is returned.
pub fn render_personal_text(answers: &Answers) -> Result<String, String> {
    let text = render_personal(answers)?.render();
    let parsed = Personal::parse(&text);
    if parsed.problems.is_empty() {
        Ok(text)
    } else {
        Err("the look answers are not valid".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_answers_render_the_default_file() {
        let answers = Answers::default();
        assert_eq!(render_personal(&answers).unwrap(), Personal::defaults());
        assert_eq!(
            render_personal_text(&answers).unwrap(),
            Personal::defaults().render()
        );
    }

    #[test]
    fn the_answers_reach_their_keys_and_the_name_only_its_own() {
        let mut answers = Answers::default();
        answers.look.name = "Wren".to_string();
        answers.look.colours = "plum-and-blush".to_string();
        answers.look.light = "lamplight".to_string();
        answers.look.typefaces = "round".to_string();
        answers.look.text_size = "large".to_string();
        let text = render_personal_text(&answers).unwrap();
        let parsed = Personal::parse(&text).personal;
        assert_eq!(parsed.you.name, "Wren");
        assert_eq!(parsed.look.colours, "plum-and-blush");
        assert_eq!(parsed.look.light.as_str(), "lamplight");
        assert_eq!(parsed.look.typefaces.as_str(), "round");
        assert_eq!(parsed.look.text_size.as_str(), "large");
        assert_eq!(text.matches("Wren").count(), 1);
        assert!(!look_of(&answers).values().any(|v| v.contains("Wren")));
    }
}
