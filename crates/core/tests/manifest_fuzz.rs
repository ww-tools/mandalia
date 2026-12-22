//! Arbitrary text for a project's setup file, which comes from a repository. It runs briefly
//! by default; set the variable that ends in `FUZZ_SECONDS` to run for that long.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use domain::manifest::Manifest;
use domain::names;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use std::time::{Duration, Instant};

const VALID: &str = r#"schema = 1
key = "APP"
default_branch = "main"

[env]
image = "node:26-bookworm"

[[gate]]
id = "types"
stage = "fast"
run = "true"
timeout_min = 5

[[service]]
id = "app"
run = "true"
port = 3000
health = { http = "/healthz", interval_s = 10 }
restart = { max_per_hour = 3 }
route = "/apps/app/"

[[schedule]]
id = "nightly-scan"
cron = "0 3 * * *"
start = { pipeline = "scan" }
overlap = "skip"
catch_up = "one"

[[pipeline]]
id = "scan"

  [[pipeline.step]]
  id = "run"
  executor = "command"
  run = "true"
"#;

fn duration() -> Duration {
    let name = format!("{}FUZZ_SECONDS", names::ENV_PREFIX);
    let seconds = std::env::var(name).ok().and_then(|v| v.parse().ok());
    Duration::from_secs(seconds.unwrap_or(2))
}

fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("0".to_string()),
        Just("-1".to_string()),
        Just(i64::MAX.to_string()),
        Just(i64::MIN.to_string()),
        Just("nan".to_string()),
        Just("true".to_string()),
        Just("\"\"".to_string()),
        Just("\"../..\"".to_string()),
        Just("\"* * * * *\"".to_string()),
        Just("\"99999999999 0 31 2 *\"".to_string()),
        Just("[]".to_string()),
        Just("{}".to_string()),
        Just("[1, \"a\"]".to_string()),
        "\"\\PC{0,30}\"",
        "[ -~]{0,30}",
    ]
}

/// A valid file with some lines given another value, dropped or doubled.
fn mutated() -> impl Strategy<Value = String> {
    let lines = VALID.lines().count();
    prop::collection::vec((0..lines, 0..3u8, value()), 1..5).prop_map(|edits| {
        let mut lines: Vec<String> = VALID.lines().map(str::to_string).collect();
        for (at, how, value) in edits {
            let at = at % lines.len();
            match how {
                0 => {
                    if let Some((key, _)) = lines[at].split_once('=') {
                        lines[at] = format!("{key}= {value}");
                    }
                }
                1 => lines[at] = String::new(),
                _ => {
                    let again = lines[at].clone();
                    lines.insert(at, again);
                }
            }
        }
        lines.join("\n")
    })
}

fn check(text: &str) -> Result<(), TestCaseError> {
    match Manifest::parse_with_warnings(text) {
        // What is accepted says the same when read again.
        Ok(parsed) => prop_assert_eq!(Manifest::parse(text), Ok(parsed.manifest)),
        Err(problems) => {
            prop_assert!(!problems.is_empty(), "refused without saying why");
            prop_assert!(problems.iter().all(|p| !p.message.is_empty()));
        }
    }
    Ok(())
}

#[test]
fn fuzz_a_project_setup_file_is_read_or_refused_with_reasons() {
    check(VALID).unwrap();
    assert_eq!(Manifest::parse(VALID).err(), None);
    for deep in ["a = ", "key = ", "[[gate]]\nrun = "] {
        check(&format!("{deep}{}", "[".repeat(100_000))).unwrap();
        check(&format!("{deep}{}", "{a=".repeat(100_000))).unwrap();
    }
    let mut runner = TestRunner::new(Config {
        cases: 128,
        failure_persistence: None,
        ..Config::default()
    });
    let input = prop_oneof![mutated(), "\\PC{0,200}", "[ -~\\n\\[\\]\"=]{0,200}"];
    let end = Instant::now() + duration();
    loop {
        runner.run(&input, |text| check(&text)).unwrap();
        if Instant::now() >= end {
            break;
        }
    }
}
