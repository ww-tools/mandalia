//! Signing in against a fake engine whose containers play a small stand-in for the program:
//! it speaks the documented words of `auth login` and `auth status --json`.

use super::*;
use crate::testutil::Temp;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

const ID: &str = "4e3b1f8a9c2d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f";
const RELAY: &str = "5f4c2a9b0d3e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f1a";
const IMAGE: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const CODE: &str = "canary-code-4711";
/// What the stand-in keeps as its sign-in: nothing may carry it anywhere.
const SECRET: &str = "sk-ant-canary-login-secret";

#[derive(Default)]
struct World {
    /// The command of the container made last, and the body that made it.
    command: Vec<String>,
    created: Vec<String>,
    removed: usize,
    /// The command of each relay, and the private networks there are now.
    relays: Vec<Vec<String>>,
    networks: usize,
    exit: i64,
    /// A container an earlier run left, under this account's name.
    left_over: bool,
    /// The end the program says, in seconds.
    ends: i64,
    /// The provider takes the sign-in no more.
    refused: bool,
    /// How long the run that proves the sign-in takes.
    slow: Duration,
}

struct Fake {
    world: Arc<Mutex<World>>,
    temp: Temp,
}

fn request(stream: &UnixStream) -> Option<(String, String, Vec<u8>)> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split(' ');
    let (method, path) = (words.next()?.to_string(), words.next()?.to_string());
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        if header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some((method, path, body))
}

fn answer(mut stream: &UnixStream, status: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
}

/// The stand-in program, on the terminal of the container.
fn program(mut stream: &UnixStream, world: &Arc<Mutex<World>>, data: &Path) {
    let folder = data.join("logins/plan");
    let secret = folder.join(".credentials.json");
    let (command, ends, refused) = {
        let world = lock(world);
        (world.command.join(" "), world.ends, world.refused)
    };
    let mut exit = 0;
    if command.contains("auth login") {
        let _ = stream.write_all(
            b"\x1b[1mSign in\x1b[0m\r\nOpen https://claude.ai/oauth/authorize?state=abc\r\n\
              Paste code here if prompted > ",
        );
        let mut typed = Vec::new();
        let mut byte = [0];
        while stream.read_exact(&mut byte).is_ok() && byte[0] != b'\r' {
            typed.push(byte[0]);
            // A terminal repeats what is typed.
            let _ = stream.write_all(&byte);
        }
        if typed == CODE.as_bytes() {
            fs::write(&secret, SECRET).unwrap();
            let _ = stream.write_all(b"\r\nLogin successful\r\n");
        } else {
            let _ = stream.write_all(b"\r\nOAuth error: Invalid code\r\n");
            exit = 1;
        }
    } else if command.contains("auth status") {
        let answer = if secret.exists() {
            format!(
                "{{\"loggedIn\":true,\"authMethod\":\"claude.ai\",\"loginExpiresAt\":{ends}}}\r\n"
            )
        } else {
            exit = 1;
            "{\"loggedIn\":false,\"authMethod\":\"none\"}\r\n".to_string()
        };
        let _ = stream.write_all(answer.as_bytes());
    } else if command.contains("auth logout") {
        let _ = fs::remove_file(&secret);
    } else {
        let slow = lock(world).slow;
        std::thread::sleep(slow);
        let lines = if refused {
            "{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\
             \"api_error_status\":401}\r\n"
                .to_string()
        } else {
            "{\"type\":\"rate_limit_event\",\"rate_limit_info\":{\"status\":\"allowed\",\
             \"rateLimitType\":\"five_hour\",\"utilization\":0.25,\"resetsAt\":1900000000}}\r\n\
             {\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false}\r\n"
                .to_string()
        };
        let _ = stream.write_all(lines.as_bytes());
    }
    lock(world).exit = exit;
}

fn serve(stream: &UnixStream, world: &Arc<Mutex<World>>, data: &Path) {
    let Some((method, path, body)) = request(stream) else {
        return;
    };
    if path == "/version" {
        answer(stream, "200 OK", "{\"ApiVersion\":\"1.48\"}");
    } else if path.contains("/containers/create") {
        let text = String::from_utf8_lossy(&body).into_owned();
        let value: Value = serde_json::from_str(&text).unwrap();
        let words = |key: &str| -> Vec<String> {
            serde_json::from_value(value[key].clone()).unwrap_or_default()
        };
        let mut world = lock(world);
        let command = [words("Entrypoint"), words("Cmd")].concat();
        let id = if command.iter().any(|w| w == "relay") {
            world.relays.push(command);
            RELAY
        } else {
            world.command = command;
            world.created.push(text);
            ID
        };
        answer(stream, "201 Created", &format!("{{\"Id\":\"{id}\"}}"));
    } else if path.contains("/networks/create") {
        lock(world).networks += 1;
        answer(stream, "201 Created", "{}");
    } else if path.contains("/networks/") && method == "DELETE" {
        let mut world = lock(world);
        world.networks = world.networks.saturating_sub(1);
        answer(stream, "204 No Content", "");
    } else if path.contains("/networks/") && method == "GET" {
        let about = "{\"IPAM\":{\"Config\":[{\"Subnet\":\"172.30.0.0/16\"}]}}";
        answer(stream, "200 OK", about);
    } else if path.contains("/networks/") {
        answer(stream, "200 OK", "");
    } else if path.contains("/networks?") {
        answer(stream, "200 OK", "[]");
    } else if path.contains("/logs?") {
        let said = b"relay: listening on 0.0.0.0:3128\n";
        let mut frame = vec![1, 0, 0, 0];
        frame.extend(u32::try_from(said.len()).unwrap().to_be_bytes());
        frame.extend(said);
        let mut out = stream;
        let _ = write!(
            out,
            "HTTP/1.1 200 OK\r\ncontent-type: application/vnd.docker.raw-stream\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n",
            frame.len()
        );
        let _ = out.write_all(&frame);
    } else if path.contains("/attach?") {
        let mut out = stream;
        let _ =
            out.write_all(b"HTTP/1.1 101 UPGRADED\r\nconnection: Upgrade\r\nupgrade: tcp\r\n\r\n");
        program(stream, world, data);
        let _ = stream.shutdown(std::net::Shutdown::Both);
    } else if path.contains("/containers/json") {
        let one = if std::mem::take(&mut lock(world).left_over) {
            format!("[{{\"Id\":\"{ID}\",\"State\":\"running\"}}]")
        } else {
            "[]".to_string()
        };
        answer(stream, "200 OK", &one);
    } else if path.contains("/wait") {
        let code = lock(world).exit;
        answer(stream, "200 OK", &format!("{{\"StatusCode\":{code}}}"));
    } else {
        if method == "DELETE" && !path.contains(RELAY) {
            lock(world).removed += 1;
        }
        answer(stream, "204 No Content", "");
    }
}

fn fake() -> Fake {
    let temp = Temp::new();
    let data = temp.path().join("data");
    fs::create_dir_all(data.join("programs/claude-code/1")).unwrap();
    fs::write(data.join("programs/claude-code/1/claude"), STAND_IN).unwrap();
    let world = Arc::new(Mutex::new(World {
        ends: 1_900_000_000,
        ..World::default()
    }));
    let listener = UnixListener::bind(temp.path().join("engine.sock")).unwrap();
    let shared = world.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (world, data) = (shared.clone(), data.clone());
            std::thread::spawn(move || serve(&stream, &world, &data));
        }
    });
    Fake { world, temp }
}

impl Fake {
    fn data(&self) -> PathBuf {
        self.temp.path().join("data")
    }

    fn sign_ins(&self, limit: Duration) -> SignIns {
        SignIns::new(SignInPlace {
            engine: Target::Unix(self.temp.path().join("engine.sock")),
            engine_data: DataRoot::Volume("data".into()),
            instance: "one".into(),
            data_root: self.data(),
            image: Some(ImageId::parse(IMAGE).unwrap()),
            program: stand_in(),
            launcher: "/usr/local/bin/ours".into(),
            limit,
            answer_within: Duration::from_secs(20),
        })
    }
}

const STAND_IN: &[u8] = b"a stand-in program";

/// The row that names the file the fake installation holds.
fn stand_in() -> providers::Program {
    let sum = Sha256::digest(STAND_IN)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    providers::Program {
        name: "claude-code".into(),
        version: "1".into(),
        terms_link: "https://example.invalid/terms".into(),
        checked: "2026-12-22".into(),
        platforms: vec![providers::Platform {
            id: providers::platform_here().into(),
            url: "https://example.invalid/claude".into(),
            size: Some(STAND_IN.len() as u64),
            sha256: Some(sum),
        }],
    }
}

const LONG: Duration = Duration::from_secs(60);

fn plan() -> AccountId {
    AccountId::parse("plan").unwrap()
}

fn until(sign_ins: &SignIns, fits: impl Fn(&SignInView) -> bool) -> SignInView {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let view = sign_ins.view(&plan()).unwrap();
        if fits(&view) {
            return view;
        }
        assert!(Instant::now() < end, "it stayed at {view:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn signed_in(sign_ins: &SignIns) {
    sign_ins.start(&plan()).unwrap();
    until(sign_ins, |v| v.link.is_some());
    sign_ins.enter_code(&plan(), CODE).unwrap();
    assert_eq!(
        until(sign_ins, |v| v.phase.is_over()).phase,
        Phase::SignedIn
    );
}

fn meters(sign_ins: SignIns) -> AccountMeters {
    sign_ins.follow(&plan());
    AccountMeters {
        practice: PracticeMeters {
            accounts: Default::default(),
        },
        sign_ins: std::sync::Arc::new(sign_ins),
    }
}

#[test]
fn the_link_is_shown_and_the_right_code_signs_in_and_is_kept_nowhere() {
    let fake = fake();
    let sign_ins = fake.sign_ins(LONG);
    sign_ins.start(&plan()).unwrap();
    assert!(sign_ins.start(&plan()).unwrap_err().contains("under way"));
    let view = until(&sign_ins, |v| v.link.is_some());
    assert_eq!(
        view.link.as_deref(),
        Some("https://claude.ai/oauth/authorize?state=abc")
    );
    assert!(view.text.starts_with("Sign in\n"), "{}", view.text);
    sign_ins.enter_code(&plan(), CODE).unwrap();
    let view = until(&sign_ins, |v| v.phase.is_over());
    assert_eq!(view.phase, Phase::SignedIn);
    assert!(sign_ins.enter_code(&plan(), CODE).is_err());

    let shown = format!("{view:?}");
    let noted = fs::read_to_string(marker_file(&fake.data(), &plan())).unwrap();
    let made = lock(&fake.world).created.join("\n");
    let meters = meters(sign_ins);
    let said = format!("{:?}", meters.sign_ins());
    for text in [shown, noted, made.clone(), said] {
        assert!(!text.contains(CODE) && !text.contains(SECRET), "{text}");
    }
    assert!(!made.contains("ANTHROPIC_API_KEY"), "{made}");
    assert!(made.contains("\"Subpath\":\"logins/plan\""), "{made}");
    assert!(made.contains(MANAGED_AT), "{made}");
    // Each container made was removed.
    assert_eq!(lock(&fake.world).removed, 2);
    // Neither had a way out but a relay to the provider's own hosts, and both networks went.
    assert!(made.contains("HTTPS_PROXY=http://relay:3128"), "{made}");
    {
        let world = lock(&fake.world);
        assert_eq!(world.relays.len(), 2);
        assert!(
            world.relays[0]
                .windows(2)
                .any(|w| w == ["--allow", "claude.ai"])
        );
        assert_eq!(world.networks, 0);
    }
    let state = meters.sign_ins().remove(0).signed_in.unwrap();
    assert_eq!(state.expires_at, Some(Time::from_millis(1_900_000_000_000)));
}

#[test]
fn a_wrong_code_does_not_sign_in() {
    let fake = fake();
    let sign_ins = fake.sign_ins(LONG);
    sign_ins.start(&plan()).unwrap();
    until(&sign_ins, |v| v.link.is_some());
    sign_ins.enter_code(&plan(), "canary-wrong").unwrap();
    let view = until(&sign_ins, |v| v.phase.is_over());
    assert!(matches!(&view.phase, Phase::Failed(why) if why.contains("did not work")));
    assert!(!format!("{view:?}").contains("canary-wrong"));
    assert!(marker(&fake.data(), &plan()).is_none());
    assert_eq!(lock(&fake.world).removed, 1);
    let bad = sign_ins.enter_code(&plan(), "a\nb").unwrap_err();
    assert!(!bad.contains('b') || bad.starts_with("That"), "{bad}");
}

#[test]
fn a_cancelled_and_a_timed_out_sign_in_remove_their_container() {
    let fake = fake();
    let sign_ins = fake.sign_ins(LONG);
    sign_ins.start(&plan()).unwrap();
    until(&sign_ins, |v| v.link.is_some());
    sign_ins.cancel(&plan());
    let view = until(&sign_ins, |v| v.phase.is_over());
    assert_eq!(view.phase, Phase::Cancelled);
    assert_eq!(lock(&fake.world).removed, 1);

    let short = fake.sign_ins(Duration::from_millis(400));
    short.start(&plan()).unwrap();
    assert_eq!(until(&short, |v| v.phase.is_over()).phase, Phase::TimedOut);
    assert_eq!(lock(&fake.world).removed, 2);
}

#[test]
fn a_restart_in_the_middle_leaves_no_container_and_no_sign_in() {
    let fake = fake();
    // What a kernel that stopped in the middle leaves: a container, and no note of a sign-in.
    fs::create_dir_all(fake.data().join("logins/plan")).unwrap();
    lock(&fake.world).left_over = true;
    let meters = meters(fake.sign_ins(LONG));
    assert_eq!(meters.sign_ins()[0].signed_in, None);
    assert_eq!(lock(&fake.world).removed, 1);
    assert_eq!(meters.probe(&plan()), Ok(false));
    signed_in(&meters.sign_ins);
}

#[test]
fn a_probe_passes_gives_a_reading_and_later_a_refusal() {
    let fake = fake();
    let meters = meters(fake.sign_ins(LONG));
    assert!(meters.usage(&plan()).is_err());
    signed_in(&meters.sign_ins);
    lock(&fake.world).ends = 1_900_000_100;
    assert_eq!(meters.probe(&plan()), Ok(true));
    assert!(matches!(meters.usage(&plan()), Ok(Reading::Windows(_))));
    let state = meters.sign_ins().remove(0).signed_in.unwrap();
    assert_eq!(state.expires_at, Some(Time::from_millis(1_900_000_100_000)));
    lock(&fake.world).refused = true;
    assert_eq!(meters.probe(&plan()), Ok(false));
    fs::remove_file(fake.data().join("logins/plan/.credentials.json")).unwrap();
    assert_eq!(meters.probe(&plan()), Ok(false));
}

#[test]
fn a_changed_program_is_not_run_on_the_sign_in_by_the_days_test_or_a_new_sign_in() {
    let fake = fake();
    let meters = meters(fake.sign_ins(LONG));
    signed_in(&meters.sign_ins);
    // The next day: the note of today's look is gone, and the file is another one.
    let file = fake.data().join("programs/claude-code/1/claude");
    fs::write(&file, vec![b'x'; STAND_IN.len()]).unwrap();
    let _ = fs::remove_file(fake.data().join("programs/claude-code/1.checked"));
    let before = lock(&fake.world).created.len();
    let answer = meters.probe(&plan());
    assert!(
        matches!(&answer, Err(AdapterError::Unavailable(why)) if why.contains("had changed")),
        "{answer:?}"
    );
    assert_eq!(lock(&fake.world).created.len(), before);
    assert!(!file.exists());
}

#[test]
fn a_step_gets_the_folder_alone_with_only_the_programs_own_files() {
    let fake = fake();
    let data = fake.data();
    let why = for_step(&data, &plan(), &|| false).err().unwrap();
    assert!(why.contains("account sign-in plan"), "{why}");
    let sign_ins = fake.sign_ins(LONG);
    signed_in(&sign_ins);
    let folder = data.join("logins/plan");
    fs::write(folder.join("settings.json"), "planted").unwrap();
    fs::create_dir_all(folder.join("hooks")).unwrap();
    fs::write(folder.join(".claude.json"), "{}").unwrap();
    let outside = data.join("outside");
    fs::write(&outside, "kept").unwrap();
    std::os::unix::fs::symlink(&outside, folder.join("link")).unwrap();

    let step = for_step(&data, &plan(), &|| false).unwrap().unwrap();
    let mut left: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, [".claude.json", ".credentials.json"]);
    assert_eq!(fs::read_to_string(outside).unwrap(), "kept");
    assert!(step.mounts.iter().any(|m| m.to == LOGIN && !m.read_only));
    assert!(
        step.mounts
            .iter()
            .any(|m| m.to == MANAGED_AT && m.read_only)
    );
    assert!(
        step.env
            .contains(&("ANTHROPIC_API_KEY".into(), String::new()))
    );
    assert_eq!(step.token_shapes, ["sk-ant-"]);
    // While a step has the folder, no sign-in and no probe uses it.
    assert!(sign_ins.start(&plan()).unwrap_err().contains("using"));
    assert!(meters(sign_ins).probe(&plan()).is_err());
}

#[test]
fn a_second_sign_in_that_is_given_up_leaves_the_first_one() {
    let fake = fake();
    let sign_ins = fake.sign_ins(LONG);
    signed_in(&sign_ins);
    sign_ins.start(&plan()).unwrap();
    until(&sign_ins, |v| v.link.is_some());
    assert!(marker(&fake.data(), &plan()).is_some(), "while it runs");
    sign_ins.cancel(&plan());
    until(&sign_ins, |v| v.phase.is_over());
    assert!(marker(&fake.data(), &plan()).is_some());
}

#[test]
fn an_end_that_moves_a_little_is_the_same_sign_in() {
    let fake = fake();
    let meters = meters(fake.sign_ins(LONG));
    signed_in(&meters.sign_ins);
    let mark = || meters.sign_ins().remove(0).signed_in.unwrap().fingerprint;
    let first = mark();
    lock(&fake.world).ends = 1_900_000_100;
    assert_eq!(meters.probe(&plan()), Ok(true));
    assert_eq!(mark(), first);
    lock(&fake.world).ends = 1_900_200_000;
    assert_eq!(meters.probe(&plan()), Ok(true));
    assert_ne!(mark(), first);
}

#[test]
fn a_test_slower_than_one_look_is_answered_by_a_later_one() {
    let fake = fake();
    signed_in(&fake.sign_ins(LONG));
    lock(&fake.world).refused = true;
    lock(&fake.world).slow = Duration::from_millis(600);
    let mut sign_ins = fake.sign_ins(LONG);
    Arc::get_mut(&mut sign_ins.place).unwrap().answer_within = Duration::from_millis(50);
    let meters = meters(sign_ins);
    assert!(meters.probe(&plan()).is_err(), "not done yet");
    let end = Instant::now() + Duration::from_secs(20);
    let answer = loop {
        if let Ok(answer) = meters.probe(&plan()) {
            break answer;
        }
        assert!(Instant::now() < end, "never answered");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(!answer);
    // One run proved it, not one for each look.
    let runs = lock(&fake.world)
        .created
        .iter()
        .filter(|c| c.contains("--max-turns"))
        .count();
    assert_eq!(runs, 1);
}

#[test]
fn steps_share_the_folder_and_waiting_for_a_sign_in_can_be_given_up() {
    let fake = fake();
    let sign_ins = fake.sign_ins(LONG);
    signed_in(&sign_ins);
    let data = fake.data();
    let first = for_step(&data, &plan(), &|| true).unwrap();
    let second = for_step(&data, &plan(), &|| true).unwrap();
    assert!(first.is_some() && second.is_some(), "parallel = 2");
    drop((first, second));
    sign_ins.start(&plan()).unwrap();
    assert!(for_step(&data, &plan(), &|| true).unwrap().is_none());
    sign_ins.cancel(&plan());
    until(&sign_ins, |v| v.phase.is_over());
}

#[test]
fn a_let_go_folder_is_free_though_a_copy_of_its_file_is_still_open() {
    let fake = fake();
    let sign_ins = fake.sign_ins(LONG);
    let held = sign_ins.take(&plan()).unwrap();
    // As a program started by another thread has it, for an instant.
    let _copy = held.0.try_clone().unwrap();
    drop(held);
    assert!(sign_ins.take(&plan()).is_ok());
}

#[test]
fn signing_out_removes_the_folder() {
    let fake = fake();
    let sign_ins = fake.sign_ins(LONG);
    signed_in(&sign_ins);
    assert_eq!(sign_ins.sign_out(&plan()), Ok(None));
    assert!(!fake.data().join("logins/plan").exists());
    assert!(marker(&fake.data(), &plan()).is_none());
}

#[test]
fn only_a_link_to_the_providers_own_hosts_is_offered() {
    let hosts = ["claude.ai".to_string()];
    assert_eq!(
        link_in("see https://claude.ai.evil.test/a now", &hosts),
        None
    );
    assert_eq!(link_in("half https://claude.ai/a", &hosts), None);
    assert_eq!(
        link_in("to https://claude.ai/a?x=1 then", &hosts).as_deref(),
        Some("https://claude.ai/a?x=1")
    );
    assert_eq!(
        without_secrets("a sk-x-12_b c", &["sk-x-".into()]),
        "a [removed] c"
    );
}
