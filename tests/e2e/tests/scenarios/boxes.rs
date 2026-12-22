//! AI accounts in real containers, with the stand-in where the agent program would be: the
//! key and the sign-in, what goes with a step that ends, and accounts that say no.

use crate::harness::{self, Claude, Options, World, suite, wait_until};
use domain::model::attempt::{EnvDetail, Outcome, WorkDetail};
use domain::names::PRODUCT;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);
/// How long one thing is waited for. It says nothing about speed: it ends a test that hangs.
const PATIENCE: Duration = Duration::from_secs(300);
const KEY: &str = "canary-step-key-0123456789";
/// What a check of a change must find: no key, in a file or in its environment.
const NO_KEY: &str = "test ! -e /run/credential && ! env | grep -q canary";

fn account(id: &str, sign_in: bool) -> String {
    let way = if sign_in {
        "provider = \"claude-subscription\"\nauth = \"subscription\"\n".to_string()
    } else {
        format!(
            "provider = \"anthropic-api\"\nauth = \"api_key\"\n\
             api_key = \"secret:runtime.{id}.api_key\"\n"
        )
    };
    format!("[[runtime_account]]\nid = \"{id}\"\nruntime = \"claude-code\"\n{way}\n")
}

/// Which account each effort uses: small, standard, large, reviewer.
fn profiles(of: [&str; 4]) -> String {
    ["small", "standard", "large", "reviewer"]
        .iter()
        .zip(of)
        .map(|(effort, account)| {
            format!(
                "[profiles.{effort}]\naccount = \"{account}\"\nmodel = \"claude-test-model\"\n\n"
            )
        })
        .collect()
}

fn one_key() -> Options {
    Options {
        claude: Some(Claude {
            settings: account("main", false) + &profiles(["main"; 4]),
            keys: vec![("main", KEY)],
        }),
        ..Options::default()
    }
}

/// The step and the relay of an installation, once both run.
fn step_and_relay(world: &World, part: &str) -> (String, String) {
    wait_until("a step and its relay", PATIENCE, || {
        let (containers, networks) = world.left(part);
        if containers.len() != 2 || networks.len() != 1 {
            return None;
        }
        let running = |id: &str| {
            let format = "{{.State.Running}} {{json .Config.Cmd}}";
            let out = Command::new("docker")
                .args(["inspect", "--format", format, id])
                .output()
                .ok()?;
            let said = String::from_utf8_lossy(&out.stdout).into_owned();
            said.starts_with("true ")
                .then(|| said.contains("\"relay\""))
        };
        match (running(&containers[0])?, running(&containers[1])?) {
            (true, false) => Some((containers[1].clone(), containers[0].clone())),
            (false, true) => Some((containers[0].clone(), containers[1].clone())),
            _ => None,
        }
    })
}

fn nothing_left(world: &World, part: &str) {
    wait_until("no container and no network left", PATIENCE, || {
        (world.left(part) == (Vec::new(), Vec::new())).then_some(())
    });
}

/// The files of the data folder that hold `text`, leaving out the folders named.
fn holding(world: &World, text: &str, but: &[&str]) -> String {
    let skip: String = but.iter().map(|d| format!(" --exclude-dir={d}")).collect();
    let look = format!("grep -r -l -F {text} /data{skip} || true");
    world.exec(&["sh", "-c", &look]).trim().to_string()
}

/// enforces: L8
#[test]
fn l08_a_key_reaches_the_program_of_its_own_step_and_nothing_else() {
    let Some(suite) = suite() else { return };
    let watch = harness::Watch::start();
    let mut world = World::start(&suite, "key", &one_key());
    let address = "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}";
    let ip = harness::docker(&["inspect", "--format", address, &world.name]);
    let body = format!(
        "Add a note. stand-in:wait-15 stand-in-reach:{}:7700,{}:7700,1.1.1.1:443",
        world.name,
        ip.trim()
    );
    let id = world.file_as("A note with a key", &body, "small", NO_KEY);
    // The builder's role has the open network: its step, with no relay.
    let builder = wait_until("the builder's step", PATIENCE, || {
        world.steps(Some(&id)).pop()
    });
    let seen = harness::docker(&["inspect", &builder]);
    assert!(!seen.contains(KEY), "inspect shows the key");
    // The reviewer's has none: a step and a relay.
    let (step, relay) = step_and_relay(&world, "");
    let seen = harness::docker(&["inspect", &step, &relay]);
    assert!(!seen.contains(KEY), "inspect shows the key");
    let format = "{{.HostConfig.NetworkMode}}|{{range .Mounts}}{{.Destination}}:{{.RW}} {{end}}";
    let shape = harness::docker(&["inspect", "--format", format, &step]);
    assert!(shape.contains("/opt/program:false"), "{shape}");
    assert!(shape.contains("/run/credential:false"), "{shape}");
    assert!(
        !shape.starts_with("none|") && !shape.starts_with("bridge|"),
        "{shape}"
    );
    world.published(&id, 4 * MINUTE);
    nothing_left(&world, "");
    let events = watch.stop();
    assert!(
        !events.iter().any(|e| e.to_string().contains(KEY)),
        "an event of the engine shows the key"
    );
    let logs = [Some("Builder"), None, Some("Reviewer")].map(|role| world.record_of(&id, role));
    let [builder, checks, reviewer] = &logs;
    for log in [builder, reviewer] {
        for saw in ["key-set yes", "key-value [removed]", "program closed"] {
            assert!(log.contains(saw), "{saw}: {log}");
        }
        // Neither reaches the kernel: not from the open network, not from the private one.
        let direct = format!("direct {}:7700 no", ip.trim());
        assert!(log.contains(&direct), "{direct}: {log}");
    }
    for saw in [
        "direct 1.1.1.1:443 no".to_string(),
        "relay 1.1.1.1:443 403".to_string(),
        format!("relay {}:7700 403", ip.trim()),
        format!("relay {}:7700 403", world.name),
    ] {
        assert!(reviewer.contains(&saw), "{saw}: {reviewer}");
    }
    assert!(
        reviewer.contains("Connection to the AI provider"),
        "{reviewer}"
    );
    assert!(reviewer.contains("project closed"), "{reviewer}");
    assert!(builder.contains("project writable"), "{builder}");
    assert!(!checks.contains("stand_in"), "{checks}");
    assert!(logs.iter().all(|l| !l.contains(KEY)));
    let said = Command::new("docker")
        .args(["logs", &world.name])
        .output()
        .unwrap();
    for stream in [said.stdout, said.stderr] {
        assert!(!String::from_utf8_lossy(&stream).contains(KEY));
    }
    // The look finds the key where it is kept, and nowhere else.
    assert!(holding(&world, KEY, &[]).contains("/data/secrets/"));
    assert_eq!(holding(&world, KEY, &["secrets"]), "");
    assert_eq!(
        world
            .exec(&["sh", "-c", "ls /data/run 2>/dev/null || true"])
            .trim(),
        ""
    );
    let records = world.stop_and_read();
    records.sound(&[&id]);
}

/// enforces: R10
#[test]
fn r10_a_killed_step_and_a_killed_kernel_leave_no_relay_behind() {
    let Some(suite) = suite() else { return };
    let mut world = World::start(&suite, "relay-killed", &one_key());
    let id = world.file_as(
        "A slow note",
        "Add a note. stand-in:wait-20",
        "small",
        NO_KEY,
    );
    let (step, relay) = step_and_relay(&world, "");
    harness::docker(&["kill", &step]);
    wait_until("the killed step's relay to go", PATIENCE, || {
        let (containers, _) = world.left("");
        (!containers.contains(&step) && !containers.contains(&relay)).then_some(())
    });
    let (_, relay) = step_and_relay(&world, "");
    let (_, network) = world.left("");
    world.kill_kernel();
    let (containers, networks) = world.left("");
    assert!(
        containers.contains(&relay) && networks == network,
        "it was not there to leave"
    );
    world.start_kernel();
    wait_until("the left relay to go", 2 * MINUTE, || {
        let (containers, networks) = world.left("");
        (!containers.contains(&relay) && !networks.contains(&network[0])).then_some(())
    });
    world.published(&id, 6 * MINUTE);
    nothing_left(&world, "");
    assert_eq!(
        world
            .exec(&["sh", "-c", "ls /data/run 2>/dev/null || true"])
            .trim(),
        ""
    );
    let records = world.stop_and_read();
    assert_eq!(records.work_failures(&id), 0);
    records.sound(&[&id]);
}

/// Signs `plan` in the way a person does, and gives everything that was shown.
fn sign_in(world: &World) -> String {
    let mut child = Command::new("docker")
        .args([
            "exec",
            "-i",
            &world.name,
            PRODUCT,
            "account",
            "sign-in",
            "plan",
            "--accept-terms",
        ])
        .args(["--data-root", "/data"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut shown = String::new();
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line.unwrap();
        shown.push_str(&line);
        shown.push('\n');
        if line.contains("type the code") {
            input.write_all(b"stand-in-code-canary\n").unwrap();
        }
    }
    assert!(child.wait().unwrap().success(), "{shown}");
    drop(input);
    shown
}

#[test]
fn a_sign_in_on_a_terminal_serves_a_step_and_nothing_planted_stays() {
    let Some(suite) = suite() else { return };
    let options = Options {
        claude: Some(Claude {
            settings: account("plan", true) + &profiles(["plan"; 4]),
            keys: Vec::new(),
        }),
        ..Options::default()
    };
    let mut world = World::start(&suite, "sign-in", &options);
    let watch = harness::Watch::start();
    let shown = sign_in(&world);
    let events = watch.stop();
    assert!(
        events.iter().any(|e| e["Type"] == "network"
            && e["Action"] == "create"
            && e.to_string().contains("signin")),
        "no private network for the sign-in"
    );
    for saw in [
        "https://claude.ai/oauth/authorize",
        "direct 1.1.1.1:443 no",
        "relay 1.1.1.1:443 403",
        "Signed in.",
    ] {
        assert!(shown.contains(saw), "{saw}: {shown}");
    }
    assert!(!shown.contains("stand-in-code-canary"), "{shown}");
    nothing_left(&world, "-signin-plan");
    let id = world.file_as("A note on a plan", "Add a note.", "small", NO_KEY);
    world.published(&id, 6 * MINUTE);
    nothing_left(&world, "");
    nothing_left(&world, "-signin-plan");
    let logs = ["Builder", "Reviewer"].map(|role| world.record_of(&id, Some(role)));
    // The builder left a setting and a hook; the reviewer, next on the account, sees neither.
    for log in &logs {
        for saw in ["planted no", "managed closed", "key-emptied yes"] {
            assert!(log.contains(saw), "{saw}: {log}");
        }
    }
    assert_eq!(
        holding(&world, "canary-signin-file-0000", &["logins", "programs"]),
        ""
    );
    assert_eq!(holding(&world, "stand-in-code-canary", &["programs"]), "");
    let records = world.stop_and_read();
    records.sound(&[&id]);
}

/// Out of room, a used-up limit and a refused key, with another account that works.
/// enforces: R24
#[test]
fn r24_an_account_that_says_no_holds_only_its_own_work() {
    let Some(suite) = suite() else { return };
    let settings = account("main", false)
        + &account("spare", false)
        + &account("good", false)
        + &profiles(["main", "good", "spare", "good"]);
    let options = Options {
        claude: Some(Claude {
            settings,
            keys: vec![
                ("main", "canary-limited-0123456789"),
                ("spare", "canary-refused-0123456789"),
                ("good", KEY),
            ],
        }),
        ..Options::default()
    };
    let mut world = World::start(&suite, "accounts", &options);
    let limited = world.file_as("Meets a limit", "Add a note.", "small", NO_KEY);
    let refused = world.file_as("Is turned away", "Add a note.", "large", NO_KEY);
    let ended = |world: &World, id: &str| {
        wait_until("the first try to end", 3 * MINUTE, || {
            (world.ticket(id)["attempts"][0]["state"] == "failed").then_some(())
        });
    };
    ended(&world, &limited);
    ended(&world, &refused);
    let works = world.file_as("Works", "Add a note.", "standard", NO_KEY);
    world.published(&works, 4 * MINUTE);
    let full = world.file_as("Too long", "stand-in:out-of-room", "standard", NO_KEY);
    ended(&world, &full);
    world.post(&format!("/api/v1/tickets/{full}/cancel"), None);
    for id in [&limited, &refused] {
        let shown = world.ticket(id);
        assert_ne!(shown["stage"], "published", "{shown}");
        assert_eq!(
            shown["attempts"].as_array().map(Vec::len),
            Some(1),
            "{shown}"
        );
    }
    for id in [&limited, &refused] {
        world.post(&format!("/api/v1/tickets/{id}/cancel"), None);
    }
    nothing_left(&world, "");
    let records = world.stop_and_read();
    let outcomes = |id: &str| records.outcomes(id);
    println!(
        "accounts: limit {:?}; refused {:?}; out of room {:?}; incidents {}",
        outcomes(&limited),
        outcomes(&refused),
        outcomes(&full),
        records.incidents()
    );
    assert_eq!(outcomes(&limited), [Outcome::Budget]);
    assert_eq!(
        outcomes(&refused),
        [Outcome::Environment(EnvDetail::CredentialRejected)]
    );
    assert!(outcomes(&full).contains(&Outcome::Work(WorkDetail::NoResult)));
    assert_eq!(records.work_failures(&limited), 0);
    assert_eq!(records.work_failures(&refused), 0);
    assert_eq!(records.incidents(), 1);
    assert_eq!(records.merges(&works), 1);
    assert!(domain::invariants::check(&records.state).is_empty());
}
