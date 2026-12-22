//! `personal.toml`: what a person chooses for themself and nothing that changes the work.
//!
//! The engine never reads it, no brief is built from it and it is not part of the settings
//! fingerprint. Nothing in this file is reachable from `canonical_settings` or `fingerprint`:
//! those read `Config` only. There is no key for the mark; the peony is the logo (A28).

use crate::choices;
use crate::def::{D, Def, Part, Schema, Ty};
use crate::keys::SCHEMA_VERSION;
use crate::parse::{Issue, Problem, Warning, fill, read_table, typed};
use crate::patch::{Change, apply_changes};
use crate::render::render_json;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

choices!(
    /// Which light to use.
    Light { System = "system", Day = "day", Lamplight = "lamplight" }
);
choices!(
    /// The pair of typefaces.
    Typefaces { Averia = "averia", Alegreya = "alegreya", Clear = "clear", Round = "round", System = "system" }
);
choices!(
    /// The size of the words.
    TextSize { Regular = "regular", Small = "small", Large = "large", Largest = "largest" }
);
choices!(
    /// How much fits on a screen.
    Rows { Roomy = "roomy", Compact = "compact" }
);
choices!(
    /// Whether things move.
    Movement { System = "system", Still = "still" }
);
choices!(
    /// Contrast of the colour set.
    Contrast { Usual = "usual", Stronger = "stronger" }
);
choices!(
    /// What happens when something needs the person.
    WhenNeeded { Notice = "notice", None = "none", Sound = "sound", Both = "both" }
);
choices!(
    /// How much Activity says.
    Detail { Plain = "plain", WithCommands = "with-commands" }
);
choices!(
    /// What opens first.
    Landing { AllProjects = "all-projects", LastProject = "last-project" }
);
choices!(
    /// The clock.
    Clock { System = "system", Twelve = "12", TwentyFour = "24" }
);
choices!(
    /// The first day of the week.
    WeekStarts { System = "system", Monday = "monday", Sunday = "sunday", Saturday = "saturday" }
);
choices!(
    /// How a date is written.
    DateFormat { System = "system", DayMonthYear = "day-month-year", MonthDayYear = "month-day-year", YearMonthDay = "year-month-day" }
);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct You {
    pub name: String,
    pub greeting: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub colours: String,
    pub light: Light,
    pub typefaces: Typefaces,
    pub text_size: TextSize,
    pub rows: Rows,
    pub movement: Movement,
    pub contrast: Contrast,
    pub paper_grain: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub when_needed: WhenNeeded,
    pub quiet_from: String,
    pub quiet_until: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub detail: Detail,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub landing: Landing,
    pub activity_shown: bool,
    pub hidden_views: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Formats {
    pub clock: Clock,
    pub week_starts: WeekStarts,
    pub date: DateFormat,
    pub currency_sign: String,
}

/// The whole of `personal.toml`, with every default filled in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Personal {
    pub schema: u32,
    pub you: You,
    pub look: Look,
    pub notice: Notice,
    pub activity: Activity,
    pub home: Home,
    pub formats: Formats,
}

const NO_LIST: &[&str] = &[];

pub static PERSONAL_KEYS: &[Def] = &[
    Def::personal("schema", "File format version", "The version of this file's layout. mandalia writes it; a file from a newer version is refused.", Ty::Int { min: 1, max: SCHEMA_VERSION }, D::Int(SCHEMA_VERSION))
        .advanced()
        .file_only("The layout version is written by mandalia itself."),
    Def::personal("you.name", "What mandalia calls you", "Used only to greet you. It may be empty and is never sent anywhere.", Ty::Text { min: 0, max: 40 }, D::Text("")),
    Def::personal("you.greeting", "Greet me", "Whether mandalia says hello when you open it.", Ty::Bool, D::Bool(true)),
    Def::personal("look.colours", "Colours", "A built-in colour set, or the name of a theme pack you added.", Ty::Id, D::Text("pink-and-cream")),
    Def::personal("look.light", "Light", "Follow your computer, always by day, or always by lamplight.", Ty::OneOf(Light::ALL), D::Text(Light::System.as_str())),
    Def::personal("look.typefaces", "Typefaces", "The pair of typefaces used for headings and text.", Ty::OneOf(Typefaces::ALL), D::Text(Typefaces::Averia.as_str())),
    Def::personal("look.text_size", "Size of the words", "How big the words are. Everything else is laid out from this size.", Ty::OneOf(TextSize::ALL), D::Text(TextSize::Regular.as_str())),
    Def::personal("look.rows", "Rows", "How much fits on a screen: roomy rows or compact ones.", Ty::OneOf(Rows::ALL), D::Text(Rows::Roomy.as_str())),
    Def::personal("look.movement", "Movement", "Follow your computer, or keep everything still.", Ty::OneOf(Movement::ALL), D::Text(Movement::System.as_str())),
    Def::personal("look.contrast", "Contrast", "A stronger-contrast version of the chosen colour set.", Ty::OneOf(Contrast::ALL), D::Text(Contrast::Usual.as_str())),
    Def::personal("look.paper_grain", "Paper grain", "A faint paper texture behind the pages.", Ty::Bool, D::Bool(true)),
    Def::personal("notice.when_needed", "When something needs you", "Nothing, a notice from the system, a soft sound, or both. The shell shows it; nothing is sent outward.", Ty::OneOf(WhenNeeded::ALL), D::Text(WhenNeeded::Notice.as_str())),
    Def::personal("notice.quiet_from", "Quiet hours begin", "From this time of day no notice or sound is made, like 22:00. Empty means no quiet hours.", Ty::TimeOfDay, D::Text("")),
    Def::personal("notice.quiet_until", "Quiet hours end", "Until this time of day no notice or sound is made, like 07:00.", Ty::TimeOfDay, D::Text("")),
    Def::personal("activity.detail", "How much Activity says", "Plain sentences only, or also the commands that were run.", Ty::OneOf(Detail::ALL), D::Text(Detail::Plain.as_str())),
    Def::personal("home.landing", "What opens first", "All projects, or the project you used last.", Ty::OneOf(Landing::ALL), D::Text(Landing::AllProjects.as_str())),
    Def::personal("home.activity_shown", "Show Activity on Home", "Whether the Activity list is shown on the first page.", Ty::Bool, D::Bool(true)),
    Def::personal("home.hidden_views", "Views left out of the menu", "Pages you do not want in the menu.", Ty::List { choices: NO_LIST, max_items: 20 }, D::List(&[])),
    Def::personal("formats.clock", "Clock", "Twelve or twenty-four hours, or your computer's own.", Ty::OneOf(Clock::ALL), D::Text(Clock::System.as_str())),
    Def::personal("formats.week_starts", "First day of the week", "Which day weeks start on, or your computer's own.", Ty::OneOf(WeekStarts::ALL), D::Text(WeekStarts::System.as_str())),
    Def::personal("formats.date", "How a date is written", "The order of day, month and year, or your computer's own.", Ty::OneOf(DateFormat::ALL), D::Text(DateFormat::System.as_str())),
    Def::personal("formats.currency_sign", "Currency sign", "The sign shown beside spending, or `system` for your computer's own.", Ty::Text { min: 1, max: 8 }, D::Text("system")),
];

pub(crate) static PERSONAL_LAYOUT: &[Part] = &[
    Part::Table("", "The version of this file's layout."),
    Part::Table("you", "What mandalia calls you. Never sent anywhere."),
    Part::Table("look", "Colours, light, typefaces and sizes."),
    Part::Table(
        "notice",
        "When something needs you, and quiet hours. The shell shows notices; nothing is sent outward.",
    ),
    Part::Table("activity", "How much the Activity page says."),
    Part::Table("home", "What opens first."),
    Part::Table(
        "formats",
        "Clock, calendar and money; `system` takes the computer's own.",
    ),
];

pub static PERSONAL: Schema = Schema {
    defs: PERSONAL_KEYS,
    blocks: &[],
    layout: PERSONAL_LAYOUT,
};

/// The result of reading `personal.toml`.
#[derive(Clone, Debug)]
pub struct ParsedPersonal {
    pub personal: Personal,
    pub warnings: Vec<Warning>,
    pub problems: Vec<Problem>,
}

impl Personal {
    /// Read `personal.toml`. A missing file is the empty text, which is valid.
    pub fn parse(text: &str) -> ParsedPersonal {
        let table = match read_table(text) {
            Ok(t) => t,
            Err(problem) => {
                let mut problems = vec![problem];
                let personal =
                    typed::<Personal>(fill(&PERSONAL, &toml::Table::new()).json, &mut problems);
                return ParsedPersonal {
                    personal,
                    warnings: Vec::new(),
                    problems,
                };
            }
        };
        let filled = fill(&PERSONAL, &table);
        let mut problems = filled.problems;
        let personal = typed::<Personal>(filled.json, &mut problems);
        ParsedPersonal {
            personal,
            warnings: filled.warnings,
            problems,
        }
    }

    pub fn defaults() -> Personal {
        Personal::parse("").personal
    }

    fn to_json(&self) -> Json {
        serde_json::to_value(self).unwrap_or(Json::Null)
    }

    /// A whole file, deterministically.
    pub fn render(&self) -> String {
        render_json(&PERSONAL, &self.to_json())
    }

    /// Change keys in place, keeping comments and order; the whole result is validated.
    pub fn patch(current_text: &str, changes: &[Change]) -> Result<String, Vec<Issue>> {
        let text = apply_changes(&PERSONAL, current_text, changes)?;
        let parsed = Personal::parse(&text);
        if parsed.problems.is_empty() {
            Ok(text)
        } else {
            Err(parsed.problems)
        }
    }

    /// Every key with every field, for the Look section of the Settings view.
    pub fn schema_json() -> Json {
        crate::docs::schema_json_of(&PERSONAL)
    }

    /// What a key does.
    pub fn explain(key: &str) -> String {
        crate::docs::explain_in(&PERSONAL, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::Kind;

    #[test]
    fn a_missing_file_is_valid_and_gives_the_defaults() {
        let p = Personal::parse("");
        assert_eq!(p.problems, vec![]);
        assert_eq!(p.warnings, vec![]);
        assert!(p.personal.you.greeting);
        assert_eq!(p.personal.look.colours, "pink-and-cream");
        assert_eq!(p.personal.look.typefaces, Typefaces::Averia);
        assert_eq!(p.personal.formats.clock, Clock::System);
        assert_eq!(p.personal.notice.when_needed, WhenNeeded::Notice);
    }

    #[test]
    fn every_key_is_personal_and_has_a_default() {
        for d in PERSONAL_KEYS {
            assert_eq!(d.kind, Kind::Personal, "{}", d.path);
            assert!(
                d.default != D::None,
                "{} has no default, so a missing file would not be valid",
                d.path
            );
        }
    }

    #[test]
    fn there_is_no_key_for_the_mark() {
        for d in PERSONAL_KEYS {
            let words = format!("{} {} {}", d.path, d.label, d.help).to_lowercase();
            assert!(
                !words.contains("peony") && !words.contains("logo") && !words.contains("mark"),
                "{}",
                d.path
            );
        }
        assert!(
            Personal::parse("[look]\nmark = \"rose\"\n")
                .warnings
                .iter()
                .any(|w| w.path == "look.mark")
        );
    }

    #[test]
    fn render_then_parse_gives_the_same_values_and_is_stable() {
        let mut p = Personal::defaults();
        p.you.name = "Wren".into();
        p.look.text_size = TextSize::Large;
        p.home.hidden_views = vec!["spending".into()];
        p.notice.quiet_from = "22:00".into();
        let text = p.render();
        let back = Personal::parse(&text);
        assert_eq!(back.problems, vec![]);
        assert_eq!(back.personal, p);
        assert_eq!(back.personal.render(), text);
    }

    #[test]
    fn patch_keeps_comments_and_changes_only_the_asked_key() {
        let text = "schema = 1\n\n# my own note\n[look]\ncolours = \"pink-and-cream\" # the default\nlight = \"day\"\n";
        let new = Personal::patch(
            text,
            &[Change::Set {
                path: "look.colours".into(),
                value: Json::from("sage-and-cream"),
            }],
        )
        .unwrap();
        assert_eq!(
            new,
            text.replace("\"pink-and-cream\"", "\"sage-and-cream\"")
        );
        let new = Personal::patch(
            &new,
            &[Change::Set {
                path: "you.name".into(),
                value: Json::from("Wren"),
            }],
        )
        .unwrap();
        assert!(new.contains("# my own note") && new.contains("[you]\nname = \"Wren\""));
    }

    #[test]
    fn patch_reports_every_problem_and_writes_nothing() {
        let text = "[look]\nlight = \"day\"\n";
        let err = Personal::patch(
            text,
            &[
                Change::Set {
                    path: "look.light".into(),
                    value: Json::from("dusk"),
                },
                Change::Set {
                    path: "notice.quiet_from".into(),
                    value: Json::from("25:00"),
                },
                Change::Set {
                    path: "look.nope".into(),
                    value: Json::from(1),
                },
            ],
        )
        .unwrap_err();
        let paths: Vec<_> = err.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, vec!["look.light", "notice.quiet_from", "look.nope"]);
    }

    #[test]
    fn schema_json_lists_every_key() {
        let j = Personal::schema_json();
        let keys = j["keys"].as_array().unwrap();
        assert_eq!(keys.len(), PERSONAL_KEYS.len());
        assert!(
            keys.iter()
                .all(|k| k["section"] == "Look" && k["kind"] == "personal")
        );
    }
}
