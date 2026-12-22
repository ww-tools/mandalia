use crate::support::{Kit, finish, free_port};
use serde_json::Value;
use std::process::Command;
use wire::Outgoing;

/// The exit criterion of M4: `setup --defaults` writes a configuration `serve` starts with no
/// edits. No port is set here, so the one of the file is used.
#[test]
fn setup_defaults_then_serve_reaches_readyz_with_no_edits() {
    let mut kit = Kit::empty();
    let (data, home) = (kit.data.clone(), kit.dir.join("home"));
    let plain = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mandalia"));
        command
            .args(args)
            .arg("--data-root")
            .arg(&data)
            .env("HOME", &home);
        command
    };
    let dry = finish(&mut plain(&["setup", "--defaults", "--dry-run"]), "").ok();
    assert!(dry.contains("Nothing has been changed"), "{dry}");
    assert!(!kit.data.exists());
    finish(&mut plain(&["setup", "--defaults"]), "").ok();
    let written = std::fs::read(kit.data.join("config.toml")).unwrap();
    let again = finish(&mut plain(&["setup", "--defaults"]), "").ok();
    assert!(again.contains("Nothing was changed"), "{again}");
    assert_eq!(
        std::fs::read(kit.data.join("config.toml")).unwrap(),
        written
    );
    let command = plain(&["serve"]);
    kit.spawn(command);
    kit.wait_ready();
    let (status, body) = kit.request(7700, Outgoing::get("/readyz"), None);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    finish(&mut plain(&["stop"]), "").ok();
    assert_eq!(kit.wait_end(), 0, "{}", kit.log());
    assert!(kit.log().contains("serve stopped"));
    assert!(!kit.data.join("kernel.address").exists());
}

#[test]
fn setup_from_an_answers_file_is_served_and_a_second_run_keeps_what_was_changed_by_hand() {
    let mut kit = Kit::empty();
    let port = free_port();
    let answers = kit.dir.join("answers.toml");
    let text = |parallel: u8| {
        format!(
            "schema = 1\n[instance]\nname = \"work\"\nlisten = \"127.0.0.1:{port}\"\nparallel_steps = {parallel}\n"
        )
    };
    std::fs::write(&answers, text(2)).unwrap();
    let file = answers.display().to_string();
    kit.run(&["setup", "--answers", &file]).ok();
    let settings = kit.data.join("config.toml");
    let mut edited = std::fs::read_to_string(&settings).unwrap();
    edited.push_str("\n# mine\n");
    std::fs::write(&settings, edited).unwrap();
    std::fs::write(&answers, text(3)).unwrap();
    kit.run(&["setup", "--answers", &file]).ok();
    let after = std::fs::read_to_string(&settings).unwrap();
    assert!(
        after.contains("# mine") && after.contains("max_parallel = 3"),
        "{after}"
    );

    let mut command = kit.command(&["serve"]);
    command.env_remove("MANDALIA_INSTANCE__PORT");
    kit.spawn(command);
    kit.wait_ready();
    assert_eq!(kit.request(port, Outgoing::get("/readyz"), None).0, 200);
    kit.say("stop");
    assert_eq!(kit.wait_end(), 0, "{}", kit.log());
}

#[test]
fn setup_from_answers_stops_at_a_sign_in_with_the_command_to_run() {
    let kit = Kit::empty();
    let answers = kit.dir.join("answers.toml");
    std::fs::write(
        &answers,
        "schema = 1\n[[runtime_account]]\nid = \"plan\"\nruntime = \"claude-code\"\nprovider = \"claude-subscription\"\nauth = \"subscription\"\naccept_terms = true\n",
    )
    .unwrap();
    let ran = kit.run(&["setup", "--answers", &answers.display().to_string()]);
    assert_eq!(ran.code, 3, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("asks again"), "{}", ran.out);
    assert!(ran.out.contains("account sign-in plan"), "{}", ran.out);
    // The program is not in this folder: the command that puts it there comes first.
    let install = ran.out.find("runtime install_program").unwrap();
    assert!(
        install < ran.out.find("account sign-in").unwrap(),
        "{}",
        ran.out
    );
    assert!(ran.out.contains("--data-root"), "{}", ran.out);
}

#[test]
fn setup_from_answers_stops_until_the_terms_of_each_account_are_accepted() {
    let kit = Kit::empty();
    let answers = kit.dir.join("answers.toml");
    std::fs::write(
        &answers,
        "schema = 1\n[[runtime_account]]\nid = \"plan\"\nruntime = \"claude-code\"\nprovider = \"claude-subscription\"\nauth = \"subscription\"\n",
    )
    .unwrap();
    let ran = kit.run(&["setup", "--answers", &answers.display().to_string()]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("accept_terms = true"), "{}", ran.err);
    assert!(!kit.data.join("config.toml").exists());
}

#[test]
fn serve_refuses_a_folder_that_is_not_set_up_and_records_from_a_newer_version() {
    let kit = Kit::empty();
    let ran = kit.run(&["serve"]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("not set up yet"), "{}", ran.err);

    let mut kit = Kit::serving();
    kit.run(&["stop"]).ok();
    assert_eq!(kit.wait_end(), 0);
    // The version of the records is in the database header, at byte 60.
    let database = kit.data.join("db").join(domain::names::DATABASE_FILE);
    let mut bytes = std::fs::read(&database).unwrap();
    bytes[60..64].copy_from_slice(&99_u32.to_be_bytes());
    std::fs::write(&database, &bytes).unwrap();
    for args in [vec!["serve"], vec!["serve", "--migrate"]] {
        let ran = kit.run(&args);
        assert_eq!(ran.code, 1, "{}", ran.err);
        assert!(ran.err.contains("come from a newer version"), "{}", ran.err);
        assert_eq!(ran.err.lines().count(), 1, "{}", ran.err);
    }
    assert!(!kit.data.join("start/marker").exists());
}

#[test]
fn a_second_serve_is_refused_and_a_closed_stdin_stops_only_when_asked_to() {
    let mut kit = Kit::serving();
    let second = kit.run(&["serve"]);
    assert_eq!(second.code, 1);
    assert!(
        second.err.contains("already using this data folder"),
        "{}",
        second.err
    );
    kit.close_stdin();
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(kit.running(), "{}", kit.log());
    kit.run(&["stop"]).ok();
    assert_eq!(kit.wait_end(), 0);

    kit.serve(&["--stop-on-stdin-close"]);
    kit.close_stdin();
    assert_eq!(kit.wait_end(), 0, "{}", kit.log());
    let not_running = kit.run(&["status"]);
    assert_eq!(not_running.code, 2);
    assert!(
        not_running.err.contains("mandalia serve"),
        "{}",
        not_running.err
    );
    assert_eq!(kit.run(&["stop"]).code, 1);
}

#[test]
fn a_setting_that_stops_the_start_is_undone_at_the_next_one() {
    let mut kit = Kit::serving();
    kit.run(&["stop"]).ok();
    assert_eq!(kit.wait_end(), 0);
    let settings = kit.data.join("config.toml");
    let good = std::fs::read_to_string(&settings).unwrap();
    // An address this computer does not have.
    let bad = good.replace(
        "[instance]\n",
        "[instance]\nrunner_listen = \"192.0.2.1:9\"\n",
    );
    assert_ne!(good, bad);
    std::fs::write(&settings, bad).unwrap();
    let ran = kit.run(&["serve"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    kit.serve(&[]);
    assert!(
        kit.log()
            .contains("serve undone setting=instance.runner_listen"),
        "{}",
        kit.log()
    );
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), good);
    let status = kit.run(&["status"]).ok();
    assert!(
        status.contains("A change to this setting was undone"),
        "{status}"
    );
}

#[test]
fn the_shell_secret_asks_for_a_window() {
    let mut kit = Kit::set_up();
    let secret = kit.dir.join("session-secret");
    std::fs::write(&secret, "shell-canary-0001\n").unwrap();
    kit.serve(&["--session-secret-file", &secret.display().to_string()]);
    let request = Outgoing::post_json("/api/v1/session/grant", "{}");
    let (status, body) = kit.request(kit.port, request, Some("shell-canary-0001"));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let grant: Value = serde_json::from_slice(&body).unwrap();
    assert!(grant["url"].as_str().unwrap().starts_with("/enter/"));
    assert!(!kit.log().contains("shell-canary"));
}

const NO_SUCH_IMAGE: &str =
    "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// Starts `runner` on the kit's data folder and gives it a few seconds. Its exit code and what
/// it wrote, or none when it was still working and had to be ended.
/// A worker of its own on the folder `data`, pointed at nothing, with its words in a file.
fn lone_worker(kit: &Kit, data: &std::path::Path, words: &str) -> std::process::Child {
    let file = kit.dir.join("worker-token");
    std::fs::write(&file, "canary").unwrap();
    let words = std::fs::File::create(kit.dir.join(words)).unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_mandalia"))
        .args(["runner", "--kernel", "127.0.0.1:1", "--token-file"])
        .arg(&file)
        .arg("--data-root")
        .arg(data)
        .env("HOME", kit.dir.join("home"))
        .env("MANDALIA_RUNNER__BUILTIN__STEP_IMAGE", NO_SUCH_IMAGE)
        .stdin(std::process::Stdio::null())
        .stderr(words)
        .spawn()
        .unwrap()
}

/// The exit code, or none when the program is still running after `wait`.
fn ends_within(child: &mut std::process::Child, wait: std::time::Duration) -> Option<i32> {
    let until = std::time::Instant::now() + wait;
    while std::time::Instant::now() < until {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status.code().unwrap_or(-1));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    None
}

/// Waits until the worker has said it cannot reach the program: it is then at work.
fn wait_at_work(kit: &Kit, words: &str) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let said = || std::fs::read_to_string(kit.dir.join(words)).unwrap_or_default();
    while !said().contains("could not register yet") {
        assert!(std::time::Instant::now() < until, "{}", said());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_worker_of_its_own_never_works_in_the_folder_of_the_program_or_of_another() {
    let kit = Kit::set_up();
    let five = std::time::Duration::from_secs(5);
    // Set up is not served: the records are what mark the folder.
    let mut served = Kit::set_up();
    served.serve(&[]);
    let mut refused = lone_worker(&kit, &served.data, "refused");
    assert_eq!(ends_within(&mut refused, five), Some(1));
    let said = std::fs::read_to_string(kit.dir.join("refused")).unwrap();
    assert!(said.contains("belongs to the program"), "{said}");
    assert!(!said.contains("canary"), "{said}");

    let own = kit.dir.join("own");
    let mut first = lone_worker(&kit, &own, "first");
    wait_at_work(&kit, "first");
    let mut second = lone_worker(&kit, &own, "second");
    assert_eq!(ends_within(&mut second, five), Some(1));
    let said = std::fs::read_to_string(kit.dir.join("second")).unwrap();
    assert!(said.contains("Another worker"), "{said}");
    let _ = first.kill();
    let _ = first.wait();
}

#[test]
fn a_worker_given_an_empty_token_file_says_so() {
    let kit = Kit::set_up();
    let file = kit.dir.join("empty-token");
    std::fs::write(&file, "\n").unwrap();
    let words = std::fs::File::create(kit.dir.join("words")).unwrap();
    let mut worker = std::process::Command::new(env!("CARGO_BIN_EXE_mandalia"))
        .args(["runner", "--kernel", "127.0.0.1:1", "--token-file"])
        .arg(&file)
        .arg("--data-root")
        .arg(kit.dir.join("own"))
        .env("HOME", kit.dir.join("home"))
        .env("MANDALIA_RUNNER__BUILTIN__STEP_IMAGE", NO_SUCH_IMAGE)
        .stdin(std::process::Stdio::null())
        .stderr(words)
        .spawn()
        .unwrap();
    let ended = ends_within(&mut worker, std::time::Duration::from_secs(5));
    let _ = worker.kill();
    let _ = worker.wait();
    let said = std::fs::read_to_string(kit.dir.join("words")).unwrap();
    assert_eq!(ended, Some(1), "{said}");
    assert!(said.contains("token file is empty"), "{said}");
}

/// Sends the system's own signal to a process.
#[cfg(unix)]
fn signal(name: &str, pid: u32) {
    let sent = std::process::Command::new("sh")
        .args(["-c", &format!("kill -{name} {pid}")])
        .status()
        .unwrap();
    assert!(sent.success());
}

#[cfg(unix)]
#[test]
fn the_stop_signal_of_the_system_ends_the_program_and_the_worker_cleanly() {
    for name in ["TERM", "INT"] {
        let mut kit = Kit::set_up();
        let mut command = kit.command(&["serve"]);
        command.env("MANDALIA_RUNNER__BUILTIN__STEP_IMAGE", NO_SUCH_IMAGE);
        kit.spawn(command);
        kit.wait_ready();
        let began = std::time::Instant::now();
        // A person who presses twice ends it no less cleanly.
        signal(name, kit.pid());
        signal(name, kit.pid());
        assert_eq!(kit.wait_end(), 0, "{name}: {}", kit.log());
        assert!(
            began.elapsed().as_secs() < 8,
            "{name}: {:?}",
            began.elapsed()
        );
        assert!(kit.log().contains("serve stopped"), "{name}: {}", kit.log());

        let mut worker = lone_worker(&kit, &kit.dir.join("own"), "words");
        wait_at_work(&kit, "words");
        signal(name, worker.id());
        signal(name, worker.id());
        let eight = std::time::Duration::from_secs(8);
        assert_eq!(ends_within(&mut worker, eight), Some(0), "{name}");
    }
}

#[test]
fn a_log_line_about_a_run_or_a_step_names_its_request() {
    let kit = Kit::serving();
    let demo = kit.demo();
    kit.run(&["projects", "add", &demo, "--name", "Demo"]).ok();
    kit.run(&[
        "tickets",
        "new",
        "--project",
        "demo",
        "--title",
        "Fix the greeting",
        "--body",
        "It says helo.",
        "--done-when",
        "It says hello.",
        "--check",
        "true",
    ])
    .ok();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let about_runs = || {
        let log = kit.log();
        let lines = log.lines().filter(|l| l.contains(" event "));
        let found = lines.filter(|l| l.contains(" run=") || l.contains(" step="));
        found.map(str::to_string).collect::<Vec<_>>()
    };
    while !about_runs().iter().any(|l| l.contains(" step=")) {
        assert!(std::time::Instant::now() < until, "{}", kit.log());
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for line in about_runs() {
        assert!(line.contains(" run="), "{line}");
        assert!(line.contains(" ticket="), "{line}");
    }
}

#[test]
fn setup_with_a_data_folder_says_only_what_is_true_of_keys_and_terms() {
    let kit = Kit::empty();
    let answers = kit.dir.join("answers.toml");
    std::fs::write(
        &answers,
        "schema = 1\n[[runtime_account]]\nid = \"paid\"\nruntime = \"claude-code\"\nprovider = \"anthropic-api\"\nauth = \"api_key\"\naccept_terms = true\napi_key = \"env:CLI_TEST_KEY\"\n",
    )
    .unwrap();
    let out = kit
        .run(&["setup", "--answers", &answers.display().to_string()])
        .ok();
    assert!(!out.contains("secrets test"), "{out}");
    assert!(out.contains("mandalia checks"), "{out}");
    assert!(out.contains("not written into the records"), "{out}");
    // An account with a key never signs in, so nothing asks it again.
    assert!(!out.contains("asks again"), "{out}");
}

#[test]
fn a_first_sign_in_shows_the_terms_and_asks_before_it_records_them() {
    let mut kit = Kit::empty();
    let answers = kit.dir.join("answers.toml");
    std::fs::write(
        &answers,
        "schema = 1\n[[runtime_account]]\nid = \"plan\"\nruntime = \"claude-code\"\nprovider = \"claude-subscription\"\nauth = \"subscription\"\naccept_terms = true\n",
    )
    .unwrap();
    let ran = kit.run(&["setup", "--answers", &answers.display().to_string()]);
    assert_eq!(ran.code, 3, "{}{}", ran.out, ran.err);
    // Nothing can be recorded while nothing runs.
    let ran = kit.run(&["account", "sign-in", "plan", "--accept-terms"]);
    assert_eq!(ran.code, 2, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("mandalia serve"), "{}", ran.err);
    kit.serve(&[]);
    for input in ["", "no\n"] {
        let ran = kit.run_with(&["account", "sign-in", "plan"], input);
        assert!(ran.out.contains("https://"), "{}{}", ran.out, ran.err);
        assert!(
            ran.err.contains("sign-in plan --accept-terms"),
            "{}",
            ran.err
        );
    }
    // The program is not in this folder, so the sign-in itself goes no further.
    let ran = kit.run_with(&["account", "sign-in", "plan"], "Yes\n");
    assert!(!ran.err.contains("--accept-terms"), "{}", ran.err);
    let ran = kit.run(&["account", "sign-in", "plan"]);
    assert!(!ran.out.contains("agree"), "{}", ran.out);
    assert!(!ran.err.contains("--accept-terms"), "{}", ran.err);
}
