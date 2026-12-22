//! The seam between the runner and an agent, and its first implementation: the runtime that
//! plays a script.
//!
//! A runtime does two things. Before the step: [`ScriptedRuntime::launch`] says what to run
//! in the step container. After the container has ended: [`ScriptedRuntime::read`] says how
//! it ended and what result it left. Everything else (the container, the workspace, the
//! commit the branch is at, parsing the result) is the runner's. The Claude Code runtime
//! will be the second implementation and brings the trait with it.
//!
//! The script becomes a shell script, so it runs the same in a step container and in a test.
//! In the step image the program's own `step` command plays it ([`play_command`]).
//!
//! Scripts come from the rules given in memory, then from the files of one folder, each file
//! holding one [`Rule`] as JSON, taken in the order of their names.

use domain::command::{AccountReading, AgentEnd};
use domain::model::account::Reading;
use domain::time::{Money, Time};
use domain::types::{AccountId, Role, TicketId};
use engine::{AdapterError, AgentRuntime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The file in the output folder that holds the agent's result.
pub(crate) const RESULT_FILE: &str = "result.json";
/// The file in the output folder that says why the agent had to stop.
const END_FILE: &str = "agent-end";
/// The file in the output folder that says what the step cost, in millionths.
const COST_FILE: &str = "agent-cost";
/// The file in the input folder that the `step` command plays.
const PLAY_FILE: &str = "script.json";
const OUTPUT_CAP: u64 = 1024 * 1024;

/// The folders as the step sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    pub workspace: String,
    pub input: String,
    pub output: String,
}

/// Which step is being started.
#[derive(Clone, Copy, Debug)]
pub struct Task<'a> {
    pub role: Role,
    pub ticket: Option<&'a TicketId>,
}

/// What to run in the step container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub command: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Files to put in the input folder before the start: name and content.
    pub inputs: Vec<(String, Vec<u8>)>,
    /// Whether the agent program has to reach anything.
    pub network: bool,
}

/// What an ended container left.
#[derive(Clone, Copy, Debug)]
pub struct Ended<'a> {
    pub exit_code: i64,
    pub log: &'a [u8],
    /// The output folder on this side of the mount. The agent wrote it: nothing in it is
    /// trusted.
    pub output: &'a Path,
}

/// What the agent did. The runner sets `end` itself when it stopped the container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRan {
    pub end: AgentEnd,
    /// The text of the result file, unparsed.
    pub result: Option<String>,
    pub cost: Money,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub inputs_opened: Vec<String>,
    pub usage: Vec<AccountReading>,
}

/// How a script ends, in the words of the simulation kit's scripted behaviour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    /// The agent finishes with this result (the text of the result file).
    Result(String),
    /// It finishes and writes no result.
    NoResult,
    /// It says it could not do the work, and why.
    Fail(String),
    /// It never ends.
    Hang,
    /// It dies.
    Crash,
    /// It hits its usage limit, which resets at the given time when known.
    UsageLimit(Option<Time>),
    /// The provider refuses the account's credential.
    Credential,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    /// Seconds to wait before doing anything.
    #[serde(default)]
    pub wait_seconds: u32,
    /// What the step costs, in millionths of the currency unit.
    #[serde(default)]
    pub cost_micros: i64,
    /// Whether the script calls anything. Its step gets a network only then, and only when
    /// its role allows one.
    #[serde(default)]
    pub network: bool,
    /// Files written into the workspace: path inside it, content.
    #[serde(default)]
    pub files: Vec<(String, String)>,
    /// Commit what was written, with this message.
    #[serde(default)]
    pub commit: Option<String>,
    /// Files written into the output folder: name, content.
    #[serde(default)]
    pub outputs: Vec<(String, String)>,
    pub ending: Ending,
}

impl Script {
    pub fn ending(ending: Ending) -> Script {
        Script {
            wait_seconds: 0,
            cost_micros: 0,
            network: false,
            files: Vec::new(),
            commit: None,
            outputs: Vec::new(),
            ending,
        }
    }

    /// What a step no rule names does: it goes well.
    pub fn success(task: Task<'_>) -> Script {
        let subject = task
            .ticket
            .map_or_else(|| "step".to_string(), ToString::to_string);
        let done = |result: &str| Script::ending(Ending::Result(result.to_string()));
        match task.role {
            Role::Implement => Script {
                files: vec![(
                    format!("work/{subject}.txt"),
                    format!("work of {subject}\n"),
                )],
                commit: Some(format!("work of {subject}")),
                ..done(r#"{"outcome":"done","summary":"done","plain_summary":"It works."}"#)
            },
            Role::Review => done(r#"{"findings":[]}"#),
            Role::Diagnose => done(
                r#"{"action":"rewrite","why":"The request was unclear.","body":"A clearer request","criteria":[{"kind":"command","run":"true","says":"It passes."}]}"#,
            ),
            Role::Perform => Script {
                outputs: vec![("result".to_string(), "done\n".to_string())],
                ..done(
                    r#"{"outcome":"done","summary":"done","plain_summary":"It works.","artifacts":["result"]}"#,
                )
            },
            Role::Intake => done(
                r#"{"outcome":"draft","requests":[{"title":"A change","plain_summary":"A change.","body":"A change","criteria":[{"kind":"command","run":"true","says":"It runs."}],"effort":"small"}]}"#,
            ),
            Role::Onboard => {
                done(r#"{"image":"debian:13","checks":[],"notes":"No checks were found."}"#)
            }
        }
    }
}

/// Which steps a script is for.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub role: Option<Role>,
    #[serde(default)]
    pub ticket: Option<TicketId>,
    /// How many times it applies; `None` for always.
    #[serde(default)]
    pub times: Option<u32>,
    pub script: Script,
}

impl Rule {
    fn fits(&self, task: Task<'_>) -> bool {
        self.role.is_none_or(|r| r == task.role)
            && self.ticket.as_ref().is_none_or(|t| Some(t) == task.ticket)
    }
}

#[derive(Debug, Default)]
pub struct ScriptedRuntime {
    rules: Mutex<Vec<Rule>>,
    folder: Option<PathBuf>,
    /// How often each file of the folder was played by this process.
    played: Mutex<BTreeMap<PathBuf, u32>>,
}

/// What the `step` command reads.
#[derive(Serialize, Deserialize)]
struct Play {
    places: Places,
    script: Script,
}

/// The command that plays the script in `file`: the shell and its text.
pub fn play_command(file: &Path) -> Result<Vec<String>, String> {
    let unread = |_| "the practice script cannot be read".to_string();
    let bytes = fs::read(file).map_err(|e| unread(e.to_string()))?;
    let play: Play = serde_json::from_slice(&bytes).map_err(|e| unread(e.to_string()))?;
    let text = shell_script(&play.script, &play.places);
    Ok(vec!["sh".to_string(), "-c".to_string(), text])
}

/// The meters of the practice accounts: they use nothing up and always sign in. Any other
/// account has no adapter in this version.
pub struct PracticeMeters {
    pub accounts: BTreeSet<AccountId>,
}

impl PracticeMeters {
    fn known(&self, account: &AccountId) -> Result<(), AdapterError> {
        if *account == AccountId::scripted() || self.accounts.contains(account) {
            Ok(())
        } else {
            Err(AdapterError::Unavailable(
                "This kind of AI account is not built yet.".to_string(),
            ))
        }
    }
}

impl AgentRuntime for PracticeMeters {
    fn usage(&self, account: &AccountId) -> Result<Reading, AdapterError> {
        self.known(account).map(|()| Reading::Unknown)
    }

    fn probe(&self, account: &AccountId) -> Result<bool, AdapterError> {
        self.known(account).map(|()| true)
    }
}

/// A word the shell takes literally.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// A path that stays below the folder it is written to.
fn inside(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\0')
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn write_file(script: &mut String, folder: &str, path: &str, content: &str) {
    if !inside(path) || content.contains('\0') {
        // A script that cannot be played is a crash the person can read in the log.
        script.push_str("echo 'the script names a file it may not write'; exit 70\n");
        return;
    }
    let target = quoted(&format!("{folder}/{path}"));
    script.push_str(&format!("mkdir -p \"$(dirname {target})\"\n"));
    script.push_str(&format!("printf '%s' {} > {target}\n", quoted(content)));
}

fn shell_script(script: &Script, places: &Places) -> String {
    let mut text = String::from("set -eu\necho 'the practice agent has started'\n");
    if script.wait_seconds > 0 {
        text.push_str(&format!("sleep {}\n", script.wait_seconds));
    }
    for (path, content) in &script.files {
        write_file(&mut text, &places.workspace, path, content);
    }
    if let Some(message) = &script.commit {
        let git = format!(
            "git -c safe.directory='*' -c user.name=agent -c user.email=agent@localhost -C {}",
            quoted(&places.workspace)
        );
        text.push_str(&format!("{git} add -A\n"));
        text.push_str(&format!(
            "{git} commit -q --allow-empty -m {}\n",
            quoted(message)
        ));
    }
    for (path, content) in &script.outputs {
        write_file(&mut text, &places.output, path, content);
    }
    if script.cost_micros > 0 {
        let cost = script.cost_micros.to_string();
        write_file(&mut text, &places.output, COST_FILE, &cost);
    }
    text.push_str("echo 'the practice agent has done its work'\n");
    let end = format!("{}/{END_FILE}", places.output);
    let result = |text: &mut String, json: &str| {
        write_file(text, &places.output, RESULT_FILE, json);
    };
    match &script.ending {
        Ending::Result(json) => result(&mut text, json),
        Ending::NoResult => {}
        Ending::Fail(why) => {
            let json = serde_json::json!({ "outcome": "failed", "summary": why });
            result(&mut text, &json.to_string());
        }
        Ending::Hang =>
        // `exec`: stopping the shell must stop the sleeping too.
        {
            text.push_str("exec sleep 2147483647\n")
        }
        Ending::Crash => text.push_str("echo 'the agent stopped'; exit 70\n"),
        Ending::UsageLimit(resets) => {
            let at = resets.map_or_else(|| "-".to_string(), |t| t.millis().to_string());
            text.push_str(&format!(
                "printf '%s' 'usage_limit {at}' > {}\nexit 75\n",
                quoted(&end)
            ));
        }
        Ending::Credential => text.push_str(&format!(
            "printf '%s' credential > {}\nexit 77\n",
            quoted(&end)
        )),
    }
    text
}

/// Reads a plain file the agent left. A link, a pipe, a folder or a file that is too large
/// reads as nothing.
pub fn read_output(folder: &Path, name: &str) -> Option<String> {
    if !inside(name) || name.contains('/') {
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

fn end_of(exit_code: i64, marker: Option<&str>) -> AgentEnd {
    let mut words = marker.unwrap_or_default().split(' ');
    match (words.next(), words.next()) {
        (Some("usage_limit"), at) => AgentEnd::UsageLimited {
            resets: at.and_then(|t| t.parse().ok()).map(Time::from_millis),
        },
        (Some("credential"), _) => AgentEnd::CredentialRejected,
        _ if exit_code == 0 => AgentEnd::Finished,
        _ => AgentEnd::Crashed,
    }
}

impl ScriptedRuntime {
    pub fn new(rules: Vec<Rule>) -> ScriptedRuntime {
        ScriptedRuntime {
            rules: Mutex::new(rules),
            ..ScriptedRuntime::default()
        }
    }

    /// Plays the rules in the files of this folder; the folder is read at every step.
    pub fn from_folder(folder: PathBuf) -> ScriptedRuntime {
        ScriptedRuntime {
            folder: Some(folder),
            ..ScriptedRuntime::default()
        }
    }

    /// The first file of the folder that fits. A file that cannot be read fails the step and
    /// says which, so that a mistake in a script is not mistaken for success.
    fn in_folder(&self, task: Task<'_>) -> Option<Script> {
        let mut names: Vec<PathBuf> = fs::read_dir(self.folder.as_ref()?)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect();
        names.sort();
        let mut played = self.played.lock().unwrap_or_else(PoisonError::into_inner);
        for name in names {
            let rule = fs::read(&name)
                .ok()
                .and_then(|b| serde_json::from_slice::<Rule>(&b).ok());
            let Some(rule) = rule else {
                let why = format!("the practice script {} cannot be read", name.display());
                return Some(Script::ending(Ending::Fail(why)));
            };
            let used = played.entry(name).or_insert(0);
            if rule.fits(task) && rule.times.is_none_or(|most| *used < most) {
                *used += 1;
                return Some(rule.script);
            }
        }
        None
    }

    /// The first rule that fits is played and counted; without one the step goes well.
    fn pick(&self, task: Task<'_>) -> Script {
        let mut rules = self.rules.lock().unwrap_or_else(PoisonError::into_inner);
        for rule in rules.iter_mut() {
            if !rule.fits(task) || rule.times == Some(0) {
                continue;
            }
            if let Some(left) = rule.times.as_mut() {
                *left -= 1;
            }
            return rule.script.clone();
        }
        drop(rules);
        self.in_folder(task)
            .unwrap_or_else(|| Script::success(task))
    }

    pub fn launch(&self, task: Task<'_>, places: &Places) -> Launch {
        let picked = self.pick(task);
        let script = shell_script(&picked, places);
        Launch {
            command: vec!["sh".to_string(), "-c".to_string(), script],
            network: picked.network,
            env: Vec::new(),
            inputs: Vec::new(),
        }
    }

    /// Like [`launch`](Self::launch), but the step is played by `program step play`, which
    /// is in the step image.
    pub fn launch_through(&self, program: &str, task: Task<'_>, places: &Places) -> Launch {
        let play = Play {
            places: places.clone(),
            script: self.pick(task),
        };
        let network = play.script.network;
        let file = format!("{}/{PLAY_FILE}", places.input);
        Launch {
            command: [program, "step", "play", &file].map(String::from).to_vec(),
            network,
            env: Vec::new(),
            inputs: vec![(
                PLAY_FILE.to_string(),
                serde_json::to_vec(&play).unwrap_or_default(),
            )],
        }
    }

    pub fn read(&self, ended: Ended<'_>) -> AgentRan {
        let marker = read_output(ended.output, END_FILE);
        AgentRan {
            end: end_of(ended.exit_code, marker.as_deref()),
            result: read_output(ended.output, RESULT_FILE),
            cost: read_output(ended.output, COST_FILE)
                .and_then(|t| t.parse().ok())
                .filter(|micros| *micros > 0)
                .map_or(Money::ZERO, Money::from_micros),
            tokens_in: 0,
            tokens_out: 0,
            inputs_opened: Vec::new(),
            usage: Vec::new(),
        }
    }
}

#[cfg(all(test, unix))]
#[path = "t_runtime.rs"]
mod tests;
