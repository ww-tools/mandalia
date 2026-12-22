//! The runtime that plays a script.
//!
//! The script becomes a shell script, so it runs the same in a step container and in a test.
//! In the step image the program's own `step` command plays it ([`play_command`]).
//!
//! Scripts come from the rules given in memory, then from the files of one folder, each file
//! holding one [`Rule`] as JSON, taken in the order of their names.

use crate::runtime::{
    AgentRan, AgentTask, Ended, Event, Launch, Places, RESULT_FILE, Runtime, Seen, Watching,
    read_output,
};
use domain::command::AgentEnd;
use domain::model::account::Reading;
use domain::time::{Money, Time};
use domain::types::{AccountId, Role, TicketId};
use engine::{AdapterError, AgentRuntime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The file in the output folder that says why the agent had to stop.
const END_FILE: &str = "agent-end";
/// The file in the output folder that says what the step cost, in millionths.
const COST_FILE: &str = "agent-cost";
/// The file in the output folder that names the input files the script opened.
const OPENED_FILE: &str = "agent-opened";
/// The file in the input folder that the `step` command plays.
const PLAY_FILE: &str = "script.json";

/// Which step a script is picked for.
#[derive(Clone, Copy, Debug)]
struct Task<'a> {
    role: Role,
    ticket: Option<&'a TicketId>,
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
    /// It runs out of turns or money.
    OutOfRoom,
    /// The provider fails.
    ProviderDown,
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
    /// Input files the script says it read, by name.
    #[serde(default)]
    pub opens: Vec<String>,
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
            opens: Vec::new(),
            ending,
        }
    }

    /// What a step no rule names does: it goes well.
    pub fn success(role: Role, ticket: Option<&TicketId>) -> Script {
        let subject = ticket.map_or_else(|| "step".to_string(), ToString::to_string);
        let done = |result: &str| Script::ending(Ending::Result(result.to_string()));
        match role {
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
    if !script.opens.is_empty() {
        let names = script.opens.join("\n");
        write_file(&mut text, &places.output, OPENED_FILE, &names);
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
        Ending::OutOfRoom => text.push_str(&format!(
            "printf '%s' out_of_room > {}\nexit 1\n",
            quoted(&end)
        )),
        Ending::ProviderDown => text.push_str(&format!(
            "printf '%s' provider > {}\nexit 1\n",
            quoted(&end)
        )),
    }
    text
}

fn end_of(exit_code: i64, marker: Option<&str>) -> AgentEnd {
    let mut words = marker.unwrap_or_default().split(' ');
    match (words.next(), words.next()) {
        (Some("usage_limit"), at) => AgentEnd::UsageLimited {
            resets: at.and_then(|t| t.parse().ok()).map(Time::from_millis),
        },
        (Some("credential"), _) => AgentEnd::CredentialRejected,
        (Some("out_of_room"), _) => AgentEnd::OutOfRoom,
        (Some("provider"), _) => AgentEnd::ProviderFailed,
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
            .unwrap_or_else(|| Script::success(task.role, task.ticket))
    }
}

impl Runtime for ScriptedRuntime {
    /// With a step program the script is played by `program step play`, which is in the
    /// step image; without one it is given to a shell.
    fn launch(&self, task: &AgentTask<'_>) -> Launch {
        let script = self.pick(Task {
            role: task.role,
            ticket: task.ticket,
        });
        let network = script.network;
        let Some(program) = task.step_program else {
            let text = shell_script(&script, task.places);
            return Launch {
                command: vec!["sh".to_string(), "-c".to_string(), text],
                network,
                ..Launch::default()
            };
        };
        let play = Play {
            places: task.places.clone(),
            script,
        };
        let file = format!("{}/{PLAY_FILE}", task.places.input);
        Launch {
            command: [program, "step", "play", &file].map(String::from).to_vec(),
            network,
            inputs: vec![(
                PLAY_FILE.to_string(),
                serde_json::to_vec(&play).unwrap_or_default(),
            )],
            ..Launch::default()
        }
    }

    fn seen(&self, output: &Path) -> Seen {
        let said = read_output(output, COST_FILE)
            .and_then(|t| t.parse().ok())
            .filter(|micros| *micros > 0);
        Seen {
            cost: said.map_or(Money::ZERO, Money::from_micros),
            cost_known: said.is_some(),
            ..Seen::default()
        }
    }

    fn read(&self, ended: Ended<'_>) -> AgentRan {
        let marker = read_output(ended.output, END_FILE);
        AgentRan {
            end: end_of(ended.exit_code, marker.as_deref()),
            result: read_output(ended.output, RESULT_FILE),
            cost: self.seen(ended.output).cost,
            cost_known: true,
            tokens_in: 0,
            tokens_out: 0,
            inputs_opened: read_output(ended.output, OPENED_FILE)
                .map(|t| t.lines().map(String::from).collect())
                .unwrap_or_default(),
            usage: Vec::new(),
            broken_lines: 0,
        }
    }

    /// A script says nothing while it runs.
    fn watch(&self, _watching: &mut Watching, _new: &[u8]) -> Vec<Event> {
        Vec::new()
    }
}

#[cfg(all(test, unix))]
#[path = "t_runtime.rs"]
mod tests;
