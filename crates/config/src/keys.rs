//! The one definition of every key of `config.toml` (L24, A22, A27).
//!
//! Setup, the kernel, the Settings view and `config explain` are all generated from this
//! table. A key is added here and in `model.rs`, and nowhere else; tests keep the two equal.

use crate::def::{Block, D, Def, Form, Part, Schema, Section, Seed, Ty};
use crate::model::{Auth, ForgeKind, MergeMode, RuntimeKind, UpgradeMode, VerifyRestore};

/// The schema number this build writes and reads.
pub const SCHEMA_VERSION: i64 = 1;

const NO_LIST: &[&str] = &[];

pub static KEYS: &[Def] = &[
    Def::place("schema", "File format version", "The version of this file's layout. mandalia writes it; a file from a newer version is refused.", Ty::Int { min: 1, max: SCHEMA_VERSION }, D::Int(SCHEMA_VERSION), Section::General)
        .advanced()
        .file_only("The layout version is written by mandalia itself."),
    Def::place("instance.name", "Name of this installation", "Shown in the dashboard, so you can tell this installation from another one.", Ty::Text { min: 1, max: 64 }, D::Text("home"), Section::General),
    Def::place("instance.timezone", "Time zone", "Decides what time of day means in schedules and quiet hours, for example UTC or Europe/Amsterdam.", Ty::Text { min: 1, max: 64 }, D::Text("UTC"), Section::General),
    Def::place("instance.port", "Port of the interface", "The port the interface answers on. It can be reached from this computer only.", Ty::Int { min: 1024, max: 65535 }, D::Int(7700), Section::General)
        .advanced()
        .restart(),
    Def::place("instance.data_dir", "Data folder", "Where mandalia keeps its database, files and secrets.", Ty::Text { min: 1, max: 1024 }, D::Text("/data"), Section::Folders)
        .advanced()
        .restart()
        .file_only("Moving the data folder means moving its files too, so it is changed by hand while mandalia is stopped."),
    Def::place("projects.home", "Folder for new projects", "New projects are created here, one folder each.", Ty::Text { min: 1, max: 1024 }, D::Text("/data/projects"), Section::Folders),
    Def::place("instance.runner_listen", "Address for other workers", "Where this computer listens for workers on your other computers. Leave empty to work on this computer only.", Ty::Text { min: 3, max: 255 }, D::None, Section::Workers)
        .advanced()
        .restart()
        .danger("Other computers on your network will be able to reach this address."),
    Def::place("instance.runner_url", "Address workers connect to", "What workers on other computers use to reach this installation.", Ty::Text { min: 3, max: 2048 }, D::None, Section::Workers)
        .advanced()
        .restart(),
    Def::settings("limits.max_parallel", "Agents working at once", "The most agent steps running at the same moment, across all projects.", Ty::Int { min: 1, max: 64 }, D::Int(4), Section::Workers),
    Def::settings("limits.per_project", "Agents per project", "The most agent steps running at once in a single project.", Ty::Int { min: 1, max: 64 }, D::Int(2), Section::Workers).advanced(),
    Def::settings("limits.tick_seconds", "Seconds between checks", "How often mandalia looks for work to hand out and things that went wrong.", Ty::Int { min: 1, max: 3600 }, D::Int(5), Section::Workers)
        .advanced()
        .restart(),
    Def::settings("budget.reserve_for_human_percent", "Allowance kept for you", "New agent steps are held when this much of any usage window is left, so you can still work yourself.", Ty::Percent, D::Int(20), Section::Spending)
        .danger("Lowering it lets agents use up your allowance, and you may have none left when you need it."),
    Def::settings("budget.self_work_share_percent", "Share for improving mandalia", "The most of the last seven days of agent spending that work on mandalia itself may take.", Ty::Percent, D::Int(20), Section::Spending).advanced(),
    Def::settings("budget.weekly_floor", "A normal week's spending", "What a normal week costs. The share for improving mandalia is taken of this or of what was really spent, whichever is more.", Ty::Money { max_units: 1_000_000 }, D::Money(100), Section::Spending).advanced(),
    Def::settings("budget.self_work_sprint_until", "No share limit until", "Until this time, work on mandalia itself may take any share of the spending. Leave empty for no sprint.", Ty::Timestamp, D::None, Section::Spending).advanced(),
    Def::settings("budget.ticket_cost_ceiling.small", "Most a small job may cost", "A small job that has cost this much is set aside for you to look at.", Ty::Money { max_units: 1_000_000 }, D::Money(3), Section::Spending),
    Def::settings("budget.ticket_cost_ceiling.standard", "Most a standard job may cost", "A standard job that has cost this much is set aside for you to look at.", Ty::Money { max_units: 1_000_000 }, D::Money(10), Section::Spending),
    Def::settings("budget.ticket_cost_ceiling.large", "Most a large job may cost", "A large job that has cost this much is set aside for you to look at.", Ty::Money { max_units: 1_000_000 }, D::Money(25), Section::Spending),
    Def::settings("runner.builtin.enabled", "Use the built-in worker", "Whether work runs on this computer's own worker. Turn it off only if other computers do all the work.", Ty::Bool, D::Bool(true), Section::Workers)
        .advanced()
        .restart(),
    Def::settings("runner.builtin.labels", "Labels of the built-in worker", "What the built-in worker can do. A step runs only on a worker that has every label it asks for.", Ty::List { choices: NO_LIST, max_items: 20 }, D::List(&["linux", "docker"]), Section::Workers).advanced(),
    Def::settings("runner.builtin.capacity", "Capacity of the built-in worker", "How much work the built-in worker takes at once, in weight units. A heavy step weighs more.", Ty::Int { min: 1, max: 1000 }, D::Int(8), Section::Workers),
    Def::place("runner.builtin.engine_socket", "Container engine socket", "How the built-in worker reaches the container engine on this computer.", Ty::Text { min: 1, max: 1024 }, D::Text("/var/run/docker.sock"), Section::Workers)
        .advanced()
        .restart(),
    Def::place("runner.builtin.step_image", "Image a step runs in", "The id of the container image that steps run in. The program that starts mandalia sets it.", Ty::Text { min: 1, max: 128 }, D::None, Section::Workers)
        .advanced()
        .restart(),
    Def::place("runner.builtin.data_volume", "Volume of the data folder", "The name of the container volume that holds the data folder. Leave empty when the data folder is an ordinary folder.", Ty::Text { min: 1, max: 255 }, D::None, Section::Workers)
        .advanced()
        .restart(),
    Def::place("runner.builtin.scripts", "Folder of practice scripts", "What the practice account plays, one file for each script. Leave empty and every practice step goes well.", Ty::Text { min: 1, max: 1024 }, D::None, Section::Workers)
        .advanced()
        .restart(),
    Def::settings("timeouts.agent_silence_seconds", "Seconds an agent may be silent", "An agent that shows nothing new for this long is stopped and tried again.", Ty::Int { min: 10, max: 86400 }, D::Int(600), Section::Workers)
        .advanced(),
    Def::settings("timeouts.command_silence_seconds", "Seconds a check may be silent", "A check or command that shows nothing new for this long is stopped and tried again.", Ty::Int { min: 10, max: 86400 }, D::Int(600), Section::Workers)
        .advanced(),
    Def::settings("timeouts.workspace_grace_seconds", "Seconds a finished work folder is kept", "How long the folder of a finished job stays before it is cleared. Unpublished work is saved first.", Ty::Int { min: 1, max: 604800 }, D::Int(3600), Section::Workers)
        .advanced(),
    Def::settings("policy.merge", "Publishing a checked change", "Whether a change that passed every check is published to the project by itself, or waits for you to approve it.", Ty::OneOf(MergeMode::ALL), D::Text(MergeMode::Auto.as_str()), Section::Automation)
        .danger("Changes that pass the checks reach your project without you looking at them first."),
    Def::settings("policy.work_failures_escalate_at", "Failed tries before a stronger effort", "After this many failed tries on a job, the next try uses the next stronger effort.", Ty::Int { min: 1, max: 50 }, D::Int(2), Section::Agents).advanced(),
    Def::settings("policy.work_failures_diagnose_at", "Failed tries before a diagnosis", "After this many failed tries on a job, mandalia asks for a diagnosis of why it keeps failing.", Ty::Int { min: 1, max: 50 }, D::Int(3), Section::Agents).advanced(),
    Def::settings("policy.work_failures_park_at", "Failed tries before giving up", "After this many failed tries on a job, it is set aside for you to look at.", Ty::Int { min: 1, max: 50 }, D::Int(6), Section::Agents).advanced(),
    Def::settings("upgrade.mode", "New versions", "What to do with a release package you opened: install it, ask first, or leave it. Nothing is fetched unasked.", Ty::OneOf(UpgradeMode::ALL), D::Text(UpgradeMode::Auto.as_str()), Section::Automation),
    Def::settings("upgrade.canary_minutes", "Minutes of trial after an upgrade", "How long a new version runs on trial before the old one is let go.", Ty::Minutes { min: 1, max: 1440 }, D::Int(15), Section::Automation).advanced(),
    Def::settings("upgrade.require_approval_for", "Upgrades that always ask", "Kinds of upgrade that wait for your approval even when upgrades are automatic.", Ty::List { choices: &["schema", "module_api"], max_items: 2 }, D::List(&["schema", "module_api"]), Section::Automation)
        .advanced()
        .danger("A kind of upgrade you take out of the list will install without asking you."),
    Def::settings("backup.every_hours", "Hours between backups", "How often mandalia makes a backup of its data.", Ty::Int { min: 1, max: 720 }, D::Int(6), Section::Backups),
    Def::settings("backup.keep", "Backups to keep", "How many backups are kept; older ones are removed.", Ty::Int { min: 1, max: 1000 }, D::Int(14), Section::Backups).advanced(),
    Def::settings("backup.verify_restore", "Proving backups work", "How often a backup is restored into a scratch folder to prove it can be used.", Ty::OneOf(VerifyRestore::ALL), D::Text(VerifyRestore::Weekly.as_str()), Section::Backups).advanced(),
    Def::settings("retention.spend_days", "Days to keep spending records", "How long the record of what each agent step cost is kept; at least a week, because the weekly share needs it.", Ty::Int { min: 7, max: 3650 }, D::Int(90), Section::Backups).advanced(),
    Def::settings("retention.verdicts_days", "Days to keep review verdicts", "How long the reviewers' verdicts on finished changes are kept.", Ty::Int { min: 1, max: 3650 }, D::Int(30), Section::Backups).advanced(),
    Def::settings("retention.gate_results_days", "Days to keep check results", "How long the results of the automatic checks are kept.", Ty::Int { min: 1, max: 3650 }, D::Int(30), Section::Backups).advanced(),
    Def::settings("retention.eval_cases_days", "Days to keep saved test cases", "How long the cases kept to test the agents are kept.", Ty::Int { min: 1, max: 3650 }, D::Int(365), Section::Backups).advanced(),
    Def::settings("questions.default_after_hours", "Hours before a question answers itself", "A question whose answer can be changed later takes the recommended choice after this long. 0 means it always waits for you.", Ty::Int { min: 0, max: 9600 }, D::Int(24), Section::Automation),
    Def::settings("telemetry.unopened_after", "Tries before an unread file is reported", "A file that no agent opened in this many tries is listed; for mandalia itself, a request to look at it is made.", Ty::Int { min: 1, max: 1000 }, D::Int(20), Section::Agents).advanced(),
    Def::settings("modules.enabled", "Modules switched on", "The modules of this release that are on. Empty means mandalia on its own.", Ty::List { choices: NO_LIST, max_items: 50 }, D::List(&[]), Section::Modules).restart(),
];

static PROJECT_FIELDS: &[Def] = &[
    Def::settings(
        "project.id",
        "Project name",
        "A short name for the project, used in commands and addresses.",
        Ty::Id,
        D::None,
        Section::Folders,
    )
    .required(),
    Def::place(
        "project.path",
        "Project folder",
        "The folder on this computer that holds the project. No agent ever works in it directly.",
        Ty::Text { min: 1, max: 1024 },
        D::None,
        Section::Folders,
    )
    .required(),
];

static ACCOUNT_FIELDS: &[Def] = &[
    Def::settings("runtime_account.id", "Account name", "A short name for this account, used by the efforts that run on it.", Ty::Id, D::None, Section::AiProvider).required(),
    Def::settings("runtime_account.runtime", "Kind of AI account", "How this account does its work. The practice kind is for trying things out and needs no key.", Ty::OneOf(RuntimeKind::ALL), D::None, Section::AiProvider).required(),
    Def::settings("runtime_account.provider", "AI provider", "Which AI provider this account uses, as named in the list setup shows.", Ty::Text { min: 1, max: 64 }, D::None, Section::AiProvider),
    Def::settings("runtime_account.auth", "How it signs in", "How this account proves who it is, such as a key or a login. It must be stated for every account but the practice kind.", Ty::OneOf(Auth::ALL), D::None, Section::AiProvider).required_unless_scripted(),
    Def::settings("runtime_account.api_key", "Key of the account", "A reference to where the key is stored. The key itself is never written here.", Ty::Secret, D::None, Section::AiProvider),
    Def::settings("runtime_account.parallel", "Steps at once on this account", "The most agent steps using this account at once. Left out, a subscription takes one.", Ty::Int { min: 1, max: 16 }, D::None, Section::AiProvider),
];

static PROFILE_FIELDS: &[Def] = &[
    Def::settings(
        "profiles.account",
        "Account behind this effort",
        "The AI account that does the work at this effort.",
        Ty::Id,
        D::Text("scripted"),
        Section::Agents,
    ),
    Def::settings(
        "profiles.model",
        "Model behind this effort",
        "The model the account uses at this effort.",
        Ty::Text { min: 1, max: 128 },
        D::Text("scripted"),
        Section::Agents,
    ),
    Def::settings(
        "profiles.max_turns",
        "Most turns at this effort",
        "The most back-and-forth turns one step may take at this effort.",
        Ty::Int { min: 1, max: 10000 },
        D::Int(300),
        Section::Agents,
    )
    .advanced(),
    Def::settings(
        "profiles.timeout_minutes",
        "Most minutes at this effort",
        "A step that runs longer than this at this effort is stopped.",
        Ty::Minutes { min: 1, max: 1440 },
        D::Int(60),
        Section::Agents,
    )
    .advanced(),
];

static FORGE_FIELDS: &[Def] = &[
    Def::settings(
        "forge.id",
        "Connection name",
        "A short name for this code host connection.",
        Ty::Id,
        D::None,
        Section::CodeHost,
    )
    .required(),
    Def::settings(
        "forge.kind",
        "Kind of code host",
        "The local one is always there; the others connect to a hosting service.",
        Ty::OneOf(ForgeKind::ALL),
        D::None,
        Section::CodeHost,
    )
    .required(),
    Def::settings(
        "forge.token",
        "Access key of the connection",
        "A reference to where the access key is stored. The key itself is never written here.",
        Ty::Secret,
        D::None,
        Section::CodeHost,
    ),
    Def::settings(
        "forge.api_url",
        "Address of the service",
        "Only for an enterprise host: the address of its programming interface.",
        Ty::Text { min: 8, max: 2048 },
        D::None,
        Section::CodeHost,
    )
    .advanced(),
];

const fn profile(id: &'static str, set: &'static [(&'static str, D)]) -> Seed {
    Seed { id, set }
}

pub static BLOCKS: &[Block] = &[
    Block {
        name: "project",
        form: Form::Array,
        fields: PROJECT_FIELDS,
        seed: &[],
    },
    Block {
        name: "runtime_account",
        form: Form::Array,
        fields: ACCOUNT_FIELDS,
        seed: &[Seed {
            id: "scripted",
            set: &[("runtime", D::Text("scripted"))],
        }],
    },
    Block {
        name: "profiles",
        form: Form::Map,
        fields: PROFILE_FIELDS,
        seed: &[
            profile(
                "small",
                &[("max_turns", D::Int(150)), ("timeout_minutes", D::Int(30))],
            ),
            profile(
                "standard",
                &[("max_turns", D::Int(300)), ("timeout_minutes", D::Int(60))],
            ),
            profile(
                "large",
                &[("max_turns", D::Int(300)), ("timeout_minutes", D::Int(90))],
            ),
            profile(
                "reviewer",
                &[("max_turns", D::Int(100)), ("timeout_minutes", D::Int(20))],
            ),
        ],
    },
    Block {
        name: "forge",
        form: Form::Array,
        fields: FORGE_FIELDS,
        seed: &[Seed {
            id: "local",
            set: &[("kind", D::Text("local"))],
        }],
    },
];

pub(crate) static LAYOUT: &[Part] = &[
    Part::Table(
        "",
        "The version of this file's layout. A file from a newer version is refused.",
    ),
    Part::Table(
        "instance",
        "This installation: its name, where it listens and where it lives.",
    ),
    Part::Table("projects", "Where new projects go, one folder each."),
    Part::Block(
        "project",
        "A folder you assigned as a project. One block for each. No agent ever works in one of these folders.",
    ),
    Part::Table("limits", "How much runs at once."),
    Part::Table(
        "budget",
        "Spending: the reserve for you, the share for improving mandalia, a normal week.",
    ),
    Part::Table(
        "budget.ticket_cost_ceiling",
        "The most a job may cost at each size, in the currency the runtime reports.",
    ),
    Part::Block(
        "runtime_account",
        "AI accounts. The scripted account needs no credentials; a key is always a reference.",
    ),
    Part::Block(
        "profiles",
        "Efforts: which account and model do the work, and how long a step may take.",
    ),
    Part::Block(
        "forge",
        "Code host connections. The local one is always available.",
    ),
    Part::Table(
        "runner.builtin",
        "The worker that runs on this computer. Workers on other computers use tokens.",
    ),
    Part::Table(
        "policy",
        "Merging and when a job that keeps failing is escalated, diagnosed or set aside.",
    ),
    Part::Table(
        "upgrade",
        "What happens to a release package you opened. Nothing is fetched unasked.",
    ),
    Part::Table(
        "backup",
        "How often backups are made, how many are kept and how they are proved.",
    ),
    Part::Table(
        "retention",
        "How many days old spending, verdicts, check results and test cases are kept.",
    ),
    Part::Table("modules", "Modules of this release that are switched on."),
    Part::Table(
        "questions",
        "What happens to a question you have not answered.",
    ),
    Part::Table(
        "timeouts",
        "How long to wait before a silent step is stopped and a finished work folder is cleared.",
    ),
];

pub static CONFIG: Schema = Schema {
    defs: KEYS,
    blocks: BLOCKS,
    layout: LAYOUT,
};

/// Every `Place` key, derived from the definitions: it differs from machine to machine and is
/// never part of the fingerprint.
pub fn place_keys() -> Vec<&'static str> {
    CONFIG
        .all_defs()
        .filter(|d| d.kind == crate::def::Kind::Place)
        .map(|d| d.path)
        .collect()
}
