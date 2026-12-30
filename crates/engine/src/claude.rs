//! Claude Code: how it is started and how its output is read.
use chrono::{DateTime, TimeZone, Utc};
use domain::{Model, StepKind};
use serde_json::Value;
use std::collections::BTreeSet;
use store::work::Spent;

pub fn effort(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Diagnose => "high",
        StepKind::Fill => "low",
        StepKind::Plan | StepKind::Tickets | StepKind::Build | StepKind::Review | StepKind::Sort | StepKind::Check | StepKind::Merge | StepKind::Release | StepKind::Version | StepKind::Hunt => {
            "medium"
        }
    }
}

/// The container is the boundary, so nothing asks for permission. Never `--bare`: it ignores the sign-in.
pub fn command(model: Model, effort: &str) -> Vec<String> {
    let mut c: Vec<String> = [
        "/opt/claude/bin/claude",
        "-p",
        "Read /in/brief.md and do what it says.",
        "--output-format",
        "stream-json",
        "--verbose",
        // A long answer is otherwise silent until it is whole, and silence is taken for a hang.
        "--include-partial-messages",
        "--model",
        model.as_str(),
        "--effort",
        effort,
    ]
    .map(String::from)
    .to_vec();
    c.extend(
        [
            "--max-turns",
            "250",
            "--permission-mode",
            "bypassPermissions",
            "--permission-prompts",
            "none",
            "--setting-sources",
            "user",
            "--strict-mcp-config",
            // Only work on files, and helpers for it. Nothing that reaches into the person's account, such as making cloud tasks.
            "--tools",
            "Bash,Read,Write,Edit,Glob,Grep,Task",
            "--no-session-persistence",
        ]
        .map(String::from),
    );
    c
}

pub fn env() -> Vec<(String, String)> {
    [
        ("CLAUDE_CONFIG_DIR", "/claude"),
        ("DISABLE_AUTOUPDATER", "1"),
        ("DISABLE_UPDATES", "1"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        // It would otherwise stop helpers 10 minutes after the worker's last words, throw their work
        // away and call that success. The step's own limits end one that hangs.
        ("CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS", "0"),
        ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
        // A key would silently take the place of the person's sign-in.
        ("ANTHROPIC_API_KEY", ""),
        ("ANTHROPIC_AUTH_TOKEN", ""),
        ("CLAUDE_CODE_OAUTH_TOKEN", ""),
    ]
    .map(|(a, b)| (a.to_owned(), b.to_owned()))
    .to_vec()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    Finished,
    Usage(Option<DateTime<Utc>>),
    SignIn,
    /// The service or the computer, not the work.
    Trouble(String),
    /// It ran out of turns or stopped with an error of its own.
    GaveUp(String),
    NoModel,
}

/// Everything learned from the stream so far. Lines that are not understood are ignored.
#[derive(Default, Debug)]
pub struct Reader {
    pub spent: Spent,
    pub ending: Option<Ending>,
    /// A `result` line was the last one read.
    pub resting: bool,
    pub readings: Vec<(String, f64, Option<DateTime<Utc>>)>,
    refused_until: Option<Option<DateTime<Utc>>>,
    /// Helpers that were started and have neither finished nor failed. One that was stopped stays.
    working: BTreeSet<String>,
    /// Those of them the worker or the program stopped.
    stopped: BTreeSet<String>,
    /// All that were started.
    helpers: BTreeSet<String>,
}

fn time(v: &Value) -> Option<DateTime<Utc>> {
    v.as_i64().and_then(|s| Utc.timestamp_opt(s, 0).single())
}

impl Reader {
    /// What is being done, in words, when the line tells.
    pub fn line(&mut self, line: &str) -> Option<String> {
        self.resting = false;
        let v: Value = serde_json::from_str(line).ok()?;
        match v["type"].as_str()? {
            "rate_limit_event" => {
                let i = &v["rate_limit_info"];
                let resets = time(&i["resetsAt"]);
                for (name, w) in i["unifiedWindows"].as_object().into_iter().flatten() {
                    if let Some(u) = w["utilization"].as_f64() {
                        self.readings.push((name.clone(), u.clamp(0.0, 1.0), time(&w["resetsAt"])));
                    }
                }
                self.refused_until = (i["status"].as_str() == Some("rejected")).then_some(resets);
                None
            }
            "system" => {
                self.helper(&v);
                None
            }
            "assistant" => {
                // Only the worker's own words show that it got past a limit: not a helper's, and not
                // the program's own "you've hit your limit".
                if v["parent_tool_use_id"].is_null() && v["message"]["model"].as_str() != Some("<synthetic>") {
                    self.refused_until = None;
                }
                v["message"]["content"].as_array()?.iter().rev().find_map(doing)
            }
            "result" => {
                self.resting = true;
                // There is one of these each time the worker comes to rest, also while its helpers work.
                let (tokens_in, tokens_out) = tokens(&v);
                self.spent = Spent { tokens_in, tokens_out, cost: v["total_cost_usd"].as_f64(), helpers: self.spent.helpers };
                // One in which nothing was done says nothing about how the step ended.
                if !(v["num_turns"] == 0 && v["is_error"] != true && self.ending.is_some()) {
                    self.ending = Some(self.ending(&v));
                }
                None
            }
            _ => None,
        }
    }

    pub fn helpers_working(&self) -> bool {
        !self.working.is_empty()
    }

    /// A helper that may be writing now. Claude Code prints nothing of a background helper's answer
    /// until it is whole, so its silence says nothing.
    pub fn helpers_at_work(&self) -> bool {
        !self.working.is_subset(&self.stopped)
    }

    /// What the program says about a helper. It says much the same about a helper's commands.
    fn helper(&mut self, v: &Value) {
        let Some(id) = v["task_id"].as_str() else { return };
        match v["subtype"].as_str() {
            Some("task_started") if v["task_type"] == "local_agent" => {
                self.helpers.insert(id.to_owned());
                self.working.insert(id.to_owned());
                self.stopped.remove(id);
                self.spent.helpers = i32::try_from(self.helpers.len()).unwrap_or(i32::MAX);
            }
            Some("task_notification") if matches!(v["status"].as_str(), Some("completed" | "failed")) => {
                self.working.remove(id);
            }
            Some("task_notification") if v["status"] == "stopped" => {
                self.stopped.insert(id.to_owned());
            }
            _ => {}
        }
    }

    fn ending(&self, v: &Value) -> Ending {
        let text = v["result"].as_str().unwrap_or("").to_owned();
        if v["is_error"].as_bool() != Some(true) && v["subtype"].as_str() == Some("success") {
            return Ending::Finished;
        }
        let low = text.to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| low.contains(w));
        if let Some(until) = self.refused_until {
            Ending::Usage(until)
        } else if has(&["usage limit", "hit your limit", "rate limit", "rate_limit"]) {
            Ending::Usage(None)
        } else if has(&["/login", "authentication", "oauth", "not logged in", "401", "log in"]) {
            Ending::SignIn
        } else if has(&["model_not_found", "not have access to", "issue with the selected model", "404"]) {
            Ending::NoModel
        } else if has(&["overloaded", "api error: 5", "internal server", "econn", "timed out", "connection", "eai_again", "can't reach", "internet"]) {
            Ending::Trouble(text)
        } else {
            Ending::GaveUp(if text.is_empty() { v["subtype"].as_str().unwrap_or("stopped").to_owned() } else { text })
        }
    }
}

/// Tokens in and out so far. `modelUsage` adds up the whole run with its helpers; `usage` is only
/// the worker's last stretch.
fn tokens(v: &Value) -> (i64, i64) {
    let of = |u: &Value, keys: &[&str]| keys.iter().filter_map(|k| u[*k].as_i64()).sum::<i64>();
    match v["modelUsage"].as_object().filter(|m| !m.is_empty()) {
        Some(models) => models.values().fold((0, 0), |(i, o), m| (i + of(m, &["inputTokens", "cacheCreationInputTokens", "cacheReadInputTokens"]), o + of(m, &["outputTokens"]))),
        None => (of(&v["usage"], &["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]), of(&v["usage"], &["output_tokens"])),
    }
}

fn doing(c: &Value) -> Option<String> {
    let name = c["name"].as_str()?;
    let i = &c["input"];
    let file = |k: &str| i[k].as_str().and_then(|p| p.rsplit('/').next()).unwrap_or("a file").to_owned();
    Some(match name {
        "Read" => format!("Reading {}", file("file_path")),
        "Write" => format!("Writing {}", file("file_path")),
        "Edit" => format!("Changing {}", file("file_path")),
        "Grep" | "Glob" => "Looking through the files".into(),
        "Bash" => match i["description"].as_str() {
            Some(d) => d.chars().take(120).collect(),
            None => "Running a command".into(),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(lines: &[&str]) -> Option<Ending> {
        let mut r = Reader::default();
        for l in lines {
            r.line(l);
        }
        r.ending
    }

    #[test]
    fn a_usage_limit_is_not_mistaken_for_failed_work() {
        let limit = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1798190000,"rateLimitType":"five_hour","utilization":1}}"#;
        let result = r#"{"type":"result","subtype":"success","is_error":true,"result":"stopped"}"#;
        assert!(matches!(end(&[limit, result]), Some(Ending::Usage(Some(_)))));
    }

    /// The figures are not where the documentation of the last version put them.
    #[test]
    fn both_usage_windows_are_read_from_a_real_line() {
        let mut r = Reader::default();
        r.line(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":1798234200,"rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":0,"resetsAt":1798234200,"status":"allowed"},"seven_day":{"utilization":0.26,"resetsAt":1798603200,"status":"allowed"}}}}"#);
        let got: Vec<(&str, f64)> = r.readings.iter().map(|x| (x.0.as_str(), x.1)).collect();
        assert_eq!(got, [("five_hour", 0.0), ("seven_day", 0.26)]);
    }

    #[test]
    fn a_limit_that_was_got_past_no_longer_counts() {
        let limit = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"five_hour"}}"#;
        let more = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"on"}]}}"#;
        assert_eq!(end(&[limit, more, r#"{"type":"result","subtype":"success","is_error":false}"#]), Some(Ending::Finished));
    }

    #[test]
    fn an_expired_sign_in_is_told_apart() {
        assert_eq!(end(&[r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#]), Some(Ending::SignIn));
    }

    /// Seen when an update cut a running step off; it was held against the ticket.
    #[test]
    fn a_lost_network_is_not_failed_work() {
        let line = r#"{"type":"result","subtype":"success","is_error":true,"result":"API Error: Can't reach the API server — check your internet or DNS (EAI_AGAIN)"}"#;
        assert!(matches!(end(&[line]), Some(Ending::Trouble(_))));
    }

    #[test]
    fn helpers_are_waited_for_however_long_they_take() {
        assert!(env().contains(&("CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS".into(), "0".into())));
    }

    /// The lines are cut down from what Claude Code 2.1.358 printed with two helpers.
    #[test]
    fn helpers_are_counted_with_what_they_used() {
        let started = |id: &str, kind: &str| format!(r#"{{"type":"system","subtype":"task_started","task_id":"{id}","task_type":"{kind}"}}"#);
        let told = |id: &str, status: &str| format!(r#"{{"type":"system","subtype":"task_notification","task_id":"{id}","status":"{status}"}}"#);
        let result = |turns: i32, cost: f64, all: i32| {
            format!(
                r#"{{"type":"result","subtype":"success","is_error":false,"num_turns":{turns},"total_cost_usd":{cost},"usage":{{"input_tokens":1,"output_tokens":1}},"modelUsage":{{"a":{{"inputTokens":{all},"cacheReadInputTokens":5,"outputTokens":30}},"b":{{"inputTokens":100,"outputTokens":3}}}}}}"#
            )
        };
        let mut r = Reader::default();
        for l in [started("one", "local_agent"), started("two", "local_agent"), started("cmd", "local_bash"), result(3, 0.2, 400)] {
            r.line(&l);
        }
        assert!(r.helpers_working() && r.helpers_at_work());
        r.line(&told("one", "completed"));
        r.line(&told("two", "stopped"));
        assert!(r.helpers_working(), "a helper that was stopped did not finish");
        assert!(!r.helpers_at_work(), "and writes no more");
        r.line(&told("two", "failed"));
        r.line(&result(1, 0.5, 600));
        assert!(!r.helpers_working());
        assert_eq!((r.spent.helpers, r.spent.tokens_in, r.spent.tokens_out, r.spent.cost), (2, 705, 33, Some(0.5)));
    }

    #[test]
    fn a_limit_reached_by_helpers_stays_reached() {
        let limit = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1798190000}}"#;
        let helper = r#"{"type":"assistant","parent_tool_use_id":"t1","message":{"model":"claude-sonnet-5-6","content":[]}}"#;
        let own = r#"{"type":"assistant","parent_tool_use_id":null,"message":{"model":"<synthetic>","content":[]}}"#;
        let stopped = r#"{"type":"result","subtype":"success","is_error":true,"num_turns":1,"result":"You've hit your limit"}"#;
        let nothing = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":""}"#;
        assert!(matches!(end(&[limit, helper, own, stopped, nothing]), Some(Ending::Usage(Some(_)))));
    }

    #[test]
    fn rubbish_is_ignored() {
        assert_eq!(end(&["", "{", "null", "[1]", r#"{"type":7}"#, r#"{"type":"assistant"}"#]), None);
    }
}
