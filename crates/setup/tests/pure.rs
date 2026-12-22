//! The settings are a function of the answers and the tables, and of nothing
//! else (spec 10 section 11.3, rule 2). The structural rule
//! `setup-render-is-pure` reads the text of `src/render`; this test looks at
//! the behaviour: it changes everything about the process that a hidden
//! reader could use, and the rendering must not move. This file is its own
//! process, so changing the environment cannot disturb another test.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use setup::model::{AccountAnswers, Answers};
use setup::render::{
    personal_changes, render_personal_text, render_settings, render_settings_text,
};
use setup::steps::Tables;
use std::time::Duration;

fn answers() -> Answers {
    let mut answers = Answers::default();
    answers.instance.name = "work".to_string();
    answers.look.name = "Zinnia".to_string();
    answers.look.colours = "plum-and-blush".to_string();
    answers.folders.repositories = vec!["/work/app".to_string(), "/play/app".to_string()];
    for id in ["delta", "alpha", "charlie"] {
        answers.runtime_account.push(AccountAnswers {
            id: id.to_string(),
            option: "claude-code.api_key".to_string(),
            accept_terms: true,
            secret: format!("env:KEY_{}", id.to_uppercase()),
        });
    }
    answers
}

fn rendered(tables: &Tables) -> (String, String, String) {
    let answers = answers();
    let config = render_settings(&answers, tables).unwrap();
    (
        render_settings_text(&config).unwrap(),
        config::fingerprint(&config),
        render_personal_text(&answers).unwrap(),
    )
}

/// The same renderings, in a process whose environment, directory and clock
/// differ from the one that asks. Prints what it rendered; the asking test
/// compares. Does nothing unless that test started it.
#[test]
fn r28_child_renders_in_a_changed_process() {
    if std::env::var_os("MANDALIA_TEST_CHILD").is_none() {
        return;
    }
    let tables = Tables::load().unwrap();
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    std::thread::sleep(Duration::from_millis(1100));

    // Many renderings: a map that iterates in a random order per instance
    // would show up as a difference in one of them.
    let first = rendered(&tables);
    for _ in 0..200 {
        assert_eq!(rendered(&tables), first);
    }
    // And on another thread, which has its own everything.
    let other = std::thread::spawn(move || rendered(&Tables::load().unwrap()))
        .join()
        .unwrap();
    assert_eq!(other, first);

    // The look of the first run against itself: nothing to change.
    let look = setup::render::look_of(&answers());
    assert!(personal_changes(&look, &look).is_empty());
    println!("RENDERED {first:?}");
}

#[test]
fn r28_the_rendering_does_not_move_with_the_environment_the_directory_the_clock_or_the_hash_seed() {
    if std::env::var_os("MANDALIA_TEST_CHILD").is_some() {
        return;
    }
    let tables = Tables::load().unwrap();
    let first = rendered(&tables);

    // The environment of a running test process cannot be changed without
    // unsafe code, so the changed process is a child that starts that way.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "r28_child_renders_in_a_changed_process",
            "--test-threads=1",
            "--nocapture",
        ])
        .env("MANDALIA_TEST_CHILD", "1")
        .env("USER", "someone-else")
        .env("USERNAME", "someone-else")
        .env("HOME", "/somewhere/else")
        .env("USERPROFILE", "/somewhere/else")
        .env("LANG", "tr_TR.UTF-8")
        .env("LC_ALL", "tr_TR.UTF-8")
        .env("TZ", "Pacific/Kiritimati")
        .env("HOSTNAME", "another-computer")
        .current_dir(std::env::temp_dir())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "the child failed: {text}");
    assert!(
        text.contains(&format!("RENDERED {first:?}")),
        "the rendering moved: {text}"
    );
}
