//! The typed `config.toml`. Every field is one key of `keys.rs`; a test makes sure of it.

use crate::choices;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Currency in millionths of a unit, as in the engine. Never a float.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Money(pub i64);

impl Money {
    pub const fn units(n: i64) -> Money {
        Money(n * crate::def::MICROS)
    }
}

choices!(
    /// Which adapter runs the agents.
    RuntimeKind { ClaudeCode = "claude-code", Scripted = "scripted" }
);
choices!(
    /// How an account signs in.
    Auth { ApiKey = "api_key", Subscription = "subscription", Cloud = "cloud", App = "app", Token = "token" }
);
choices!(
    /// Which kind of code host.
    ForgeKind { Local = "local", Github = "github" }
);
choices!(
    /// What happens to a change that passed every check.
    MergeMode { Auto = "auto", Approval = "approval" }
);
choices!(
    /// What to do with a release package the person opened.
    UpgradeMode { Auto = "auto", Approval = "approval", Off = "off" }
);
choices!(
    /// How often a backup is proved by restoring it.
    VerifyRestore { Weekly = "weekly", Monthly = "monthly", Never = "never" }
);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    pub name: String,
    pub data_dir: String,
    pub port: u16,
    pub runner_listen: Option<String>,
    pub runner_url: Option<String>,
    pub timezone: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Projects {
    pub home: String,
}

/// A folder the person assigned as a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectFolder {
    pub id: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub max_parallel: u32,
    pub per_project: u32,
    pub tick_seconds: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CostCeiling {
    pub small: Money,
    pub standard: Money,
    pub large: Money,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Budget {
    pub reserve_for_human_percent: u8,
    pub self_work_share_percent: u8,
    pub weekly_floor: Money,
    pub self_work_sprint_until: Option<String>,
    pub ticket_cost_ceiling: CostCeiling,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RuntimeAccount {
    pub id: String,
    pub runtime: RuntimeKind,
    pub provider: Option<String>,
    pub auth: Option<Auth>,
    pub api_key: Option<String>,
    pub credentials: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub account: String,
    pub model: String,
    pub max_turns: u32,
    pub timeout_minutes: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Forge {
    pub id: String,
    pub kind: ForgeKind,
    pub token: Option<String>,
    pub api_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Builtin {
    pub enabled: bool,
    pub labels: Vec<String>,
    pub capacity: u32,
    pub engine_socket: String,
    /// The id of the image a step runs in; set by whatever started the program.
    pub step_image: Option<String>,
    /// The name of the volume that holds the data folder, when it is one.
    pub data_volume: Option<String>,
    /// The folder of scripts for the practice account.
    pub scripts: Option<String>,
}

/// How long the program waits before it gives up on something.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timeouts {
    pub agent_silence_seconds: u32,
    pub command_silence_seconds: u32,
    pub workspace_grace_seconds: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Runner {
    pub builtin: Builtin,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PolicySettings {
    pub merge: MergeMode,
    pub work_failures_escalate_at: u32,
    pub work_failures_diagnose_at: u32,
    pub work_failures_park_at: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Upgrade {
    pub mode: UpgradeMode,
    pub canary_minutes: u32,
    pub require_approval_for: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Backup {
    pub every_hours: u32,
    pub keep: u32,
    pub verify_restore: VerifyRestore,
}

/// How many days old records are kept before they are cleared away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Retention {
    pub spend_days: u32,
    pub verdicts_days: u32,
    pub gate_results_days: u32,
    pub eval_cases_days: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Modules {
    pub enabled: Vec<String>,
}

/// The whole of `config.toml`, with every default filled in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub schema: u32,
    pub instance: Instance,
    pub projects: Projects,
    pub project: Vec<ProjectFolder>,
    pub limits: Limits,
    pub budget: Budget,
    pub runtime_account: Vec<RuntimeAccount>,
    pub profiles: BTreeMap<String, Profile>,
    pub forge: Vec<Forge>,
    pub runner: Runner,
    pub policy: PolicySettings,
    pub upgrade: Upgrade,
    pub backup: Backup,
    pub retention: Retention,
    pub modules: Modules,
    pub timeouts: Timeouts,
}
