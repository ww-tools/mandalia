//! Arbitrary text for the settings file and the personal file, which a person edits by hand.
//! It runs briefly by default; set the variable that ends in `FUZZ_SECONDS` to run for that
//! long.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use config::{Change, Config, KEYS, Personal};
use domain::names;
use proptest::prelude::*;
use proptest::test_runner::{Config as Cases, TestRunner};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn duration() -> Duration {
    let name = format!("{}FUZZ_SECONDS", names::ENV_PREFIX);
    let seconds = std::env::var(name).ok().and_then(|v| v.parse().ok());
    Duration::from_secs(seconds.unwrap_or(2))
}

fn written() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("0".to_string()),
        Just("-1".to_string()),
        Just(i64::MAX.to_string()),
        Just(i64::MIN.to_string()),
        Just("1e400".to_string()),
        Just("nan".to_string()),
        Just("true".to_string()),
        Just("\"\"".to_string()),
        Just("\"25:99\"".to_string()),
        Just("[]".to_string()),
        Just("{}".to_string()),
        "\"\\PC{0,30}\"",
        "[ -~]{0,30}",
    ]
}

/// A whole valid file with some lines given another value, dropped or doubled.
fn mutated(valid: String) -> impl Strategy<Value = String> {
    let lines = valid.lines().count();
    prop::collection::vec((0..lines, 0..3u8, written()), 1..5).prop_map(move |edits| {
        let mut lines: Vec<String> = valid.lines().map(str::to_string).collect();
        for (at, how, value) in edits {
            let at = at % lines.len();
            match how {
                0 => {
                    let line = lines[at].trim_start_matches(['#', ' ']).to_string();
                    if let Some((key, _)) = line.split_once('=') {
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

fn change() -> impl Strategy<Value = Change> {
    let path = prop_oneof![
        (0..KEYS.len()).prop_map(|i| KEYS[i].path.to_string()),
        "[a-z_.]{0,30}",
    ];
    let value = prop_oneof![
        Just(Value::Null),
        Just(json!(0)),
        Just(json!(-1)),
        Just(json!(u64::MAX)),
        Just(json!(1.5)),
        Just(json!(true)),
        Just(json!([])),
        Just(json!({ "a": 1 })),
        "\\PC{0,30}".prop_map(Value::from),
    ];
    prop_oneof![
        (path.clone(), value).prop_map(|(path, value)| Change::Set { path, value }),
        path.prop_map(|path| Change::Reset { path }),
    ]
}

fn check(text: &str, changes: &[Change]) -> Result<(), TestCaseError> {
    let parsed = config::parse(text);
    prop_assert!(parsed.problems.iter().all(|p| !p.message.is_empty()));
    if parsed.problems.is_empty() {
        let _ = config::policy_of(&parsed.config);
        let _ = config::fingerprint(&parsed.config);
    }
    // A change either gives a file with nothing wrong in it, or says why not.
    match config::patch(text, changes) {
        Ok(next) => {
            let problems = config::parse(&next).problems;
            prop_assert!(problems.is_empty(), "{problems:?} in {next}");
        }
        Err(problems) => prop_assert!(!problems.is_empty()),
    }
    let _ = Personal::parse(text);
    if let Ok(next) = Personal::patch(text, changes) {
        prop_assert!(Personal::parse(&next).problems.is_empty(), "{next}");
    }
    Ok(())
}

#[test]
fn fuzz_settings_text_is_read_or_refused_and_a_change_never_breaks_it() {
    for deep in ["a = ", "schema = ", "[limits]\nmax_parallel = "] {
        check(&format!("{deep}{}", "[".repeat(100_000)), &[]).unwrap();
        check(&format!("{deep}{}", "{a=".repeat(100_000)), &[]).unwrap();
    }
    let valid = config::render(&Config::defaults());
    let personal = Personal::defaults().render();
    let mut runner = TestRunner::new(Cases {
        cases: 128,
        failure_persistence: None,
        ..Cases::default()
    });
    let text = prop_oneof![
        mutated(valid),
        mutated(personal),
        Just(String::new()),
        "\\PC{0,200}",
        "[ -~\\n\\[\\]\"=]{0,200}",
    ];
    let input = (text, prop::collection::vec(change(), 0..3));
    let end = Instant::now() + duration();
    loop {
        runner
            .run(&input, |(text, changes)| check(&text, &changes))
            .unwrap();
        if Instant::now() >= end {
            break;
        }
    }
}
