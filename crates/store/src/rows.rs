//! Rows as the rest of the program and the browser see them.
use crate::looks::{LOOKS, Looks};
use chrono::{DateTime, NaiveDate, Utc};
use domain::results::{Ask, Criterion, Finding, Plan};
use domain::{fields::Field, milestones::MilestoneState, sources::Source, *};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, types::Json};
use ts_rs::TS;

pub type Time = DateTime<Utc>;

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Product {
    pub id: i64,
    pub key: String,
    /// Keys it had before, which lead to it still.
    #[sqlx(default)]
    pub old_keys: Vec<String>,
    /// The short name in its address.
    pub slug: String,
    /// Short names it had before, which lead to it still.
    #[sqlx(default)]
    pub old_slugs: Vec<String>,
    /// The first short name, once it has another: what is stored is stored under it.
    #[serde(skip)]
    #[ts(skip)]
    pub home: Option<String>,
    /// The person's folder, where it is not named like the product.
    pub folder: Option<String>,
    pub folder_due: bool,
    #[serde(skip)]
    #[ts(skip)]
    pub published_as: Option<String>,
    pub name: String,
    pub kind: ProductKind,
    pub run_state: RunState,
    pub idea: String,
    pub internet: bool,
    /// The outside sites the steps that build it may reach.
    #[ts(as = "Vec<Source>")]
    pub sources: Json<Vec<Source>>,
    pub publish_auto: bool,
    /// Whether mandalia may start a performance hunt of it by itself.
    pub hunts_itself: bool,
    pub public_url: Option<String>,
    pub main_commit: Option<String>,
    pub released_commit: Option<String>,
    pub folder_note: Option<String>,
    /// Whether a private copy is kept on GitHub.
    pub github: bool,
    pub github_url: Option<String>,
    /// Whether that repository is public, as GitHub last said.
    pub github_public: bool,
    pub github_sent_at: Option<Time>,
    /// What stopped the copy from being kept up to date.
    pub github_note: Option<String>,
    pub crashes: i32,
    pub created_at: Time,
    pub updated_at: Time,
}

impl Product {
    /// The name of what is stored for it, on disk and in Docker. Renaming leaves it.
    pub fn home(&self) -> &str {
        self.home.as_deref().unwrap_or(&self.slug)
    }

    /// Every short name it has or had, the present one first.
    pub fn slugs(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.slug).chain(&self.old_slugs).map(String::as_str)
    }
}

/// A product with the figures the portal shows.
#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct ProductCard {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub product: Product,
    pub open: i64,
    pub done: i64,
    pub needs_you: i64,
    /// The plan being worked on, if any.
    pub plan_id: Option<i64>,
    pub plan_state: Option<PlanState>,
    /// The backlog is being sorted right now.
    pub sorting: bool,
    /// A performance hunt is measuring it right now.
    pub hunting: bool,
    /// When a performance hunt last looked at it.
    pub hunted_at: Option<Time>,
    /// The number of its newest finished version, such as 0.2.0.
    pub version: Option<String>,
    /// Changes in use that came after that version.
    pub later: i64,
    /// It is mandalia itself, the app that shows this.
    #[sqlx(default)]
    pub itself: bool,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Release {
    pub id: i64,
    pub product_id: i64,
    /// Its number, such as 0.2.0.
    pub name: String,
    /// What the person says it brings.
    pub description: String,
    /// What it brought, one line a ticket. Empty until it is finished.
    pub notes: String,
    pub released_at: Option<Time>,
    /// The day the person expects it.
    pub due_on: Option<NaiveDate>,
    /// The commit of the version. Its tag is there, unless someone else's has the number.
    #[serde(skip)]
    #[ts(skip)]
    pub commit_hash: Option<String>,
    /// A number of the package alone, no version of the product.
    #[serde(skip)]
    pub package_only: bool,
    /// The shared folder that was given out under this number, when it is a package's.
    #[serde(skip)]
    pub package_tree: Option<String>,
    #[serde(skip)]
    pub package_sha256: Option<String>,
    #[serde(skip)]
    pub package_sent_at: Option<Time>,
    /// The repository it was first sent to, when that is one for the package alone, and whether it
    /// is in the other one too: sent again after the way of publishing changed.
    #[serde(skip)]
    pub package_repo: Option<String>,
    #[serde(skip)]
    pub package_also: bool,
    pub tickets: i64,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct PlanRow {
    pub id: i64,
    pub product_id: i64,
    pub request: String,
    pub state: PlanState,
    #[ts(as = "Option<Plan>")]
    pub document: Option<Json<Plan>>,
    /// What the person asked to be changed, oldest first.
    #[ts(as = "Vec<String>")]
    pub notes: Json<Vec<String>>,
    pub problem: Option<String>,
    pub created_at: Time,
    pub approved_at: Option<Time>,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct InterviewItem {
    pub id: i64,
    pub round: i32,
    pub position: i32,
    #[ts(as = "Ask")]
    pub ask: Json<Ask>,
    pub answer: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct MilestoneRow {
    pub id: i64,
    pub product_id: i64,
    pub name: String,
    /// What it brings, in a line.
    pub description: String,
    pub try_it: String,
    pub position: i32,
    pub starts_on: Option<NaiveDate>,
    pub due_on: Option<NaiveDate>,
    pub finished_at: Option<Time>,
    #[serde(skip)]
    #[ts(skip)]
    pub tried_at: Option<Time>,
    #[sqlx(skip)]
    pub state: MilestoneState,
    /// Its tickets that are not finished. Epics and dropped tickets count nowhere here.
    pub open: i64,
    pub done: i64,
    /// Those of `open` that are being built, also while they wait for the person.
    pub building: i64,
    /// In points; a ticket without a size counts as 1.
    pub points_done: i64,
    pub points_building: i64,
    pub points_waiting: i64,
    /// An estimate: when it is ready at the pace of the last two weeks, after those before it.
    #[sqlx(skip)]
    pub ready_on: Option<NaiveDate>,
    #[serde(skip)]
    #[ts(skip)]
    pub begun: bool,
}

#[derive(Clone, Debug, Serialize, FromRow)]
pub struct Named {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Ticket {
    pub id: i64,
    pub product_id: i64,
    /// Such as PDF-12.
    pub key: String,
    pub number: i32,
    /// Keys it had in products it moved out of, which lead to it still.
    #[sqlx(default)]
    pub old_keys: Vec<String>,
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    pub kind: TicketType,
    pub title: String,
    pub body: String,
    pub status: Status,
    pub resolution: Option<Resolution>,
    pub priority: Priority,
    pub assignee: Assignee,
    pub reporter: String,
    pub estimate: Option<i32>,
    pub due_on: Option<NaiveDate>,
    pub component_id: Option<i64>,
    pub milestone_id: Option<i64>,
    pub release_id: Option<i64>,
    /// The person put it into that version, not mandalia.
    pub release_by_person: bool,
    pub parent_id: Option<i64>,
    pub rank: f64,
    pub labels: Vec<String>,
    /// The library whose newest version this ticket puts into the product.
    pub takes: Option<String>,
    /// The version of it, as a Git tree, that the ticket was filed or last started with.
    #[serde(skip)]
    #[ts(skip)]
    pub takes_tree: Option<String>,
    /// Made simpler, or given up on, by mandalia itself.
    #[serde(skip)]
    #[ts(skip)]
    pub simplified: bool,
    #[ts(as = "Vec<Criterion>")]
    pub criteria: Json<Vec<Criterion>>,
    pub plain_summary: Option<String>,
    /// Set aside: mandalia leaves it in the backlog.
    pub parked: bool,
    pub hold_until: Option<Time>,
    pub hold_reason: Option<String>,
    pub merged_commit: Option<String>,
    /// The person took it out of its milestone, so mandalia chooses none.
    #[serde(skip)]
    #[ts(skip)]
    pub no_milestone: bool,
    pub version: i32,
    pub created_at: Time,
    pub updated_at: Time,
    pub started_at: Option<Time>,
    pub closed_at: Option<Time>,
    /// Keys of unfinished tickets this one waits for.
    pub waits_for: Vec<String>,
    /// In To do for Claude, with nothing under "Finished when" that can be tried.
    #[sqlx(skip)]
    pub cannot_start: bool,
    /// The fields it lacks, which mandalia is about to fill in.
    #[sqlx(skip)]
    pub lacks: Vec<Field>,
    /// What is happening now, while work runs.
    pub working_on: Option<StepKind>,
    pub working_model: Option<Model>,
    pub working_since: Option<Time>,
    pub progress: Option<String>,
    // Engine-only fields.
    #[serde(skip)]
    #[ts(skip)]
    pub tried_since: i64,
    #[serde(skip)]
    #[ts(skip)]
    pub start_rung: i32,
    #[serde(skip)]
    #[ts(skip)]
    pub branch_commit: Option<String>,
    #[serde(skip)]
    #[ts(skip)]
    pub reverts: Option<i64>,
    #[serde(skip)]
    #[ts(skip)]
    pub found_depth: i32,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Link {
    pub kind: LinkKind,
    /// True when this ticket is the one that depends, relates or duplicates.
    pub outgoing: bool,
    pub key: String,
    pub title: String,
    pub status: Status,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Comment {
    pub id: i64,
    pub author: String,
    pub body: String,
    pub created_at: Time,
    /// Of an answer: the question, and the choice if one was pressed.
    pub asked: Option<String>,
    pub chose: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Attachment {
    pub id: i64,
    pub name: String,
    pub media_type: String,
    pub size: i64,
    pub hash: String,
    pub created_at: Time,
    /// `person`, or `review` for a picture that shows what a review saw.
    pub added_by: String,
    /// The review that saved the picture.
    pub attempt_id: Option<i64>,
    /// What the picture shows: the criterion in the words the review was given.
    pub criterion: Option<String>,
    /// The comment or answer the file came with.
    pub comment_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Attempt {
    pub id: i64,
    pub product_id: i64,
    pub plan_id: Option<i64>,
    pub ticket_id: Option<i64>,
    pub kind: StepKind,
    pub state: AttemptState,
    pub outcome: Option<Outcome>,
    pub model: Option<Model>,
    pub fresh: bool,
    pub returned: bool,
    pub detail: Option<String>,
    pub fingerprint: Option<String>,
    pub progress: Option<String>,
    #[ts(as = "Option<Vec<Finding>>")]
    pub findings: Option<Json<Vec<Finding>>>,
    pub input_commit: Option<String>,
    pub output_commit: Option<String>,
    pub started_at: Time,
    pub last_progress_at: Time,
    pub finished_at: Option<Time>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost: Option<f64>,
    /// How many helpers the step started.
    pub helpers: i32,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Question {
    pub id: i64,
    pub product_id: Option<i64>,
    pub ticket_id: Option<i64>,
    pub kind: QuestionKind,
    #[ts(as = "Ask")]
    pub ask: Json<Ask>,
    pub why: String,
    pub default_at: Option<Time>,
    pub answer: Option<i32>,
    pub created_at: Time,
    pub product_name: Option<String>,
    pub ticket_key: Option<String>,
    pub ticket_title: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Event {
    pub id: i64,
    pub product_id: Option<i64>,
    pub ticket_id: Option<i64>,
    pub kind: String,
    pub actor: String,
    #[ts(type = "Record<string, unknown>")]
    pub payload: Value,
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Schedule {
    pub id: i64,
    pub product_id: i64,
    pub name: String,
    pub cron: String,
    pub timezone: String,
    pub command: String,
    pub enabled: bool,
    pub last_run_at: Option<Time>,
    pub last_ok: Option<bool>,
    pub last_output: Option<String>,
    pub next_run_at: Option<Time>,
    /// It files a ticket for what it finds.
    pub checks: bool,
    #[serde(skip)]
    #[ts(skip)]
    pub files_ticket: Option<Json<domain::wanted::FilesTicket>>,
    /// How many names it found at its last look, and how many more it left out.
    pub found: Option<i32>,
    pub dropped: i32,
    pub note: Option<String>,
    /// The last ticket it filed.
    pub ticket: Option<String>,
    /// Why it files no more: "unchanged" or "dropped".
    pub stopped: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Usage {
    pub name: String,
    /// From 0 to 1.
    pub used: f64,
    pub resets_at: Option<Time>,
    pub read_at: Time,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Problem {
    pub fingerprint: String,
    pub message: String,
    pub fix: String,
    pub first_at: Time,
    pub last_at: Time,
    pub count: i32,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct SavedView {
    pub id: i64,
    pub name: String,
    /// The part of the address after the `?`.
    pub query: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Trigger {
    Created,
    StatusChanged { to: Status },
    LabelAdded { label: String },
    DuePassed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    SetPriority { priority: Priority },
    AddLabel { label: String },
    AddComment { body: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Rule {
    pub trigger: Trigger,
    /// Empty means any type.
    #[serde(default)]
    pub only_types: Vec<TicketType>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, Serialize, FromRow, TS)]
#[ts(export)]
pub struct RuleRow {
    pub id: i64,
    pub name: String,
    #[ts(as = "Rule")]
    pub rule: Json<Rule>,
    pub enabled: bool,
}

/// What a person can set. Every field has a default, so an empty table is a valid one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub person_name: String,
    pub colors: String,
    pub light: String,
    pub typefaces: String,
    pub text_size: String,
    pub still: bool,
    /// Percent of each usage window kept free for the person.
    pub reserve_percent: i32,
    /// Tickets built side by side. 0 lets mandalia choose what this computer can carry.
    pub tickets_at_once: i32,
    pub paused: bool,
    pub setup_done: bool,
    pub terms_accepted_at: Option<Time>,
    /// Set when the person chooses to use the reserve; it ends at this time.
    pub use_reserve_until: Option<Time>,
    pub hours: domain::hours::WorkHours,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            person_name: String::new(),
            colors: LOOKS.colors.usual.clone(),
            light: "system".into(),
            typefaces: LOOKS.typefaces.usual.clone(),
            text_size: LOOKS.text_size.usual.clone(),
            still: false,
            reserve_percent: 20,
            tickets_at_once: 0,
            paused: false,
            setup_done: false,
            terms_accepted_at: None,
            use_reserve_until: None,
            hours: Default::default(),
        }
    }
}

impl Settings {
    pub fn check(&self, petal: &Looks) -> Result<(), String> {
        let one = |what: &str, v: &String, all: &[String]| if all.contains(v) { Ok(()) } else { Err(format!("{v} is not one of the choices for {what}.")) };
        one("colors", &self.colors, &petal.colors.all)?;
        one("light", &self.light, &["system", "day", "lamplight"].map(String::from))?;
        one("typefaces", &self.typefaces, &petal.typefaces.all)?;
        one("text size", &self.text_size, &petal.text_size.all)?;
        if !(0..=80).contains(&self.reserve_percent) {
            return Err("The part kept free must be from 0 to 80 percent.".into());
        }
        if !(0..=12).contains(&self.tickets_at_once) {
            return Err("At most 12 tickets can be built at once.".into());
        }
        if self.person_name.chars().count() > 40 {
            return Err("The name can have at most 40 characters.".into());
        }
        self.hours.check()
    }
}
