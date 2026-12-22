//! The Claude Code program as an agent runtime. ADR 0011 gives every flag and variable with
//! its reason, and what a live run still has to confirm.
//!
//! The stream is read from the documented shapes, not from a recording. It is read line by
//! line; unknown types are ignored and broken lines are counted. The end of a run is decided
//! from structured fields, then `is_error`, then the exit code.

use crate::runtime::{
    AgentRan, AgentTask, Credential, Ended, Event, Launch, Program, RESULT_FILE, Runtime, Watching,
    read_output,
};
use domain::command::{AccountReading, AgentEnd};
use domain::model::account::{Reading, UsageWindow};
use domain::time::{Money, Time};
use domain::types::AccountId;
use serde_json::Value;
use std::collections::BTreeMap;

/// The program's folder inside a step.
const PROGRAM: Program = Program {
    name: "claude-code",
    mounted_at: "/opt/program",
};
/// An empty configuration folder of the step's own, for an account with a key.
const CONFIG_DIR: &str = "/tmp/claude-config";
/// The longest line of the stream that is kept while it arrives.
const LINE_CAP: usize = 16 * 1024 * 1024;
/// The most input files remembered as opened.
const OPENED_CAP: usize = 256;
/// The most tokens one step is believed to have used.
const MOST_TOKENS: u64 = 1_000_000_000_000;
/// The most one step is believed to have cost, in dollars.
const MOST_DOLLARS: f64 = 10_000.0;
/// The most usage windows kept, and the longest name of one or of an input file.
const WINDOW_CAP: usize = 16;
const WINDOW_NAME_CAP: usize = 64;
const PATH_CAP: usize = 512;

/// The switches that keep the program quiet and unchanged.
pub(crate) const QUIET: [(&str, &str); 11] = [
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("DISABLE_TELEMETRY", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
    ("DISABLE_FEEDBACK_COMMAND", "1"),
    ("CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("DISABLE_UPDATES", "1"),
    ("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL", "1"),
    ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "1"),
];

/// Where the program sends what it is given, said on every step so that an image's own
/// settings cannot send the key or the sign-in to another place.
const PINNED: [(&str, &str); 8] = [
    ("ANTHROPIC_BASE_URL", "https://api.anthropic.com"),
    ("ANTHROPIC_AUTH_TOKEN", ""),
    ("ANTHROPIC_CUSTOM_HEADERS", ""),
    ("CLAUDE_CODE_OAUTH_TOKEN", ""),
    ("CLAUDE_CODE_USE_BEDROCK", ""),
    ("CLAUDE_CODE_USE_VERTEX", ""),
    ("CLAUDE_CODE_USE_FOUNDRY", ""),
    ("NODE_TLS_REJECT_UNAUTHORIZED", "1"),
];

/// How the account proves who it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignIn {
    ApiKey,
    /// The program's own sign-in, kept in the account's folder.
    Subscription,
}

#[derive(Clone, Copy, Debug)]
pub struct ClaudeCode {
    pub sign_in: SignIn,
}

impl Runtime for ClaudeCode {
    fn launch(&self, task: &AgentTask<'_>) -> Launch {
        let brief = format!("Read {}/brief.md and do what it says.", task.places.input);
        let turns = task.max_turns.to_string();
        let mut command = vec![format!("{}/claude", PROGRAM.mounted_at)];
        command.extend(
            [
                "-p",
                &brief,
                "--output-format",
                "stream-json",
                "--verbose",
                "--max-turns",
                &turns,
                "--model",
                task.model,
                "--permission-mode",
                "bypassPermissions",
                "--permission-prompts",
                "none",
                "--setting-sources",
                "user",
                "--strict-mcp-config",
                "--no-session-persistence",
            ]
            .map(String::from),
        );
        if let Some(cap) = task.cost_cap {
            let micros = cap.micros().max(0);
            command.push("--max-budget-usd".to_string());
            command.push(format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000));
        }
        let mut env: Vec<(String, String)> = QUIET
            .iter()
            .chain(&PINNED)
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        let (credential, hosts) = match self.sign_in {
            SignIn::ApiKey => {
                env.push(("CLAUDE_CONFIG_DIR".to_string(), CONFIG_DIR.to_string()));
                let key = Credential::Key {
                    variable: "ANTHROPIC_API_KEY",
                };
                (key, vec!["api.anthropic.com"])
            }
            SignIn::Subscription => {
                let folder = Credential::LoginFolder {
                    variable: "CLAUDE_CONFIG_DIR",
                };
                (folder, vec!["api.anthropic.com", "platform.claude.com"])
            }
        };
        Launch {
            command,
            env,
            inputs: Vec::new(),
            // The role decides what the step may reach; this never takes it away.
            network: true,
            credential: Some(credential),
            program: Some(PROGRAM),
            hosts,
        }
    }

    fn read(&self, ended: Ended<'_>) -> AgentRan {
        let mut stream = Stream::new(ended.input);
        let mut events = Vec::new();
        stream.feed(ended.log, &mut events);
        stream.close(&mut events);
        let mut ran = stream.ran(ended.exit_code, ended.account);
        ran.result = read_output(ended.output, RESULT_FILE);
        ran
    }

    fn watch(&self, watching: &mut Watching, new: &[u8]) -> Vec<Event> {
        let mut events = Vec::new();
        watching.0.feed(new, &mut events);
        events
    }
}

/// What has been read of one stream so far.
#[derive(Debug)]
pub(crate) struct Stream {
    input: String,
    partial: Vec<u8>,
    /// Inside a line that grew past the cap.
    skipping: bool,
    /// Tokens in and out of each answer of the model; one answer comes in several lines.
    answers: BTreeMap<String, (u64, u64)>,
    /// Their sum.
    total: (u64, u64),
    opened: Vec<String>,
    result: Option<Value>,
    /// The last error of the main conversation.
    error: Option<String>,
    /// The rate limits that last said no, and until when.
    rejected: BTreeMap<String, Option<Time>>,
    windows: BTreeMap<String, UsageWindow>,
    broken: u32,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Tokens in (with what was written to and read from the cache) and out.
fn tokens(usage: &Value, names: [&str; 4]) -> (u64, u64) {
    let [input, written, read, output] = names;
    let came_in = number(usage, input)
        .saturating_add(number(usage, written))
        .saturating_add(number(usage, read));
    (came_in, number(usage, output))
}

fn add(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
}

const PER_ANSWER: [&str; 4] = [
    "input_tokens",
    "cache_creation_input_tokens",
    "cache_read_input_tokens",
    "output_tokens",
];
const PER_MODEL: [&str; 4] = [
    "inputTokens",
    "cacheCreationInputTokens",
    "cacheReadInputTokens",
    "outputTokens",
];

/// A claimed cost, when it is one a step can have had.
fn money(dollars: f64) -> Option<Money> {
    // A cast from a float saturates, and the range has been checked.
    (0.0..=MOST_DOLLARS)
        .contains(&dollars)
        .then(|| Money::from_micros((dollars * 1_000_000.0).round() as i64))
}

/// The models' own figures, which include what helpers of the program used.
fn per_model(result: &Value) -> Option<&serde_json::Map<String, Value>> {
    result
        .get("modelUsage")
        .and_then(Value::as_object)
        .filter(|models| !models.is_empty())
}

fn cost_of(result: &Value) -> Option<Money> {
    let by_model = per_model(result).map(|models| {
        models
            .values()
            .filter_map(|m| m.get("costUSD").and_then(Value::as_f64))
            .sum::<f64>()
    });
    let total = result.get("total_cost_usd").and_then(Value::as_f64);
    by_model.filter(|c| *c > 0.0).or(total).and_then(money)
}

impl Stream {
    pub(crate) fn new(input: &str) -> Stream {
        Stream {
            input: format!("{input}/"),
            partial: Vec::new(),
            skipping: false,
            answers: BTreeMap::new(),
            total: (0, 0),
            opened: Vec::new(),
            result: None,
            error: None,
            rejected: BTreeMap::new(),
            windows: BTreeMap::new(),
            broken: 0,
        }
    }

    fn feed(&mut self, mut new: &[u8], events: &mut Vec<Event>) {
        while let Some(end) = new.iter().position(|b| *b == b'\n') {
            let (piece, rest) = new.split_at(end);
            new = &rest[1..];
            if self.skipping {
                self.skipping = false;
            } else if self.partial.is_empty() {
                self.line(piece, events);
            } else {
                let mut line = std::mem::take(&mut self.partial);
                line.extend_from_slice(piece);
                self.line(&line, events);
            }
        }
        if !self.skipping {
            self.partial.extend_from_slice(new);
            if self.partial.len() > LINE_CAP {
                self.partial = Vec::new();
                self.skipping = true;
                self.broken = self.broken.saturating_add(1);
            }
        }
    }

    /// The last line may have no line break.
    fn close(&mut self, events: &mut Vec<Event>) {
        let line = std::mem::take(&mut self.partial);
        self.line(&line, events);
    }

    fn line(&mut self, line: &[u8], events: &mut Vec<Event>) {
        if line.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            self.broken = self.broken.saturating_add(1);
            return;
        };
        match (text(&value, "type"), text(&value, "subtype")) {
            (Some("system"), Some("init")) => events.push(Event::Started {
                model: text(&value, "model").unwrap_or_default().to_string(),
                version: text(&value, "claude_code_version")
                    .unwrap_or_default()
                    .to_string(),
            }),
            (Some("system"), Some("permission_denied")) => events.push(Event::ToolDenied {
                tool: text(&value, "tool_name").unwrap_or_default().to_string(),
            }),
            (Some("assistant"), _) => self.assistant(&value, events),
            (Some("rate_limit_event"), _) => self.rate_limit(&value, events),
            (Some("result"), _) => {
                events.extend(cost_of(&value).map(Event::Cost));
                events.push(Event::Finished);
                self.result = Some(value);
            }
            _ => {}
        }
    }

    fn assistant(&mut self, value: &Value, events: &mut Vec<Event>) {
        let main = value.get("parent_tool_use_id").is_none_or(Value::is_null);
        let message = value.get("message").unwrap_or(&Value::Null);
        if main {
            let error = text(value, "error").or_else(|| text(message, "error"));
            self.error = error.map(String::from);
            // The model answered: what was refused before did not stop the run.
            if error.is_none() {
                self.rejected.clear();
            }
        }
        if let (Some(id), Some(usage)) = (text(message, "id"), message.get("usage")) {
            let now = tokens(usage, PER_ANSWER);
            let kept = self.answers.entry(id.to_string()).or_default();
            let most = (kept.0.max(now.0), kept.1.max(now.1));
            if most != *kept {
                let grown = (most.0 - kept.0, most.1 - kept.1);
                *kept = most;
                self.total = add(self.total, grown);
                let (tokens_in, tokens_out) = self.total;
                events.push(Event::Usage {
                    tokens_in,
                    tokens_out,
                });
            }
        }
        let blocks = message.get("content").and_then(Value::as_array);
        for block in blocks.into_iter().flatten() {
            if text(block, "type") != Some("tool_use") || text(block, "name") != Some("Read") {
                continue;
            }
            let path = block.get("input").and_then(|i| text(i, "file_path"));
            let Some(name) = path.and_then(|p| p.strip_prefix(&self.input)) else {
                continue;
            };
            let plain = name.split('/').all(|part| !matches!(part, "" | "." | ".."));
            if plain
                && name.len() <= PATH_CAP
                && self.opened.len() < OPENED_CAP
                && !self.opened.iter().any(|o| o == name)
            {
                self.opened.push(name.to_string());
                events.push(Event::InputOpened(name.to_string()));
            }
        }
    }

    fn rate_limit(&mut self, value: &Value, events: &mut Vec<Event>) {
        let Some(info) = value.get("rate_limit_info") else {
            return;
        };
        let rejected = text(info, "status") == Some("rejected");
        let mut window = text(info, "rateLimitType").unwrap_or("limit").to_string();
        if window.len() > WINDOW_NAME_CAP {
            window = "limit".to_string();
        }
        // Seconds since 1970.
        let resets = info
            .get("resetsAt")
            .and_then(Value::as_i64)
            .filter(|s| *s > 0)
            .map(|s| Time::from_millis(s.saturating_mul(1000)));
        // A share from 0 to 1, shown as at most all of it; a cast from a float saturates.
        let percent = info
            .get("utilization")
            .and_then(Value::as_f64)
            .map(|u| (u * 100.0).round().min(100.0) as u32)
            .or(rejected.then_some(100));
        let room = self.windows.len() < WINDOW_CAP || self.windows.contains_key(&window);
        if !rejected {
            self.rejected.remove(&window);
        } else if self.rejected.len() < WINDOW_CAP {
            self.rejected.insert(window.clone(), resets);
        }
        if let (Some(percent), Some(resets), true) = (percent, resets, room) {
            let one = UsageWindow {
                name: window.clone(),
                percent,
                resets,
            };
            self.windows.insert(window.clone(), one);
        }
        events.push(Event::RateLimit {
            window,
            percent,
            resets,
            rejected,
        });
    }

    fn end(&self, exit_code: i64) -> AgentEnd {
        let result = self.result.as_ref();
        let subtype = result.and_then(|r| text(r, "subtype"));
        let is_error = result
            .and_then(|r| r.get("is_error"))
            .and_then(Value::as_bool);
        let status = result.map_or(0, |r| number(r, "api_error_status"));
        // A run that says it succeeded did, whatever it met on the way.
        if subtype == Some("success") && is_error == Some(false) {
            return AgentEnd::Finished;
        }
        let error = self.error.as_deref();
        let resets = self.rejected.values().copied().flatten().max();
        if !self.rejected.is_empty() || error == Some("rate_limit") || status == 429 {
            return AgentEnd::UsageLimited { resets };
        }
        let refused = matches!(
            error,
            Some(
                "authentication_failed"
                    | "oauth_org_not_allowed"
                    | "account_on_hold"
                    | "billing_error"
                    | "cloud_credential_error"
            )
        );
        if refused || status == 401 {
            return AgentEnd::CredentialRejected;
        }
        if matches!(subtype, Some("error_max_turns" | "error_max_budget_usd")) {
            return AgentEnd::OutOfRoom;
        }
        // A request that failed with no reason given, and a model the account does not have,
        // are not the change's doing.
        let api = result.and_then(|r| text(r, "terminal_reason")) == Some("api_error");
        let unnamed = api && matches!(error, None | Some("unknown"));
        let theirs = matches!(
            error,
            Some("overloaded" | "server_error" | "model_not_found")
        );
        if theirs || unnamed || status >= 500 {
            return AgentEnd::ProviderFailed;
        }
        match (result, is_error) {
            (Some(_), Some(false) | None) if exit_code == 0 => AgentEnd::Finished,
            _ => AgentEnd::Crashed,
        }
    }

    fn ran(&self, exit_code: i64, account: &AccountId) -> AgentRan {
        let result = self.result.as_ref();
        let said = result.and_then(|r| match per_model(r) {
            Some(models) => Some(
                models
                    .values()
                    .map(|m| tokens(m, PER_MODEL))
                    .fold((0, 0), add),
            ),
            None => r.get("usage").map(|u| tokens(u, PER_ANSWER)),
        });
        // A crash can leave zeroed totals: what was seen on the way counts then.
        let zeroed = said.is_none_or(|t| t == (0, 0));
        let (tokens_in, tokens_out) = match said {
            Some(said) if !zeroed => said,
            _ => self.total,
        };
        let cost = result.and_then(cost_of);
        let usage = if self.windows.is_empty() {
            Vec::new()
        } else {
            vec![AccountReading {
                account: account.clone(),
                reading: Reading::Windows(self.windows.values().cloned().collect()),
            }]
        };
        AgentRan {
            end: self.end(exit_code),
            result: None,
            cost: cost.unwrap_or(Money::ZERO),
            cost_known: cost.is_some() && !(zeroed && self.total != (0, 0)),
            tokens_in: tokens_in.min(MOST_TOKENS),
            tokens_out: tokens_out.min(MOST_TOKENS),
            inputs_opened: self.opened.clone(),
            usage,
            broken_lines: self.broken,
        }
    }
}

#[cfg(test)]
#[path = "t_claude.rs"]
mod tests;
