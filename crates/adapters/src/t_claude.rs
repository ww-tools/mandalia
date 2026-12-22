//! The Claude Code adapter against fixtures written by hand from the documented shapes (see
//! `fixtures/claude/README.md`). No fixture is a recording and no test here runs the real
//! program, except the live one, which is skipped unless it is handed what it needs.

use super::*;
#[cfg(unix)]
use crate::conformance::{Played, RuntimeCase, RuntimeUnderTest, check_runtime};
use crate::runtime::Places;
use crate::testutil::Temp;
use domain::model::account::Reading;
use domain::names::ENV_PREFIX;
use domain::types::{Profile, Role};
use proptest::prelude::*;
use std::io::Write as _;
use std::path::Path;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/fixtures/claude/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).unwrap()
}

fn places() -> Places {
    Places {
        workspace: "/workspace".into(),
        input: "/in".into(),
        output: "/out".into(),
    }
}

fn task<'a>(account: &'a AccountId, places: &'a Places) -> AgentTask<'a> {
    AgentTask {
        role: Role::Implement,
        ticket: None,
        model: "claude-test-model",
        effort: Profile::Standard,
        max_turns: 40,
        cost_cap: Some(Money::from_micros(2_500_000)),
        account,
        places,
        step_program: None,
    }
}

fn read(log: &[u8], exit_code: i64) -> AgentRan {
    let account = AccountId::parse("main").unwrap();
    let temp = Temp::new();
    ClaudeCode {
        sign_in: SignIn::ApiKey,
    }
    .read(Ended {
        exit_code,
        log,
        output: temp.path(),
        input: "/in",
        account: &account,
    })
}

#[cfg(unix)]
#[test]
fn claude_code_does_what_every_runtime_has_to() {
    let temp = Temp::new();
    let account = AccountId::parse("main").unwrap();
    let places = places();
    let runtime = ClaudeCode {
        sign_in: SignIn::ApiKey,
    };
    // The stand-in for the program: it prints a fixture and writes a result.
    let stand_in = temp.path().join("claude");
    std::fs::write(
        &stand_in,
        "cat \"$FIXTURE\"\n[ -z \"$RESULT\" ] || printf '{}' > \"$RESULT\"\nexit \"$CODE\"\n",
    )
    .unwrap();
    let play = |case: RuntimeCase, launch: &Launch| {
        let (name, code, result) = match case {
            RuntimeCase::Finishes => ("success", 0, true),
            RuntimeCase::NoResult => ("success", 0, false),
            RuntimeCase::UsageLimit => ("usage_limit", 1, false),
            RuntimeCase::UsageLimitNoReset => ("usage_limit_no_reset", 1, false),
            RuntimeCase::Credential => ("credential", 1, false),
            RuntimeCase::OutOfRoom => ("max_turns", 1, false),
            RuntimeCase::ProviderDown => ("overloaded", 1, false),
            RuntimeCase::Crash => ("cut_off", 137, false),
        };
        let output = temp.path().join("out");
        let _ = std::fs::remove_dir_all(&output);
        std::fs::create_dir_all(&output).map_err(|e| e.to_string())?;
        let fixtures = format!("{}/fixtures/claude", env!("CARGO_MANIFEST_DIR"));
        let written = result.then(|| output.join(RESULT_FILE).display().to_string());
        let done = std::process::Command::new("sh")
            .arg(&stand_in)
            .args(&launch.command[1..])
            .env("FIXTURE", format!("{fixtures}/{name}.jsonl"))
            .env("RESULT", written.unwrap_or_default())
            .env("CODE", code.to_string())
            .output()
            .map_err(|e| e.to_string())?;
        Ok(Played {
            exit_code: i64::from(done.status.code().unwrap_or(-1)),
            log: done.stdout,
            output,
        })
    };
    check_runtime(&RuntimeUnderTest {
        runtime: &runtime,
        task: task(&account, &places),
        play: &play,
    })
    .unwrap();
}

#[test]
fn the_launch_is_the_one_the_decision_record_gives() {
    let account = AccountId::parse("main").unwrap();
    let places = places();
    let key = ClaudeCode {
        sign_in: SignIn::ApiKey,
    }
    .launch(&task(&account, &places));
    let command = key.command.join(" ");
    assert!(command.starts_with("/opt/program/claude -p "), "{command}");
    assert!(command.contains("/in/brief.md"));
    for part in [
        "--output-format stream-json --verbose",
        "--max-turns 40",
        "--model claude-test-model",
        "--permission-mode bypassPermissions",
        "--permission-prompts none",
        "--setting-sources user",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--max-budget-usd 2.500000",
    ] {
        assert!(command.contains(part), "{part}");
    }
    assert!(!command.contains("--bare"));
    let names: Vec<&str> = key.env.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"DISABLE_UPDATES"));
    assert!(names.contains(&"CLAUDE_CODE_SUBPROCESS_ENV_SCRUB"));
    assert!(names.contains(&"CLAUDE_CONFIG_DIR"));
    assert!(!names.contains(&"CLAUDE_CODE_RETRY_WATCHDOG"));
    assert!(
        !names.contains(&"ANTHROPIC_API_KEY"),
        "a launch holds no key"
    );
    assert_eq!(key.hosts, ["api.anthropic.com"]);
    // A role with an open network keeps it; a role without one has none anyway.
    assert!(key.network);

    let login = ClaudeCode {
        sign_in: SignIn::Subscription,
    }
    .launch(&task(&account, &places));
    assert!(matches!(
        login.credential,
        Some(Credential::LoginFolder { .. })
    ));
    assert!(!login.env.iter().any(|(n, _)| n == "CLAUDE_CONFIG_DIR"));
}

#[test]
fn l08_an_images_own_settings_cannot_send_the_key_or_the_sign_in_elsewhere() {
    let (account, places) = (AccountId::parse("main").unwrap(), places());
    for sign_in in [SignIn::ApiKey, SignIn::Subscription] {
        let launch = ClaudeCode { sign_in }.launch(&task(&account, &places));
        // What a container is made with wins over what its image sets.
        for (name, value) in [
            ("ANTHROPIC_BASE_URL", "https://api.anthropic.com"),
            ("ANTHROPIC_AUTH_TOKEN", ""),
            ("ANTHROPIC_CUSTOM_HEADERS", ""),
            ("CLAUDE_CODE_OAUTH_TOKEN", ""),
            ("CLAUDE_CODE_USE_BEDROCK", ""),
            ("CLAUDE_CODE_USE_VERTEX", ""),
            ("CLAUDE_CODE_USE_FOUNDRY", ""),
            ("NODE_TLS_REJECT_UNAUTHORIZED", "1"),
        ] {
            let found: Vec<&str> = launch
                .env
                .iter()
                .filter(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
                .collect();
            assert_eq!(found, [value], "{name} {sign_in:?}");
        }
    }
}

#[test]
fn a_good_run_is_counted_from_the_models_figures() {
    let ran = read(&fixture("success"), 1);
    // The exit code alone does not turn a success into a failure.
    assert_eq!(ran.end, AgentEnd::Finished);
    assert_eq!(ran.cost, Money::from_micros(1_500_000));
    assert_eq!((ran.tokens_in, ran.tokens_out), (6_200, 300));
    assert_eq!(ran.inputs_opened, ["brief.md"]);
    assert_eq!(ran.broken_lines, 0);
    assert_eq!(ran.usage.len(), 1);
}

#[test]
fn a_run_with_no_result_line_is_a_crash_with_what_was_seen() {
    let ran = read(&fixture("cut_off"), 0);
    assert_eq!(ran.end, AgentEnd::Crashed);
    assert!(!ran.cost_known);
    assert_eq!((ran.tokens_in, ran.tokens_out), (1_000, 40));
    let empty = read(b"", 0);
    assert_eq!((empty.end, empty.cost_known), (AgentEnd::Crashed, false));
}

#[test]
fn several_megabytes_on_one_line_and_a_missing_first_line_are_coped_with() {
    let long = "x".repeat(5 * 1024 * 1024);
    let mut log =
        format!("{{\"type\":\"user\",\"message\":{{\"content\":\"{long}\"}}}}\n").into_bytes();
    let good = fixture("success");
    let second = good.iter().position(|b| *b == b'\n').unwrap() + 1;
    log.extend_from_slice(&good[second..]);
    let ran = read(&log, 0);
    assert_eq!((ran.end, ran.broken_lines), (AgentEnd::Finished, 0));

    let mut endless = vec![b'x'; LINE_CAP + 2];
    endless.push(b'\n');
    endless.extend_from_slice(&good);
    let runtime = ClaudeCode {
        sign_in: SignIn::ApiKey,
    };
    let mut watching = Watching::new("/in");
    let events: Vec<Event> = endless
        .chunks(65_536)
        .flat_map(|piece| runtime.watch(&mut watching, piece))
        .collect();
    assert_eq!(events.last(), Some(&Event::Finished));
    assert_eq!(watching.0.broken, 1);
}

#[test]
fn the_last_line_needs_no_line_break() {
    let mut log = fixture("success");
    assert_eq!(log.pop(), Some(b'\n'));
    let ran = read(&log, 0);
    assert_eq!((ran.end, ran.cost_known), (AgentEnd::Finished, true));
}

#[test]
fn what_is_watched_says_what_happens_as_it_happens() {
    let runtime = ClaudeCode {
        sign_in: SignIn::ApiKey,
    };
    let mut watching = Watching::new("/in");
    let events = runtime.watch(&mut watching, &fixture("success"));
    assert!(matches!(&events[0], Event::Started { model, .. } if model == "claude-test-model"));
    for event in [
        Event::InputOpened("brief.md".into()),
        Event::ToolDenied {
            tool: "WebFetch".into(),
        },
        Event::Cost(Money::from_micros(1_500_000)),
        Event::Usage {
            tokens_in: 1_000,
            tokens_out: 40,
        },
        Event::Finished,
    ] {
        assert!(events.contains(&event), "{event:?}");
    }
}

fn result_line(more: &str) -> Vec<u8> {
    format!("{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false{more}}}\n")
        .into_bytes()
}

#[test]
fn a_cost_that_cannot_be_is_not_known_and_tokens_are_bounded() {
    for claim in ["", ",\"total_cost_usd\":-3", ",\"total_cost_usd\":1e300"] {
        let ran = read(&result_line(claim), 0);
        assert_eq!((ran.cost, ran.cost_known), (Money::ZERO, false), "{claim}");
    }
    let zero = read(&result_line(",\"total_cost_usd\":0"), 0);
    assert!(zero.cost_known);
    let most = u64::MAX;
    let usage = format!(",\"usage\":{{\"input_tokens\":{most},\"output_tokens\":{most}}}");
    let ran = read(&result_line(&usage), 0);
    // The store adds these up; a sum of them must stay a number it can hold.
    assert!(ran.tokens_in <= MOST_TOKENS && ran.tokens_out <= MOST_TOKENS);
}

#[test]
fn an_error_the_run_got_past_does_not_blame_the_provider_for_a_later_crash() {
    let answer = "{\"type\":\"assistant\",\"message\":{\"id\":\"m9\",\"content\":[]}}\n";
    for name in ["overloaded", "usage_limit"] {
        let mut log = fixture(name);
        let last = log[..log.len() - 1]
            .iter()
            .rposition(|b| *b == b'\n')
            .unwrap();
        log.truncate(last + 1);
        log.extend_from_slice(answer.as_bytes());
        assert_eq!(read(&log, 137).end, AgentEnd::Crashed, "{name}");
    }
}

#[test]
fn another_window_that_allows_does_not_lift_a_refused_one() {
    let log = concat!(
        "{\"type\":\"rate_limit_event\",\"rate_limit_info\":{\"status\":\"rejected\",",
        "\"rateLimitType\":\"five_hour\",\"resetsAt\":1800000000}}\n",
        "{\"type\":\"rate_limit_event\",\"rate_limit_info\":{\"status\":\"allowed\",",
        "\"rateLimitType\":\"seven_day\",\"resetsAt\":1800500000,\"utilization\":7}}\n",
    );
    let ran = read(log.as_bytes(), 1);
    let resets = Some(Time::from_millis(1_800_000_000_000));
    assert_eq!(ran.end, AgentEnd::UsageLimited { resets });
    let Some(Reading::Windows(windows)) = ran.usage.first().map(|u| &u.reading) else {
        panic!("{:?}", ran.usage);
    };
    assert!(windows.iter().all(|w| w.percent <= 100), "{windows:?}");
}

#[test]
fn a_failure_of_the_provider_or_the_account_is_not_the_tickets() {
    let failed = |error: &str, more: &str| {
        let log = format!(
            "{{\"type\":\"assistant\",\"error\":\"{error}\",\"message\":{{}}}}\n\
             {{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":true{more}}}\n"
        );
        read(log.as_bytes(), 1).end
    };
    assert_eq!(failed("model_not_found", ""), AgentEnd::ProviderFailed);
    assert_eq!(
        failed("cloud_credential_error", ""),
        AgentEnd::CredentialRejected
    );
    let api = ",\"terminal_reason\":\"api_error\"";
    assert_eq!(failed("unknown", api), AgentEnd::ProviderFailed);
    assert_eq!(failed("invalid_request", api), AgentEnd::Crashed);
}

#[test]
fn what_a_stream_can_make_the_kernel_keep_is_bounded() {
    let mut log = String::new();
    for n in 0..100 {
        log.push_str(&format!(
            "{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"rateLimitType\":\"w{n}\",\
             \"resetsAt\":1800000000,\"utilization\":0.1}}}}\n"
        ));
    }
    let long = "a".repeat(100_000);
    log.push_str(&format!(
        "{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\
         \"name\":\"Read\",\"input\":{{\"file_path\":\"/in/{long}\"}}}}]}}}}\n"
    ));
    let ran = read(log.as_bytes(), 1);
    assert!(ran.inputs_opened.is_empty());
    let Some(Reading::Windows(windows)) = ran.usage.first().map(|u| &u.reading) else {
        panic!("{:?}", ran.usage);
    };
    assert!(windows.len() <= 16, "{}", windows.len());
}

proptest! {
    #[test]
    fn fuzz_any_bytes_are_read_without_harm(
        log in proptest::collection::vec(any::<u8>(), 0..2048),
        code in any::<i64>(),
    ) {
        read(&log, code);
    }

    #[test]
    fn fuzz_pieces_of_a_stream_are_read_the_same_however_they_arrive(
        cuts in proptest::collection::vec(1_usize..200, 1..20),
        junk in "[a-z{}\\[\\]\":,0-9\\n]{0,80}",
    ) {
        let mut log = junk.into_bytes();
        log.push(b'\n');
        log.extend(fixture("success"));
        let runtime = ClaudeCode { sign_in: SignIn::ApiKey };
        let mut whole = Watching::new("/in");
        let expected = runtime.watch(&mut whole, &log);
        let mut pieces = Watching::new("/in");
        let mut got = Vec::new();
        let mut rest = log.as_slice();
        for cut in cuts.iter().cycle() {
            if rest.is_empty() {
                break;
            }
            let (now, later) = rest.split_at((*cut).min(rest.len()));
            got.extend(runtime.watch(&mut pieces, now));
            rest = later;
        }
        prop_assert_eq!(got, expected);
    }

    #[test]
    fn fuzz_any_values_in_known_places_are_read_without_harm(
        kind in prop_oneof!["assistant", "result", "rate_limit_event", "system"],
        number in any::<f64>(),
        whole in any::<i64>(),
        word in ".{0,40}",
    ) {
        let line = serde_json::json!({
            "type": kind, "subtype": word, "is_error": whole, "error": word,
            "total_cost_usd": number, "api_error_status": whole,
            "modelUsage": { "m": { "inputTokens": u64::MAX, "outputTokens": whole, "costUSD": number } },
            "rate_limit_info": { "status": word, "resetsAt": whole, "utilization": number },
            "message": { "id": word, "usage": { "input_tokens": u64::MAX, "cache_read_input_tokens": u64::MAX },
                "content": [ { "type": "tool_use", "name": "Read", "input": { "file_path": word } } ] },
        });
        let text = format!("{line}\n{line}\n");
        read(text.as_bytes(), whole);
    }
}

/// The one test that runs the real program. It needs the program and a key handed to it by
/// its own variables; without them it does nothing and says so.
#[test]
fn live_smoke_of_the_real_program() {
    let program_var = format!("{ENV_PREFIX}LIVE_CLAUDE_PROGRAM");
    let key_var = format!("{ENV_PREFIX}LIVE_CLAUDE_KEY");
    let model_var = format!("{ENV_PREFIX}LIVE_CLAUDE_MODEL");
    let [Ok(program), Ok(key), Ok(model)] = [&program_var, &key_var, &model_var].map(std::env::var)
    else {
        // Written past the test harness, which hides what a passing test prints.
        let _ = writeln!(
            std::io::stderr(),
            "skipped: the live Claude Code test is NOT verified; it runs only with \
             {program_var}, {key_var} and {model_var}"
        );
        return;
    };
    let temp = Temp::new();
    let folder = |name: &str| {
        let path = temp.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path.display().to_string()
    };
    let places = Places {
        workspace: folder("workspace"),
        input: folder("in"),
        output: folder("out"),
    };
    let brief = format!(
        "Write the text {{\"ok\":true}} to the file {}/result.json.\n",
        places.output
    );
    std::fs::write(Path::new(&places.input).join("brief.md"), brief).unwrap();
    let account = AccountId::parse("main").unwrap();
    let runtime = ClaudeCode {
        sign_in: SignIn::ApiKey,
    };
    let mut one = task(&account, &places);
    one.model = &model;
    one.max_turns = 5;
    let launch = runtime.launch(&one);
    let done = std::process::Command::new(program)
        .args(&launch.command[1..])
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", folder("home"))
        .envs(launch.env.iter().cloned())
        .env("CLAUDE_CONFIG_DIR", folder("config"))
        .env("ANTHROPIC_API_KEY", key)
        .current_dir(&places.workspace)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let ran = runtime.read(Ended {
        exit_code: i64::from(done.status.code().unwrap_or(-1)),
        log: &done.stdout,
        output: Path::new(&places.output),
        input: &places.input,
        account: &account,
    });
    assert_eq!(ran.end, AgentEnd::Finished);
    assert!(ran.result.is_some() && ran.cost_known);
    assert_eq!(ran.inputs_opened, ["brief.md"]);
}
