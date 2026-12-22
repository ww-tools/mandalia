//! The seam between the runner and an agent program.
//!
//! A runtime does two things for a step: [`Runtime::launch`] says what to run in the step
//! container and what that needs, and after the container has ended [`Runtime::read`] says how
//! it ended and what it left. While it runs, [`Runtime::watch`] turns new log bytes into
//! [`Event`]s. Everything else (the container, the workspace, the commit the branch is at,
//! parsing the result) is the runner's.

use crate::runtime_claude::Stream;
use domain::command::{AccountReading, AgentEnd};
use domain::time::{Money, Time};
use domain::types::{AccountId, Profile, Role, TicketId};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::Path;

/// The file in the output folder that holds the agent's result.
pub(crate) const RESULT_FILE: &str = "result.json";
const OUTPUT_CAP: u64 = 1024 * 1024;

/// The folders as the step sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    pub workspace: String,
    pub input: String,
    pub output: String,
}

/// The step that is being started.
#[derive(Clone, Copy, Debug)]
pub struct AgentTask<'a> {
    pub role: Role,
    pub ticket: Option<&'a TicketId>,
    pub model: &'a str,
    pub effort: Profile,
    pub max_turns: u32,
    /// The most the step may cost, when the kernel says.
    pub cost_cap: Option<Money>,
    pub account: &'a AccountId,
    pub places: &'a Places,
    /// The program inside the step image that plays a practice script, when there is one.
    pub step_program: Option<&'a str>,
}

/// The secret or sign-in a launched program needs. A launch names it and never holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Credential {
    /// The account's key, in this variable.
    Key { variable: &'static str },
    /// The account's sign-in folder, mounted writable; this variable names where.
    LoginFolder { variable: &'static str },
}

/// The agent program a step needs, installed on this computer (ADR 0011).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program {
    pub name: &'static str,
    /// Where the folder of the program is mounted, read-only.
    pub mounted_at: &'static str,
}

/// What to run in the step container, and what has to be there for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub command: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Files to put in the input folder before the start: name and content.
    pub inputs: Vec<(String, Vec<u8>)>,
    /// Whether the step gets its role's open network, when its role has one.
    pub network: bool,
    pub credential: Option<Credential>,
    pub program: Option<Program>,
    /// The only hosts the program has to reach, on port 443.
    pub hosts: Vec<&'static str>,
}

/// What an ended container left.
#[derive(Clone, Copy, Debug)]
pub struct Ended<'a> {
    pub exit_code: i64,
    pub log: &'a [u8],
    /// The output folder on this side of the mount. The agent wrote it: nothing in it is
    /// trusted.
    pub output: &'a Path,
    /// The input folder as the step saw it.
    pub input: &'a str,
    pub account: &'a AccountId,
}

/// What the agent did. The runner sets `end` itself when it stopped the container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRan {
    pub end: AgentEnd,
    /// The text of the result file, unparsed.
    pub result: Option<String>,
    pub cost: Money,
    /// False when the program did not get to say what the step cost.
    pub cost_known: bool,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub inputs_opened: Vec<String>,
    pub usage: Vec<AccountReading>,
    /// Lines of the program's stream that could not be read.
    pub broken_lines: u32,
}

/// What a step that is still running has used so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost: Money,
    /// The program has said its cost.
    pub cost_known: bool,
}

/// One thing a running agent's stream said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Started {
        model: String,
        version: String,
    },
    /// The tokens used so far.
    Usage {
        tokens_in: u64,
        tokens_out: u64,
    },
    /// What the step has cost.
    Cost(Money),
    RateLimit {
        window: String,
        percent: Option<u32>,
        resets: Option<Time>,
        rejected: bool,
    },
    ToolDenied {
        tool: String,
    },
    /// A file of the input folder was read with the program's reading tool. Reads through a
    /// shell are not seen.
    InputOpened(String),
    Finished,
}

/// What [`Runtime::watch`] keeps between two pieces of one step's log.
pub struct Watching(pub(crate) Stream);

impl Watching {
    /// `input` is the input folder as the step sees it.
    pub fn new(input: &str) -> Watching {
        Watching(Stream::new(input))
    }
}

pub trait Runtime: Send + Sync {
    fn launch(&self, task: &AgentTask<'_>) -> Launch;
    fn read(&self, ended: Ended<'_>) -> AgentRan;
    /// What the running step has said it used, from its output folder. Nothing for a
    /// program that only says it in its stream.
    fn seen(&self, _output: &Path) -> Seen {
        Seen::default()
    }
    /// The events in the log bytes that are new since the last call. A piece may end in the
    /// middle of a line.
    fn watch(&self, watching: &mut Watching, new: &[u8]) -> Vec<Event>;
}

/// Reads a plain file the agent left. A link, a pipe, a folder or a file that is too large
/// reads as nothing.
pub(crate) fn read_output(folder: &Path, name: &str) -> Option<String> {
    if matches!(name, "" | "." | "..") || name.contains(['/', '\0']) {
        return None;
    }
    let path = folder.join(name);
    if !fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(&path).ok()?;
    file.take(OUTPUT_CAP + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > OUTPUT_CAP {
        return None;
    }
    String::from_utf8(bytes).ok()
}
