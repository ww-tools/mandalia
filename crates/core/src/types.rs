//! Identifiers, hashes and small shared enums. Every value is built by a checked
//! constructor and serialises as a plain string or number, so a bad value is
//! refused where it enters and never exists past that point (spec 09 section 2.1).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

/// A value that failed the check for its type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdError {
    pub kind: &'static str,
    pub value: String,
    pub why: &'static str,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "not a valid {}: {} ({:?})",
            self.kind, self.why, self.value
        )
    }
}

impl std::error::Error for IdError {}

fn bad(kind: &'static str, value: &str, why: &'static str) -> IdError {
    IdError {
        kind,
        value: value.chars().take(80).collect(),
        why,
    }
}

fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Lower-case letters, digits and hyphens: project, runner, account, forge,
/// service, schedule, gate and pipeline names.
macro_rules! slug_id {
    ($(#[$doc:meta])* $name:ident, $kind:literal) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn parse(text: &str) -> Result<Self, IdError> {
                if is_slug(text) {
                    Ok(Self(text.to_string()))
                } else {
                    Err(bad($kind, text, "lower-case letters, digits and hyphens, 1 to 64 characters"))
                }
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(text: String) -> Result<Self, IdError> {
                Self::parse(&text)
            }
        }
        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

slug_id!(
    /// A project's name, for example `my-site`.
    ProjectId,
    "project id"
);
slug_id!(
    /// A runner's name.
    RunnerId,
    "runner id"
);
slug_id!(
    /// A runtime account's name.
    AccountId,
    "account id"
);
impl AccountId {
    /// The deterministic test runtime's account, which every default profile points at.
    pub fn scripted() -> AccountId {
        AccountId("scripted".to_string())
    }
}

slug_id!(
    /// A code host's name.
    ForgeId,
    "forge id"
);
slug_id!(
    /// A service's name.
    ServiceId,
    "service id"
);
slug_id!(
    /// A schedule's name.
    ScheduleId,
    "schedule id"
);
slug_id!(
    /// A gate's name inside one project manifest.
    GateId,
    "gate id"
);
slug_id!(
    /// A project pipeline's name.
    PipelineId,
    "pipeline id"
);

slug_id!(
    /// A step's name inside a project pipeline.
    StepName,
    "step name"
);

/// Which pipeline a run follows: one of the two built in, or a project's own.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum PipelineRef {
    Change,
    Task,
    Custom(PipelineId),
}

impl PipelineRef {
    pub fn parse(text: &str) -> Result<Self, IdError> {
        match text {
            "change" => Ok(PipelineRef::Change),
            "task" => Ok(PipelineRef::Task),
            other => PipelineId::parse(other).map(PipelineRef::Custom),
        }
    }
    /// A project may not define a pipeline with a built-in name.
    pub(crate) fn is_reserved(text: &str) -> bool {
        matches!(text, "change" | "task" | "probe" | "draft" | "onboard")
    }
}
impl TryFrom<String> for PipelineRef {
    type Error = IdError;
    fn try_from(text: String) -> Result<Self, IdError> {
        Self::parse(&text)
    }
}
impl From<PipelineRef> for String {
    fn from(pipeline: PipelineRef) -> String {
        pipeline.to_string()
    }
}
impl fmt::Display for PipelineRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipelineRef::Change => f.write_str("change"),
            PipelineRef::Task => f.write_str("task"),
            PipelineRef::Custom(id) => f.write_str(id.as_str()),
        }
    }
}

/// Ids the kernel itself makes: `<prefix>-<counter>`, the counter held in `State`,
/// so a replay makes the same ids.
macro_rules! counter_id {
    ($(#[$doc:meta])* $name:ident, $prefix:literal, $kind:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(u64);

        impl $name {
            pub fn new(number: u64) -> Self {
                Self(number)
            }
            pub fn number(self) -> u64 {
                self.0
            }
            pub fn parse(text: &str) -> Result<Self, IdError> {
                let digits = text
                    .strip_prefix(concat!($prefix, "-"))
                    .ok_or_else(|| bad($kind, text, concat!("must look like ", $prefix, "-12")))?;
                counter_value(digits)
                    .map(Self)
                    .ok_or_else(|| bad($kind, text, "the counter must be a plain number"))
            }
        }
        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(text: String) -> Result<Self, IdError> {
                Self::parse(&text)
            }
        }
        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.to_string()
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}-{}", $prefix, self.0)
            }
        }
    };
}

fn counter_value(digits: &str) -> Option<u64> {
    let plain = !digits.is_empty()
        && digits.len() <= 18
        && digits.chars().all(|c| c.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'));
    if plain { digits.parse().ok() } else { None }
}

counter_id!(
    /// Work a person asked for that is not filed yet: `d-3`.
    DraftId,
    "d",
    "draft id"
);
counter_id!(
    /// One execution of a pipeline: `r-12`.
    RunId,
    "r",
    "run id"
);
counter_id!(
    /// A node in a run: `s-40`.
    StepId,
    "s",
    "step id"
);
counter_id!(
    /// One execution of a step on a runner: `a-77`.
    AttemptId,
    "a",
    "attempt id"
);
counter_id!(
    /// A row in the outbox: `e-9`.
    EffectId,
    "e",
    "effect id"
);
counter_id!(
    /// A recorded wait: `w-3`.
    WaitId,
    "w",
    "wait id"
);
counter_id!(
    /// A recorded incident: `i-2`.
    IncidentId,
    "i",
    "incident id"
);
counter_id!(
    /// A stored artifact: `f-5`.
    ArtifactId,
    "f",
    "artifact id"
);

/// A project's ticket prefix: two to five capital letters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProjectKey(String);

impl ProjectKey {
    pub fn parse(text: &str) -> Result<Self, IdError> {
        let ok = (2..=5).contains(&text.len()) && text.chars().all(|c| c.is_ascii_uppercase());
        if ok {
            Ok(Self(text.to_string()))
        } else {
            Err(bad("project key", text, "two to five capital letters"))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl TryFrom<String> for ProjectKey {
    type Error = IdError;
    fn try_from(text: String) -> Result<Self, IdError> {
        Self::parse(&text)
    }
}
impl From<ProjectKey> for String {
    fn from(key: ProjectKey) -> String {
        key.0
    }
}
impl fmt::Display for ProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A ticket's id: the project key and a number, `APP-12`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TicketId {
    key: ProjectKey,
    number: u32,
}

impl TicketId {
    pub fn new(key: ProjectKey, number: u32) -> Self {
        Self { key, number }
    }
    pub fn parse(text: &str) -> Result<Self, IdError> {
        let (key, digits) = text
            .rsplit_once('-')
            .ok_or_else(|| bad("ticket id", text, "must look like APP-12"))?;
        let key = ProjectKey::parse(key)?;
        let number = counter_value(digits)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| bad("ticket id", text, "the number must be a plain number"))?;
        Ok(Self { key, number })
    }
    pub fn key(&self) -> &ProjectKey {
        &self.key
    }
    pub fn number(&self) -> u32 {
        self.number
    }
}
impl TryFrom<String> for TicketId {
    type Error = IdError;
    fn try_from(text: String) -> Result<Self, IdError> {
        Self::parse(&text)
    }
}
impl From<TicketId> for String {
    fn from(id: TicketId) -> String {
        id.to_string()
    }
}
impl fmt::Display for TicketId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.key, self.number)
    }
}

fn is_lower_hex(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Lower-case hexadecimal of a stated length.
macro_rules! hex_id {
    ($(#[$doc:meta])* $name:ident, $kind:literal, $($len:literal),+) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn parse(text: &str) -> Result<Self, IdError> {
                if [$($len),+].contains(&text.len()) && is_lower_hex(text) {
                    Ok(Self(text.to_string()))
                } else {
                    Err(bad($kind, text, "lower-case hexadecimal of the right length"))
                }
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(text: String) -> Result<Self, IdError> {
                Self::parse(&text)
            }
        }
        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

hex_id!(
    /// A commit's id (SHA-1 or SHA-256 form).
    CommitSha,
    "commit sha",
    40,
    64
);
hex_id!(
    /// The hash of a tree: what gate results are keyed by.
    TreeHash,
    "tree hash",
    40,
    64
);
hex_id!(
    /// The patch id of a change: the same when only its base moved.
    PatchId,
    "patch id",
    40,
    64
);
hex_id!(
    /// A SHA-256 content hash: the name of a stored blob.
    BlobHash,
    "blob hash",
    64
);
hex_id!(
    /// The hash of a gate's definition.
    ConfigHash,
    "config hash",
    64
);
hex_id!(
    /// A ticket's duplicate-detection fingerprint.
    Fingerprint,
    "fingerprint",
    64
);

/// SHA-256 of some bytes as lower-case hexadecimal.
impl CommitSha {
    /// The all-zero commit: the base of a repository that has no commit yet.
    pub fn zero() -> CommitSha {
        CommitSha("0".repeat(40))
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 15), 16).unwrap_or('0'));
    }
    out
}

impl BlobHash {
    pub fn of(bytes: &[u8]) -> Self {
        Self(sha256_hex(bytes))
    }
}
impl ConfigHash {
    pub fn of(bytes: &[u8]) -> Self {
        Self(sha256_hex(bytes))
    }
}
impl Fingerprint {
    pub fn of(bytes: &[u8]) -> Self {
        Self(sha256_hex(bytes))
    }
}

/// The name of one test as a gate's report gives it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TestName(String);

impl TestName {
    pub fn parse(text: &str) -> Result<Self, IdError> {
        if text.trim().is_empty() || text.len() > 512 || text.contains('\n') {
            Err(bad("test name", text, "one line, 1 to 512 characters"))
        } else {
            Ok(Self(text.to_string()))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl TryFrom<String> for TestName {
    type Error = IdError;
    fn try_from(text: String) -> Result<Self, IdError> {
        Self::parse(&text)
    }
}
impl From<TestName> for String {
    fn from(name: TestName) -> String {
        name.0
    }
}
impl fmt::Display for TestName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// p0 (most urgent) to p3. `P0` sorts first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    P0,
    P1,
    P2,
    P3,
}

/// Which effort a role runs at (spec 12 section 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    /// The request's own.
    Request,
    Small,
    Standard,
    Large,
    Reviewer,
}

impl Role {
    pub fn effort(self) -> Effort {
        match self {
            Role::Implement | Role::Perform => Effort::Request,
            Role::Intake | Role::Onboard => Effort::Standard,
            Role::Review => Effort::Reviewer,
            Role::Diagnose => Effort::Large,
        }
    }
}

/// How much effort a ticket's work gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Small,
    Standard,
    Large,
}

impl Profile {
    /// One step up; `Large` stays `Large`.
    pub(crate) fn raised(self) -> Profile {
        match self {
            Profile::Small => Profile::Standard,
            Profile::Standard | Profile::Large => Profile::Large,
        }
    }
}

/// The six agent roles (spec 12 section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Intake,
    Onboard,
    Implement,
    Review,
    Diagnose,
    Perform,
}

/// Whether a step may reach the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    None,
    Open,
}

/// Which group of a project's gates a step runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateStage {
    Fast,
    Full,
    Merge,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_checked() {
        assert!(ProjectId::parse("my-site").is_ok());
        for bad_value in ["", "My", "-a", "a-", "a b", "a_b"] {
            assert!(ProjectId::parse(bad_value).is_err(), "{bad_value}");
        }
        assert!(ProjectId::parse(&"a".repeat(65)).is_err());
    }

    #[test]
    fn counter_ids_round_trip_and_refuse_noise() {
        let run = RunId::new(12);
        assert_eq!(run.to_string(), "r-12");
        assert_eq!(RunId::parse("r-12"), Ok(run));
        for bad_value in ["r-012", "r-", "s-12", "r-1x", "12", "r--1"] {
            assert!(RunId::parse(bad_value).is_err(), "{bad_value}");
        }
        assert_eq!(serde_json::to_string(&run).unwrap(), "\"r-12\"");
    }

    #[test]
    fn ticket_ids_carry_their_key() {
        let id = TicketId::parse("APP-7").unwrap();
        assert_eq!(id.key().as_str(), "APP");
        assert_eq!(id.number(), 7);
        assert_eq!(id.to_string(), "APP-7");
        for bad_value in ["app-7", "A-7", "TOOLONG-7", "APP-0x", "APP", "APP-"] {
            assert!(TicketId::parse(bad_value).is_err(), "{bad_value}");
        }
    }

    #[test]
    fn hashes_are_lower_case_hex_of_known_lengths() {
        let sha = "a".repeat(40);
        assert!(CommitSha::parse(&sha).is_ok());
        assert!(CommitSha::parse(&"a".repeat(64)).is_ok());
        assert!(CommitSha::parse(&"a".repeat(41)).is_err());
        assert!(CommitSha::parse(&"A".repeat(40)).is_err());
        assert!(BlobHash::parse(&sha).is_err());
        assert_eq!(
            BlobHash::of(b"abc").as_str(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn bad_input_is_refused_when_deserialising() {
        assert!(serde_json::from_str::<TicketId>("\"nope\"").is_err());
        assert!(serde_json::from_str::<CommitSha>("\"xyz\"").is_err());
        let map: std::collections::BTreeMap<RunId, u8> =
            serde_json::from_str("{\"r-3\":1}").unwrap();
        assert_eq!(map.get(&RunId::new(3)), Some(&1));
    }

    #[test]
    fn profile_raises_one_step_and_stops() {
        assert_eq!(Profile::Small.raised(), Profile::Standard);
        assert_eq!(Profile::Standard.raised(), Profile::Large);
        assert_eq!(Profile::Large.raised(), Profile::Large);
        assert!(Priority::P0 < Priority::P3);
    }
}
