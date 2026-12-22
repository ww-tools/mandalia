//! What one key is: its path, its words, its type, its default and where it shows.
//!
//! A key is built only through `Def::settings`, `Def::place` or `Def::personal`, so a key
//! with no kind, no section or no words does not compile.

use serde_json::Value as Json;

/// What a key is for (spec 10 section 11.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A dial the engine offers. Part of the settings fingerprint.
    Settings,
    /// Differs from machine to machine by nature. Never part of the fingerprint.
    Place,
    /// A key of `personal.toml`. Never read by the engine, never fingerprinted.
    Personal,
}

impl Kind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Kind::Settings => "settings",
            Kind::Place => "place",
            Kind::Personal => "personal",
        }
    }
}

/// Where the key shows in the Settings view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Simple,
    Advanced,
}

impl Level {
    pub const fn as_str(self) -> &'static str {
        match self {
            Level::Simple => "simple",
            Level::Advanced => "advanced",
        }
    }
}

/// The sections of the Settings view (spec 11 section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Folders,
    AiProvider,
    Agents,
    CodeHost,
    Spending,
    Automation,
    Workers,
    Look,
    Modules,
    Backups,
}

impl Section {
    pub const ALL: [Section; 11] = [
        Section::General,
        Section::Folders,
        Section::AiProvider,
        Section::Agents,
        Section::CodeHost,
        Section::Spending,
        Section::Automation,
        Section::Workers,
        Section::Look,
        Section::Modules,
        Section::Backups,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Folders => "Folders",
            Section::AiProvider => "AI provider",
            Section::Agents => "Agents",
            Section::CodeHost => "Code host",
            Section::Spending => "Spending",
            Section::Automation => "Automation",
            Section::Workers => "Workers",
            Section::Look => "Look",
            Section::Modules => "Modules",
            Section::Backups => "Backups",
        }
    }
}

/// Whether the app can change the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    App,
    FileOnly(&'static str),
}

/// Whether the key must be stated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Optional,
    Required,
    /// Required, except on the `scripted` runtime account, which has no credentials.
    UnlessScripted,
}

/// The type of a key, with its range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ty {
    Int {
        min: i64,
        max: i64,
    },
    Bool,
    Text {
        min: usize,
        max: usize,
    },
    /// A name: lowercase letters, digits, `-` and `_`, starting with a letter.
    Id,
    OneOf(&'static [&'static str]),
    /// Currency units as the runtime reports them; kept as millionths.
    Money {
        max_units: i64,
    },
    Percent,
    Minutes {
        min: i64,
        max: i64,
    },
    /// A UTC time like `2027-01-10T00:00:00Z`.
    Timestamp,
    /// A list of short words. `choices` empty means any word.
    List {
        choices: &'static [&'static str],
        max_items: usize,
    },
    /// `secret:<name>`, `env:<NAME>` or `file:<path>`; never the value itself.
    Secret,
    /// `HH:MM`, or empty.
    TimeOfDay,
}

impl Ty {
    pub const fn name(&self) -> &'static str {
        match self {
            Ty::Int { .. } => "integer",
            Ty::Bool => "boolean",
            Ty::Text { .. } => "text",
            Ty::Id => "name",
            Ty::OneOf(_) => "one-of",
            Ty::Money { .. } => "money",
            Ty::Percent => "percent",
            Ty::Minutes { .. } => "minutes",
            Ty::Timestamp => "timestamp",
            Ty::List { .. } => "list",
            Ty::Secret => "secret-reference",
            Ty::TimeOfDay => "time-of-day",
        }
    }
}

/// A default value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum D {
    /// No default: the key is absent until someone sets it.
    None,
    Bool(bool),
    Int(i64),
    /// Whole currency units.
    Money(i64),
    Text(&'static str),
    List(&'static [&'static str]),
}

/// Millionths of a currency unit in one unit.
pub(crate) const MICROS: i64 = 1_000_000;

impl D {
    /// The default as a stored value; `None` when the key has no default.
    pub fn to_json(self) -> Option<Json> {
        match self {
            D::None => None,
            D::Bool(b) => Some(Json::Bool(b)),
            D::Int(n) => Some(Json::from(n)),
            D::Money(u) => Some(Json::from(u.saturating_mul(MICROS))),
            D::Text(s) => Some(Json::String(s.to_string())),
            D::List(l) => Some(Json::Array(
                l.iter().map(|s| Json::String((*s).to_string())).collect(),
            )),
        }
    }
}

/// The one definition of one key.
#[derive(Clone, Copy, Debug)]
pub struct Def {
    pub path: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub ty: Ty,
    pub default: D,
    pub need: Need,
    pub section: Section,
    pub level: Level,
    pub restart: bool,
    pub dangerous: Option<&'static str>,
    pub kind: Kind,
    pub edit: Edit,
}

impl Def {
    const fn new(
        kind: Kind,
        path: &'static str,
        label: &'static str,
        help: &'static str,
        ty: Ty,
        default: D,
        section: Section,
    ) -> Def {
        Def {
            path,
            label,
            help,
            ty,
            default,
            need: Need::Optional,
            section,
            level: Level::Simple,
            restart: false,
            dangerous: None,
            kind,
            edit: Edit::App,
        }
    }

    pub const fn settings(
        path: &'static str,
        label: &'static str,
        help: &'static str,
        ty: Ty,
        default: D,
        section: Section,
    ) -> Def {
        Def::new(Kind::Settings, path, label, help, ty, default, section)
    }

    pub const fn place(
        path: &'static str,
        label: &'static str,
        help: &'static str,
        ty: Ty,
        default: D,
        section: Section,
    ) -> Def {
        Def::new(Kind::Place, path, label, help, ty, default, section)
    }

    pub const fn personal(
        path: &'static str,
        label: &'static str,
        help: &'static str,
        ty: Ty,
        default: D,
    ) -> Def {
        Def::new(
            Kind::Personal,
            path,
            label,
            help,
            ty,
            default,
            Section::Look,
        )
    }

    pub(crate) const fn advanced(self) -> Def {
        Def {
            level: Level::Advanced,
            ..self
        }
    }

    pub const fn restart(self) -> Def {
        Def {
            restart: true,
            ..self
        }
    }

    pub(crate) const fn danger(self, consequence: &'static str) -> Def {
        Def {
            dangerous: Some(consequence),
            ..self
        }
    }

    pub const fn file_only(self, reason: &'static str) -> Def {
        Def {
            edit: Edit::FileOnly(reason),
            ..self
        }
    }

    pub const fn required(self) -> Def {
        Def {
            need: Need::Required,
            ..self
        }
    }

    pub(crate) const fn required_unless_scripted(self) -> Def {
        Def {
            need: Need::UnlessScripted,
            ..self
        }
    }

    /// The last segment of the path: the key as written in its table.
    pub fn key(&self) -> &'static str {
        self.path.rsplit('.').next().unwrap_or(self.path)
    }

    /// The table the key sits in (empty for a top-level key).
    pub fn table(&self) -> &'static str {
        self.path.rsplit_once('.').map_or("", |(t, _)| t)
    }
}

/// How a repeated block is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `[[name]]`, each element has an `id` field.
    Array,
    /// `[name.<id>]`, the table name is the id.
    Map,
}

/// A block that exists without being written.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub id: &'static str,
    pub set: &'static [(&'static str, D)],
}

/// A repeated block, defined per field.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub name: &'static str,
    pub form: Form,
    pub fields: &'static [Def],
    /// Each is added when no block of its id is written, so the scripted account, the local forge
    /// and the four efforts always exist.
    pub seed: &'static [Seed],
}

/// One part of a written file, in order.
#[derive(Clone, Copy, Debug)]
pub enum Part {
    /// A table of plain keys (`""` is the top of the file) and the comment above it.
    Table(&'static str, &'static str),
    /// A repeated block and the comment above it.
    Block(&'static str, &'static str),
}

/// A file's whole definition.
#[derive(Clone, Copy, Debug)]
pub struct Schema {
    pub defs: &'static [Def],
    pub blocks: &'static [Block],
    pub layout: &'static [Part],
}

/// What a path points at.
#[derive(Clone, Debug)]
pub enum Target {
    Scalar(&'static Def),
    Field {
        block: &'static Block,
        id: String,
        def: &'static Def,
    },
}

impl Schema {
    pub(crate) fn all_defs(&self) -> impl Iterator<Item = &'static Def> + use<> {
        let defs: &'static [Def] = self.defs;
        let blocks: &'static [Block] = self.blocks;
        defs.iter()
            .chain(blocks.iter().flat_map(|b| b.fields.iter()))
    }

    pub fn block(&self, name: &str) -> Option<&'static Block> {
        let blocks: &'static [Block] = self.blocks;
        blocks.iter().find(|b| b.name == name)
    }

    /// The definition for a path as the definitions write it (`runtime_account.model`).
    pub fn find(&self, path: &str) -> Option<&'static Def> {
        self.all_defs().find(|d| d.path == path)
    }

    /// A path as a person or the app writes it: a plain key (`limits.max_parallel`) or a key of one
    /// block (`runtime_account.main.model`, `profiles.small.model`).
    pub fn resolve(&self, path: &str) -> Option<Target> {
        let defs: &'static [Def] = self.defs;
        if let Some(d) = defs.iter().find(|d| d.path == path) {
            return Some(Target::Scalar(d));
        }
        let mut parts = path.split('.');
        let (name, id, key) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let block = self.block(name)?;
        let def = block.field(key)?;
        Some(Target::Field {
            block,
            id: id.to_string(),
            def,
        })
    }
}

impl Block {
    pub fn field(&self, key: &str) -> Option<&'static Def> {
        let fields: &'static [Def] = self.fields;
        fields.iter().find(|d| d.key() == key)
    }
}

/// A word list of one-of values with the enum that holds it, so the two cannot differ.
#[macro_export]
macro_rules! choices {
    ($(#[$m:meta])* $name:ident { $first:ident = $fs:literal $(, $v:ident = $s:literal)* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub enum $name {
            #[default]
            #[serde(rename = $fs)]
            $first,
            $(#[serde(rename = $s)] $v,)*
        }

        impl $name {
            /// Every value, as written in the file.
            pub const ALL: &'static [&'static str] = &[$fs $(, $s)*];

            /// The value as written in the file.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $name::$first => $fs,
                    $($name::$v => $s,)*
                }
            }
        }
    };
}
