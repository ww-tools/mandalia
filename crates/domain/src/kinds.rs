use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A closed set stored as text. One list serves the database, the API and the browser.
macro_rules! kind {
    ($(#[$m:meta])* $name:ident { $($var:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[cfg_attr(feature = "sql", derive(sqlx::Type), sqlx(type_name = "text"))]
        #[ts(export)]
        pub enum $name { $(#[serde(rename = $text)] #[cfg_attr(feature = "sql", sqlx(rename = $text))] $var),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn as_str(self) -> &'static str { match self { $($name::$var => $text),+ } }
        }
        impl std::str::FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<Self, String> {
                match s { $($text => Ok($name::$var),)+ other => Err(format!("{other} is not a {}", stringify!($name))) }
            }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.as_str()) }
        }
    };
}

kind!(TicketType { Epic = "epic", Story = "story", Task = "task", Bug = "bug", Subtask = "subtask" });
// Declared from most to least urgent, so the derived order is the scheduling order.
kind!(Priority { Highest = "highest", High = "high", Medium = "medium", Low = "low", Lowest = "lowest" });
kind!(Status { Backlog = "backlog", Todo = "todo", InProgress = "in_progress", InReview = "in_review", NeedsYou = "needs_you", Done = "done" });
kind!(Resolution { Done = "done", Dropped = "dropped", Duplicate = "duplicate" });
kind!(Assignee { Person = "person", Claude = "claude" });
kind!(LinkKind { DependsOn = "depends_on", RelatesTo = "relates_to", Duplicates = "duplicates" });
kind!(CriterionKind { Command = "command", Test = "test", Screen = "screen", Judgement = "judgement" });
kind!(ProductKind { App = "app", Artifact = "artifact", Website = "website" });
kind!(RunState { New = "new", Starting = "starting", Running = "running", Stopped = "stopped", Broken = "broken" });
kind!(PlanState { Interview = "interview", Planning = "planning", Draft = "draft", Ticketing = "ticketing", Approved = "approved", Replaced = "replaced", Failed = "failed" });
kind!(
    /// What an attempt does.
    StepKind {
        Plan = "plan", Tickets = "tickets", Build = "build", Check = "check", Review = "review",
        Merge = "merge", Release = "release", Version = "version", Diagnose = "diagnose", Sort = "sort", Fill = "fill", Hunt = "hunt",
    }
);

kind!(AttemptState { Running = "running", Finished = "finished" });
kind!(
    /// How an attempt ended. Only `Work` counts against a ticket.
    Outcome {
        Ok = "ok", Work = "work", Environment = "environment", Usage = "usage",
        SignIn = "sign_in", Question = "question", Conflict = "conflict", Stopped = "stopped",
    }
);
kind!(Model { Fable = "claude-fable-5-2", Opus = "claude-opus-5-6", Sonnet = "claude-sonnet-5-6", Haiku = "claude-haiku-5-5" });
kind!(QuestionKind { Choice = "choice", Stuck = "stuck", Dependency = "dependency", Usage = "usage", Publish = "publish", PublishNew = "publish_new", Github = "github" });

impl Model {
    /// The next choice when a plan does not include this model.
    pub fn fallback(self) -> Option<Model> {
        match self {
            Model::Fable => Some(Model::Opus),
            Model::Opus => Some(Model::Sonnet),
            Model::Haiku => Some(Model::Sonnet),
            Model::Sonnet => None,
        }
    }
    pub fn plain_name(self) -> &'static str {
        match self {
            Model::Fable => "Fable 5.2",
            Model::Opus => "Opus 5.6",
            Model::Sonnet => "Sonnet 5.6",
            Model::Haiku => "Haiku 5.5",
        }
    }
}

impl StepKind {
    /// Minutes a step may run, and minutes it may go without progress.
    pub fn limits(self) -> (i64, i64) {
        match self {
            StepKind::Plan | StepKind::Tickets | StepKind::Review | StepKind::Sort => (20, 5),
            StepKind::Fill => (10, 5),
            StepKind::Build | StepKind::Hunt => (60, 10),
            StepKind::Check | StepKind::Diagnose | StepKind::Merge | StepKind::Version => (15, 5),
            StepKind::Release => (5, 5),
        }
    }
    pub fn uses_claude(self) -> bool {
        match self {
            StepKind::Plan | StepKind::Tickets | StepKind::Build | StepKind::Review | StepKind::Diagnose | StepKind::Sort | StepKind::Fill | StepKind::Hunt => true,
            StepKind::Check | StepKind::Merge | StepKind::Release | StepKind::Version => false,
        }
    }
}
