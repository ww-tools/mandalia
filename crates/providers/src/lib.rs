//! What each adapter offers: the ways to sign in, how each is tested, where it
//! is revoked, the program it needs and how its models are ranked. One TOML file
//! per adapter in `data/`; nothing else holds a vendor's facts.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod load;

use serde::Serialize;

/// Which part of the product an adapter serves.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum OptionKind {
    /// An AI account.
    #[default]
    Runtime,
    /// A code host.
    Forge,
}

impl OptionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OptionKind::Runtime => "runtime",
            OptionKind::Forge => "forge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    ApiKey,
    Subscription,
    Cloud,
    App,
    Token,
    /// Nothing to sign in to: the option is always on.
    None,
}

impl Mode {
    const ALL: [(Mode, &'static str); 6] = [
        (Mode::ApiKey, "api_key"),
        (Mode::Subscription, "subscription"),
        (Mode::Cloud, "cloud"),
        (Mode::App, "app"),
        (Mode::Token, "token"),
        (Mode::None, "none"),
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::ApiKey => "api_key",
            Mode::Subscription => "subscription",
            Mode::Cloud => "cloud",
            Mode::App => "app",
            Mode::Token => "token",
            Mode::None => "none",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SecretField {
    /// The settings key that holds the reference, and the last part of the secret's name.
    pub name: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Login {
    /// The person pastes the named values.
    Secret { fields: Vec<SecretField> },
    /// The vendor program's own sign-in, run with a terminal.
    InteractiveCommand { argv: Vec<String> },
    /// An address to open and a code to type there.
    BrowserCode { start_url: String },
}

/// How a credential is proven to work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// One read-only request with the credential in a header.
    Http {
        url: String,
        auth_header: String,
        auth_prefix: String,
        headers: Vec<[String; 2]>,
        /// Where the answer names the account, as a JSON pointer.
        identity_pointer: String,
        /// Where the answer lists what the credential can use.
        list_pointer: String,
        list_key: String,
        /// A response header that lists the credential's permissions.
        scopes_header: String,
    },
    /// The program is asked whether it is signed in.
    Program { argv: Vec<String> },
    /// Nothing to prove.
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RevokeHint {
    /// Where to revoke it. Empty only for an option that signs in to nothing.
    pub page: String,
    pub menu_path: String,
}

impl RevokeHint {
    /// The hint as one line.
    pub fn sentence(&self) -> String {
        if self.page.is_empty() {
            self.menu_path.clone()
        } else {
            format!("{}: {}", self.menu_path, self.page)
        }
    }
}

/// How the end date of a credential is learned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Expiry {
    #[serde(rename = "from_probe")]
    FromProbe,
    #[serde(rename = "ask")]
    Ask,
    #[serde(rename = "none")]
    None,
}

impl Expiry {
    pub fn sentence(self) -> &'static str {
        match self {
            Expiry::FromProbe => "The test of the account says when it ends.",
            Expiry::Ask => "Set when it was made, if at all. The provider's page shows it.",
            Expiry::None => "No end date.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Terms {
    /// A paragraph shown before the person accepts. Empty: nothing to accept here.
    pub note: String,
    pub link: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuthOption {
    pub id: String,
    pub adapter: String,
    pub kind: OptionKind,
    pub provider: String,
    pub mode: Mode,
    pub label: String,
    pub summary: String,
    pub how_to: String,
    pub recommended: bool,
    /// Why it cannot be chosen yet, in plain words. Absent: it can.
    pub not_yet: Option<String>,
    pub terms: Option<Terms>,
    pub login: Login,
    #[serde(skip)]
    pub probe: Probe,
    /// What the test does, in plain words.
    pub probe_says: String,
    pub revoke_hint: RevokeHint,
    pub expiry: Expiry,
    /// The only hosts a step needs for this account.
    pub hosts: Vec<String>,
    /// The variable the adapter sets for the program. Empty: none.
    pub env: String,
    /// How the secret values of this option begin, so that logs can be cleared of them.
    pub token_shapes: Vec<String>,
    /// How many steps may run on one account at once. Absent: no limit of its own.
    pub parallel: Option<u32>,
}

impl AuthOption {
    /// True for an option nobody adds: it is there from the start.
    pub fn always_on(&self) -> bool {
        self.mode == Mode::None
    }

    /// The note that has to be accepted before the option is added.
    pub fn terms_note(&self) -> &str {
        self.terms.as_ref().map_or("", |t| t.note.as_str())
    }

    /// The one value the person pastes, if signing in is pasting a value.
    pub fn secret_field(&self) -> Option<&SecretField> {
        match &self.login {
            Login::Secret { fields } => fields.first(),
            Login::InteractiveCommand { .. } | Login::BrowserCode { .. } => None,
        }
    }
}

/// The folder below a data root that holds the installed programs.
pub const PROGRAMS_FOLDER: &str = "programs";

/// The name a program row gives this computer's processor. The steps run in Linux
/// containers, so the system is always Linux.
pub fn platform_here() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "linux-arm64"
    } else {
        "linux-x64"
    }
}

/// One downloadable copy of a program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Platform {
    pub id: String,
    pub url: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

/// A program a runtime needs, installed on the person's computer at this exact version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Program {
    pub name: String,
    pub version: String,
    pub terms_link: String,
    pub checked: String,
    pub platforms: Vec<Platform>,
}

/// A copy that may be fetched: everything needed to check it is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedCopy<'a> {
    pub url: &'a str,
    pub size: u64,
    pub sha256: &'a str,
}

impl Program {
    /// The folder of this version below a data root, parts joined by `/`.
    pub fn folder(&self) -> String {
        format!("{PROGRAMS_FOLDER}/{}/{}", self.name, self.version)
    }

    /// The name the file has in that folder: the last part of its address.
    pub fn file_name(url: &str) -> &str {
        url.rsplit('/').next().unwrap_or(url)
    }

    /// What the person's agreement to its terms is recorded under.
    pub fn terms_item(&self) -> String {
        format!("{}.program", self.name)
    }

    /// The only way to what an installer may fetch. A row without its size and
    /// checksum gives the sentence the person is told instead.
    pub fn checked_copy(&self, platform: &str) -> Result<CheckedCopy<'_>, String> {
        let row = self.platforms.iter().find(|p| p.id == platform);
        match row.map(|p| (p, p.size, p.sha256.as_deref())) {
            Some((p, Some(size), Some(sha256))) => Ok(CheckedCopy {
                url: &p.url,
                size,
                sha256,
            }),
            Some(_) | None => Err(format!(
                "This release does not name a checked copy of {} {} for this computer, so it cannot be installed.",
                self.name, self.version
            )),
        }
    }
}

/// For each effort, the words looked for in a model's name, best first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ranking {
    pub small: Vec<String>,
    pub standard: Vec<String>,
    pub large: Vec<String>,
    pub reviewer: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Proposal {
    pub small: Option<String>,
    pub standard: Option<String>,
    pub large: Option<String>,
    pub reviewer: Option<String>,
    /// Said when nothing at all is proposed.
    pub nothing: Option<String>,
}

/// A model name's version numbers, then its date: what "newest" means.
fn newness(model: &str) -> (Vec<u64>, u64) {
    let (mut version, mut date) = (Vec::new(), 0);
    for digits in model.split(|c: char| !c.is_ascii_digit()) {
        let Ok(number) = digits.parse::<u64>() else {
            continue;
        };
        if digits.len() >= 6 {
            date = number;
        } else {
            version.push(number);
        }
    }
    (version, date)
}

fn best(words: &[String], models: &[String]) -> Option<String> {
    words.iter().find_map(|word| {
        models
            .iter()
            .filter(|m| m.split(['-', '.', '_', '/', ':']).any(|part| part == word))
            .max_by_key(|m| (newness(m), m.as_str()))
            .cloned()
    })
}

/// Everything one adapter's file declares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Adapter {
    pub adapter: String,
    pub kind: OptionKind,
    /// The day the vendor facts were last read.
    pub checked: String,
    /// Things a page should say this version does not offer.
    pub notes: Vec<String>,
    pub program: Option<Program>,
    pub models: Option<Ranking>,
    pub options: Vec<AuthOption>,
}

impl Adapter {
    /// Puts forward a model for each effort from the names an account lists.
    pub fn propose(&self, models: &[String]) -> Proposal {
        let mut out = self
            .models
            .as_ref()
            .map_or_else(Proposal::default, |r| Proposal {
                small: best(&r.small, models),
                standard: best(&r.standard, models),
                large: best(&r.large, models),
                reviewer: best(&r.reviewer, models),
                nothing: None,
            });
        if out == Proposal::default() {
            out.nothing = Some(
                "No model is proposed: none of the models this account lists is one that is known here. Choose one in Settings."
                    .to_string(),
            );
        }
        out
    }
}

/// The files of this release.
const RELEASE: [(&str, &str); 4] = [
    ("claude-code.toml", include_str!("../data/claude-code.toml")),
    ("scripted.toml", include_str!("../data/scripted.toml")),
    ("local.toml", include_str!("../data/local.toml")),
    ("github.toml", include_str!("../data/github.toml")),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalogue {
    pub adapters: Vec<Adapter>,
}

impl Catalogue {
    /// What this release offers.
    pub fn load() -> Result<Catalogue, String> {
        Catalogue::from_files(&RELEASE)
    }

    /// Reads one file per adapter, given as (name, text). Every problem of every
    /// file is listed, one to a line.
    pub fn from_files(files: &[(&str, &str)]) -> Result<Catalogue, String> {
        load::catalogue(files).map_err(|problems| problems.join("\n"))
    }

    pub fn options(&self) -> impl Iterator<Item = &AuthOption> {
        self.adapters.iter().flat_map(|a| a.options.iter())
    }

    pub fn find(&self, id: &str) -> Option<&AuthOption> {
        self.options().find(|option| option.id == id)
    }

    pub fn adapter(&self, name: &str) -> Option<&Adapter> {
        self.adapters.iter().find(|a| a.adapter == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models(list: &[&str]) -> Vec<String> {
        list.iter().map(|m| m.to_string()).collect()
    }

    fn claude() -> Adapter {
        Catalogue::load()
            .unwrap()
            .adapter("claude-code")
            .unwrap()
            .clone()
    }

    #[test]
    fn every_option_has_a_probe_a_revoke_hint_and_terms_with_a_link() {
        let catalogue = Catalogue::load().unwrap();
        for adapter in &catalogue.adapters {
            assert!(!adapter.options.is_empty(), "{}", adapter.adapter);
        }
        for option in catalogue.options() {
            let id = &option.id;
            assert!(!option.probe_says.is_empty(), "{id}");
            assert_eq!(option.probe == Probe::None, option.always_on(), "{id}");
            assert!(!option.revoke_hint.menu_path.is_empty(), "{id}");
            assert_eq!(
                option.revoke_hint.page.is_empty(),
                option.always_on(),
                "{id}"
            );
            if let Some(terms) = &option.terms {
                assert!(terms.link.starts_with("https://"), "{id}");
            }
            assert_eq!(catalogue.options().filter(|o| o.id == *id).count(), 1);
        }
        let subscription = catalogue.find("claude-code.subscription").unwrap();
        assert!(matches!(
            subscription.login,
            Login::InteractiveCommand { .. }
        ));
        assert!(!subscription.terms_note().is_empty());
        assert_eq!(subscription.parallel, Some(1));
    }

    #[test]
    fn a_program_without_a_checksum_cannot_be_installed() {
        let mut program = claude().program.unwrap();
        assert_eq!(program.version, "2.1.352");
        for platform in &program.platforms {
            assert!(platform.url.contains(&program.version));
        }
        let why = program.checked_copy("linux-x64").unwrap_err();
        assert!(why.contains("does not name a checked copy"), "{why}");
        let row = &mut program.platforms[0];
        (row.size, row.sha256) = (Some(7), Some("a".repeat(64)));
        assert_eq!(program.checked_copy("linux-x64").unwrap().size, 7);
        assert!(program.checked_copy("plan9").is_err());
    }

    #[test]
    fn propose_takes_the_newest_model_of_the_best_family() {
        let found = claude().propose(&models(&[
            "claude-3-5-haiku-20241022",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-4-20250514",
            "claude-sonnet-4-5-20250929",
            "claude-opus-4-1-20250805",
            "claude-opus-4-8",
            "claude-3-7-sonnet-20250219",
        ]));
        assert_eq!(found.small.as_deref(), Some("claude-haiku-4-5-20251001"));
        assert_eq!(
            found.standard.as_deref(),
            Some("claude-sonnet-4-5-20250929")
        );
        assert_eq!(found.large.as_deref(), Some("claude-opus-4-8"));
        assert_eq!(found.reviewer.as_deref(), Some("claude-opus-4-8"));
        assert_eq!(found.nothing, None);
        let only = claude().propose(&models(&["claude-sonnet-4-5"]));
        assert_eq!(only.small, only.large);
        assert!(only.large.is_some());
    }

    #[test]
    fn propose_says_so_when_there_is_nothing_to_propose() {
        for list in [models(&[]), models(&["model-a", "opusplan"])] {
            let found = claude().propose(&list);
            assert!(found.nothing.is_some(), "{list:?}");
            assert_eq!((found.small, found.large), (None, None));
        }
    }
}
