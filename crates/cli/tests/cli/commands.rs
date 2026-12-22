use crate::support::{Kit, golden};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use wire::Outgoing;

const CANARY: &str = "canary-key-value-4711-do-not-print";
/// A name no provider's option stores under, so that storing it asks nobody.
const KEY: &str = "runtime.main.other";

/// Runs one command, plain or as JSON, keeps everything it printed, and notes which row of
/// the table it was.
struct Walk {
    kit: Kit,
    printed: String,
    ran: BTreeSet<String>,
}

impl Walk {
    fn go(&mut self, name: &str, args: &[&str], input: &str, code: i32) -> String {
        let mut all: Vec<&str> = name.split(' ').collect();
        all.extend_from_slice(args);
        let ran = self.kit.run_with(&all, input);
        assert_eq!(ran.code, code, "{all:?}: {}{}", ran.out, ran.err);
        self.printed.push_str(&ran.out);
        self.printed.push_str(&ran.err);
        self.ran.insert(name.to_string());
        ran.out + &ran.err
    }

    fn ok(&mut self, name: &str, args: &[&str]) -> String {
        self.go(name, args, "", 0)
    }

    fn json(&mut self, name: &str, args: &[&str]) -> Value {
        let mut all = args.to_vec();
        all.push("--json");
        let out = self.ok(name, &all);
        serde_json::from_str(&out).unwrap_or_else(|_| panic!("{name}: {out}"))
    }

    /// A command the kernel says no to, in a sentence of its own.
    fn refused(&mut self, name: &str, args: &[&str]) {
        let text = self.go(name, args, "", 1);
        assert!(text.starts_with("mandalia: "), "{name}: {text}");
    }
}

fn first_id(page: &Value) -> String {
    page["items"][0]["id"].as_str().unwrap().to_string()
}

fn projects_and_tickets(walk: &mut Walk) {
    let demo = walk.kit.demo();
    walk.ok("projects add", &[&demo, "--name", "Demo"]);
    let project = first_id(&walk.json("projects list", &[]));
    walk.ok("projects show", &[&project]);
    walk.ok("projects folders", &[]);
    assert!(
        walk.ok("projects manifest", &[&project])
            .contains("[[gate]]")
    );
    let manifest = walk.kit.dir.join("new-manifest.toml");
    std::fs::write(&manifest, format!("{}\n# more\n", crate::support::MANIFEST)).unwrap();
    walk.ok(
        "projects save-manifest",
        &[&project, "--file", &manifest.display().to_string()],
    );
    walk.ok(
        "tickets new",
        &[
            "--project",
            &project,
            "--title",
            "Fix the greeting",
            "--body",
            "It says helo.",
            "--done-when",
            "It says hello.",
            "--check",
            "true",
        ],
    );
    let ticket = first_id(&walk.json("tickets list", &["--project", &project, "--limit", "1"]));
    walk.ok("tickets show", &[&ticket]);
    assert!(
        walk.ok("tickets diff", &[&ticket])
            .contains("Nothing has changed")
    );
    walk.json("tickets diff", &[&ticket]);
    drafts_and_setup(walk, &project);
    walk.refused("projects remove", &[&project]);
    walk.ok("tickets cancel", &[&ticket]);
    walk.refused("tickets restart", &[&ticket, "--change", "again"]);
    walk.refused("tickets undo", &[&ticket]);
    walk.ok("needs-you", &[]);
    walk.refused("answer", &["APP-99", "yes"]);
    walk.refused("approve", &["s-99"]);
    walk.refused("reject", &["s-99", "--note", "no"]);
    walk.ok("runs start", &[&project, "scan"]);
    let run = first_id(&walk.json("runs list", &[]));
    walk.ok("runs show", &[&run]);
    walk.ok("runs artifacts", &[&run]);
    walk.json("runs artifacts", &[&run]);
    walk.refused("attempts show", &["a-99"]);
    walk.refused("logs", &["a-99", "--from", "0"]);
    walk.refused("blob", &[&"0".repeat(64)]);
    walk.ok("activity", &["--ticket", &ticket]);
    walk.ok("watch", &["--count", "2"]);
}

/// No worker here plays the planner, so a draft stays being written.
fn drafts_and_setup(walk: &mut Walk, project: &str) {
    let draft = walk.json("drafts new", &[project, "Add a search box"]);
    let draft = draft["id"].as_str().unwrap().to_string();
    assert!(
        walk.ok("drafts show", &[&draft])
            .contains("Add a search box")
    );
    walk.refused("drafts start", &[&draft]);
    assert!(
        walk.ok("drafts change", &[&draft, "A search box on every page"])
            .contains("every page")
    );
    walk.ok("drafts drop", &[&draft]);
    walk.refused("drafts show", &[&draft]);
    walk.refused("projects proposal", &[project]);
    walk.refused("projects accept", &[project]);
    assert!(walk.ok("projects onboard", &[project]).contains("reading"));
    walk.json("projects proposal", &[project]);
}

fn operations(walk: &mut Walk) {
    walk.ok("status", &[]);
    assert!(walk.ok("pause", &[]).contains("paused"));
    walk.ok("resume", &[]);
    let service = first_id(&walk.json("services list", &[]));
    walk.ok("services disable", &[&service]);
    walk.ok("services enable", &[&service]);
    let schedule = first_id(&walk.json("schedules list", &[]));
    walk.ok("schedules disable", &[&schedule]);
    walk.ok("schedules enable", &[&schedule]);
    // The run started above is still open, and this schedule does not overlap.
    walk.ran.insert("schedules run".to_string());
    let ran = walk.kit.run(&["schedules", "run", &schedule]);
    assert!(ran.code <= 1, "{}", ran.err);
    walk.ok("metrics", &[]);
    walk.ok("incidents list", &[]);
    walk.refused("incidents show", &["i-99"]);
    walk.refused("incidents clear", &["i-99"]);
    walk.ok("runners", &[]);
    walk.ran.insert("tokens new".to_string());
    // The code is shown once, to the person who asked; it is not kept with the rest.
    assert!(walk.kit.run(&["tokens", "new"]).ok().contains("token: "));
    walk.ok("roles", &[]);
    walk.ok("about", &[]);
    walk.ok("heartbeat", &[]);
    walk.ok("checks", &[]);
    walk.go("checks repair", &["settings-running"], "", 0);
}

fn settings_and_keys(walk: &mut Walk) {
    assert!(
        walk.ok("config explain", &["limits.max_parallel"])
            .contains(':')
    );
    assert!(
        walk.ok("config get", &["limits.max_parallel"])
            .contains("= 4")
    );
    walk.ok("config set", &["limits.max_parallel", "3"]);
    assert!(
        walk.ok("config get", &["limits.max_parallel"])
            .contains("= 3")
    );
    walk.refused("config set", &["limits.max_parallel", "0"]);
    let history = walk.json("config history", &[]);
    let oldest = history["items"].as_array().unwrap().last().unwrap()["version"].to_string();
    walk.ok("config restore", &[&oldest]);
    walk.ok("personal set", &["look.light", "lamplight"]);
    assert!(walk.ok("personal get", &[]).contains("lamplight"));
    walk.go("secrets set", &[KEY], &format!("{CANARY}\n"), 0);
    walk.go("secrets set", &[KEY, CANARY], "", 2);
    walk.go("secrets set", &[KEY, &format!("--{CANARY}")], "", 2);
    walk.go("secrets set", &[KEY], "", 2);
    assert!(walk.ok("secrets list", &[]).contains(KEY));
    walk.json("secrets list", &[]);
    walk.ok("secrets test", &[KEY]);
    walk.ok("secret list", &[]);
    walk.ok("secrets remove", &[KEY]);
    walk.go("secrets set", &[KEY], CANARY, 0);
    walk.ok("setup state", &[]);
    walk.ok("setup step", &["runners", "confirm", "--capacity", "2"]);
    // The AI step, up to where it would ask a provider or start the program. The key and the
    // code are read from standard input and are never printed.
    let add = ["runtime", "add_account", "--option", "claude-code.api_key"];
    let said = walk.go("setup step", &add, CANARY, 1);
    assert!(said.contains("Some values are not right"), "{said}");
    let code = ["runtime", "sign_in_code", "--account", "nobody"];
    let said = walk.go("setup step", &code, CANARY, 1);
    assert!(said.contains("no such account"), "{said}");
    let map = ["runtime", "map_effort", "small=x"];
    walk.go("setup step", &map, "", 2);
    walk.ok("backups make", &[]);
    let backup = first_id(&walk.json("backups list", &[]));
    walk.ok("backups restore", &[&backup]);
}

fn local_commands(walk: &mut Walk) {
    walk.ok("config check", &[]);
    walk.ok("config show", &[]);
    walk.json("config show", &[]);
    assert!(walk.ok("parity", &[]).contains("mandalia serve"));
    walk.ok("version", &[]);
    walk.ok("help", &["tickets", "new"]);
    walk.ok("agents", &[]);
    walk.refused("account sign-in", &["nobody"]);
    walk.refused("account sign-out", &["nobody"]);
    let root = walk.kit.dir.join("root").display().to_string();
    walk.ran.insert("doctor".to_string());
    walk.kit.run(&["doctor", "--root", &root]);
    // Nothing is installed under this root, and it says so.
    walk.go("uninstall", &["--root", &root, "--yes"], "", 2);
}

/// Every command of the table is run against a real kernel, and nothing that any of them or
/// the kernel's log printed holds the stored key or the sign-in key.
#[test]
fn every_command_works_against_a_running_kernel_and_prints_no_secret() {
    let mut walk = Walk {
        kit: Kit::serving(),
        printed: String::new(),
        ran: BTreeSet::new(),
    };
    projects_and_tickets(&mut walk);
    operations(&mut walk);
    settings_and_keys(&mut walk);
    local_commands(&mut walk);
    let token = walk.kit.token();
    walk.ok("stop", &[]);
    assert_eq!(walk.kit.wait_end(), 0);

    let everything = format!("{}{}", walk.printed, walk.kit.log());
    assert!(!everything.contains(CANARY));
    assert!(!everything.contains(token.trim()));
    let log = walk.kit.log();
    assert!(
        log.contains(" ticket=APP-1") && log.contains("stream=ticket/APP-1"),
        "{log}"
    );

    let parity = walk.kit.run(&["parity", "--json"]).ok();
    let parity: Value = serde_json::from_str(&parity).unwrap();
    // These are run by the other tests of this folder, or need the computer itself.
    let elsewhere = ["serve", "setup", "replay", "runner", "step", "relay"];
    for row in parity["rows"].as_array().unwrap() {
        if row["surface"] != "cli" {
            continue;
        }
        let command = row["command"]
            .as_str()
            .unwrap()
            .strip_prefix("mandalia ")
            .unwrap();
        assert!(
            walk.ran
                .iter()
                .map(String::as_str)
                .chain(elsewhere)
                .any(|name| { command == name || command.starts_with(&format!("{name} ")) }),
            "`{command}` is not run by any test"
        );
    }
}

#[test]
fn json_prints_the_answer_unchanged_and_the_plain_forms_match_the_kept_files() {
    let kit = Kit::serving();
    kit.run(&["projects", "add", &kit.demo()]).ok();
    for title in ["Fix the greeting", "Add a clock"] {
        kit.run(&[
            "tickets",
            "new",
            "--project",
            "demo",
            "--title",
            title,
            "--check",
            "true",
        ])
        .ok();
    }
    let request = Outgoing::get("/api/v1/tickets");
    let (_, body) = kit.request(kit.port, request, Some(kit.token().trim()));
    let printed = kit.run(&["tickets", "list", "--json"]).ok();
    assert_eq!(printed.as_bytes(), [&body[..], b"\n"].concat());

    golden("tickets.txt", &kit.run(&["tickets", "list"]).ok());
    let status: String = kit
        .run(&["status"])
        .ok()
        .lines()
        .map(|line| {
            if line.starts_with("Settings fingerprint: ") {
                "Settings fingerprint: (differs by computer)\n".to_string()
            } else {
                line.replace(domain::names::VERSION, "VERSION") + "\n"
            }
        })
        .collect();
    golden("status.txt", &status);
}

#[test]
fn config_check_names_every_problem_with_its_key_and_repeats_no_value() {
    let kit = Kit::empty();
    std::fs::write(
        kit.dir.join("bad.toml"),
        format!(
            "[limits]\nmax_parallel = 0\ncolour_of_the_week = 3\n\n[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nauth = \"api_key\"\napi_key = \"{CANARY}\"\n"
        ),
    )
    .unwrap();
    let bad = kit.run(&["config", "check", "bad.toml"]);
    assert_eq!(bad.code, 1);
    assert!(!bad.out.contains(CANARY), "{}", bad.out);
    golden("config-check.txt", &bad.out);
    let shown = kit.run(&["config", "show"]);
    assert_eq!(shown.code, 2, "{}", shown.err);

    std::fs::write(kit.dir.join("unknown.toml"), "[limits]\nnot_a_key = 1\n").unwrap();
    let warned = kit.run(&["config", "check", "unknown.toml"]);
    assert_eq!(warned.code, 0, "{}", warned.out);
    assert!(warned.out.contains("Warning: ") && warned.out.contains("limits.not_a_key"));
    let missing = kit.run(&["config", "check", "nothing.toml"]);
    assert_eq!(missing.code, 2);
}

#[test]
fn a_wrong_command_ends_with_two_and_repeats_no_word() {
    let kit = Kit::empty();
    for args in [
        vec!["nonsense"],
        vec!["tickets", "list", "--nonsense"],
        vec!["serve", CANARY],
        vec!["runner"],
        vec!["config", "check", "a", "b"],
    ] {
        let ran = kit.run(&args);
        assert_eq!(ran.code, 2, "{args:?}: {}{}", ran.out, ran.err);
        assert!(
            !ran.err.contains(CANARY) && !ran.err.contains("nonsense"),
            "{}",
            ran.err
        );
    }
    assert!(kit.run(&["tickets"]).ok().contains("mandalia tickets new"));
    assert!(
        kit.run(&["tickets", "new", "--help"])
            .ok()
            .contains("--done-when")
    );
}

/// Passes requests on to the kernel. The answer to the first one is lost on the way back.
fn lossy(kernel: u16) -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let keys = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&keys);
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let mut client = BufReader::new(client.unwrap());
            let (mut head, mut length, mut key) = (String::new(), 0, None);
            loop {
                let mut line = String::new();
                if client.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if let Some(value) = lower.strip_prefix("idempotency-key:") {
                    key = Some(value.trim().to_string());
                }
                if lower.starts_with("host:") {
                    line = format!("host: 127.0.0.1:{kernel}\r\n");
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            client.read_exact(&mut body).unwrap();
            let change = !head.starts_with("GET ");
            let first = {
                let mut seen = seen.lock().unwrap();
                if change {
                    seen.push(key.unwrap_or_default());
                }
                change && seen.len() == 1
            };
            let mut server = TcpStream::connect(("127.0.0.1", kernel)).unwrap();
            write!(server, "{head}\r\n").unwrap();
            server.write_all(&body).unwrap();
            let mut server = BufReader::new(server);
            let (mut answer, mut length) = (Vec::new(), 0);
            loop {
                let mut line = String::new();
                server.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                answer.extend_from_slice(line.as_bytes());
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            server.read_exact(&mut body).unwrap();
            if !first {
                answer.extend(body);
                let _ = client.get_mut().write_all(&answer);
            }
        }
    });
    (address, keys)
}

#[test]
fn a_command_whose_answer_is_lost_is_sent_again_and_does_its_work_once() {
    let kit = Kit::serving();
    let demo = kit.demo();
    let (address, keys) = lossy(kit.port);
    std::fs::write(kit.data.join("kernel.address"), address.to_string()).unwrap();
    // Adding a folder twice is refused, so only a repeat known as one succeeds.
    kit.run(&["projects", "add", &demo]).ok();
    // The same words typed twice are two commands.
    kit.run(&["pause"]).ok();
    kit.run(&["pause"]).ok();
    let keys = keys.lock().unwrap();
    assert_eq!(keys.len(), 4, "{keys:?}");
    assert!(!keys[0].is_empty(), "{keys:?}");
    assert_eq!(keys[0], keys[1], "{keys:?}");
    assert_ne!(keys[0], keys[2], "{keys:?}");
    assert_ne!(keys[2], keys[3], "{keys:?}");
}
